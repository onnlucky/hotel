// Tasks: lightweight threads of hotel code (vm/task.c), run one at a time by a single worker.
//
// A task owns a stack of frames. The VM runs the current task's stack (Vm::stack); switching tasks
// swaps the stack and the state that belongs to a task (its depth limit, number settings and last
// error) in and out. Hotel code never runs on the host stack, so a task that waits just stops: a
// native returns Flow::Wait, the frame that called it is on the task's stack, and the task is
// resumed with what it waited for (a value, or an error to throw), delivered to that frame.
//
// Tasks are scheduled in order: a task made ready goes to the end of the run queue. The program
// ends when the main task is done, as in C, whatever other tasks still have to do.

use std::cell::{Cell, RefCell};

use crate::args::Args;
use crate::heap::Gc;
use crate::number::NumCtx;
use crate::value::Value;
use crate::vm::{Delivery, Frame, Opaque, StackTrace, Vm};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskState {
    Init,
    Ready,
    Run,
    Wait,
    Done,
    Error,
}

impl TaskState {
    fn name(self) -> &'static str {
        match self {
            TaskState::Init => "init",
            TaskState::Ready => "ready",
            TaskState::Run => "run",
            TaskState::Wait => "wait",
            TaskState::Done => "done",
            TaskState::Error => "error",
        }
    }
}

/// what a task does when it first runs
pub enum Start {
    Call(Gc<Args>),
    Frame(Gc<crate::natives::frames::FrameValue>),
    Value(Value),
}

pub struct Task {
    pub id: u64,
    pub state: Cell<TaskState>,
    pub inner: RefCell<TaskInner>,
    /// calls values other tasks hold the lock of without waiting (_peek_locks)
    pub peeks: Cell<bool>,
    /// its places in the lines of locks, one per lock it holds or waits for (see LockOwner); the
    /// first ones in the task, more boxed in a list that only grows, so none of them ever moves
    owners: [LockOwner; INLINE_OWNERS],
    more_owners: RefCell<Vec<Box<LockOwner>>>,
    /// how many are in use, and whether a free one may be among the first `owners_used`
    owners_used: Cell<usize>,
    owners_gap: Cell<bool>,
}

pub struct TaskInner {
    pub start: Option<Start>,
    /// what the task resumes with: the result of what it waited for
    pub resume: Option<Delivery>,
    /// its frames, while it does not run
    pub stack: Vec<Frame>,
    pub max_depth: usize,
    pub num: NumCtx,
    pub error_value: Option<Value>,
    pub caught_handler: Option<Value>,
    pub error_stack: Option<Gc<StackTrace>>,
    /// its result, once done (an Err: it threw)
    pub result: Option<Delivery>,
    /// the tasks waiting for it to be done: (task, passive: true for task.result)
    pub waiters: Vec<(Gc<Task>, bool)>,
    /// the task it waits for (to find a deadlock)
    pub wait_for: Option<Gc<Task>>,
    /// what it waits for from that task: the value whose lock it holds, or the task itself (its
    /// result); a DeadlockError says so
    pub waits_on: Option<Value>,
    pub background: bool,
    /// see the fields of the same name on Vm, swapped in while it runs
    pub ticks: i64,
    pub limit: u64,
    pub time_limit: f64,
    pub run_time: f64,
    pub run_start: f64,
    pub journal: Option<Gc<crate::journal::Journal>>,
    pub tape: Option<Gc<crate::journal::Tape>>,
    pub taping: i64,
    pub trace: Option<Gc<crate::trace::Trace>>,
    pub error_traced: bool,
    pub swap: Option<Gc<Vec<(Gc<crate::code::Code>, Value)>>>,
    pub locals: Option<Gc<crate::collections::Object>>,
    /// what _with_lock holds for it (by identity): with one worker a lock only marks ownership
    pub locks: Vec<Value>,
    /// what Task.add posts to it and task.get takes (_task_add), made when first used
    pub yields: Option<Gc<crate::natives::tasks::Queue>>,
}

// ---- locks ----
//
// Every mutable value (a MutableList, MutableMap, MutableSet, MutableBytes, Buffer, an object of a
// class with var fields) has a lock, so that it works as an actor (lock.c): a call on it is a
// message, run to completion before the next one starts, also when it yields, waits or runs out of
// ticks halfway. A call made while another task holds the lock waits its turn: the task is queued
// on the lock, never the worker. A task that holds the lock calls the value as often as it likes.
//
// The task that takes a lock lets go of it when its call is done: a code frame keeps the value it
// holds the lock of (`CodeFrame.unlock`, let go of in `free_frame`), a native call that does not end
// at once gets an `Unlock` frame under it. Letting go hands the lock to the first task waiting,
// which runs again from where it stopped.
//
// A lock is one word: null when it is free, else the LockOwner of the task that holds it. The tasks
// waiting for it are a line behind that LockOwner (lqueue.c): each LockOwner's `next` is the one
// after it, the last one's is END(lock), a marker that names the lock; the owner's `last` is a hint
// of where the line ends. A task joins the line by walking from that hint to the LockOwner whose
// next is END(lock) and swapping in its own; the owner lets go by swapping END(lock) for 0 in its
// own next when nobody is in line, else it hands the lock to the next. Joining and letting go change
// the same word, so they never both succeed: a task that loses starts again. With one worker every
// swap here is a compare and a store; written as compare-and-swaps, so the shape holds for threads
// (with atomics, and the hint read safely).
//
// The lock does not count for the cycle collector: a LockOwner keeps its task alive while it is in
// use, and a reference left out of a trace can only leak (heap.rs).

/// how many LockOwners a task has without allocating
const INLINE_OWNERS: usize = 2;

/// a task's place in the line of one lock: as its owner (the lock points at it) or waiting (the
/// one before it points at it). A task has one for each lock it holds or waits for; when a task
/// that waits gets the lock, its LockOwner is the owner's. `task` is None when it is free
#[derive(Default)]
pub struct LockOwner {
    /// the next in line; END(lock) for the last one; 0 when it let go
    next: Cell<usize>,
    /// in the owner's LockOwner: a hint of the last one in line (itself when nobody waits)
    last: Cell<usize>,
    task: Cell<Option<Gc<Task>>>,
}

impl LockOwner {
    #[inline]
    fn task(&self) -> Option<&Gc<Task>> {
        // only set through take_owner and free_owner, never while this reference lives
        unsafe { (*self.task.as_ptr()).as_ref() }
    }
    #[inline]
    fn at(p: usize) -> &'static LockOwner {
        // a LockOwner in use is in a task it keeps alive, and never moves
        unsafe { &*(p as *const LockOwner) }
    }
}

/// compare and swap: v becomes new when it is old; gives what it was
#[inline]
fn cas(v: &Cell<usize>, new: usize, old: usize) -> usize {
    let was = v.get();
    if was == old {
        v.set(new);
    }
    was
}

impl Task {
    fn owner_slot(&self, i: usize) -> Option<usize> {
        if i < INLINE_OWNERS {
            return Some(&self.owners[i] as *const LockOwner as usize);
        }
        self.more_owners.borrow().get(i - INLINE_OWNERS).map(|b| &**b as *const LockOwner as usize)
    }

    /// a free LockOwner of this task, for lock, set up as the last one in line; it is in use from
    /// now on, keeping this task alive, until free_owner
    #[inline]
    fn take_owner(task: &Gc<Task>, lock: &Lock) -> usize {
        let used = task.owners_used.get();
        let p = if used < INLINE_OWNERS && !task.owners_gap.get() {
            task.owners_used.set(used + 1);
            &task.owners[used] as *const LockOwner as usize
        } else {
            Task::take_owner_slow(task, used)
        };
        let o = LockOwner::at(p);
        debug_assert!(o.task().is_none());
        o.next.set(lock.end());
        o.last.set(p);
        o.task.set(Some(task.clone()));
        p
    }

    #[cold]
    fn take_owner_slow(task: &Gc<Task>, used: usize) -> usize {
        let mut at = used;
        if task.owners_gap.get() {
            at = (0..used).find(|&i| LockOwner::at(task.owner_slot(i).unwrap()).task().is_none()).unwrap_or(used);
            if at == used {
                task.owners_gap.set(false); // the first `used` are all in use after all
            }
        }
        let p = match task.owner_slot(at) {
            Some(p) => p,
            None => {
                let b = Box::new(LockOwner::default());
                let p = &*b as *const LockOwner as usize;
                task.more_owners.borrow_mut().push(b);
                p
            }
        };
        task.owners_used.set(used + 1);
        p
    }

    /// LockOwner p of this task is free again
    #[inline]
    fn free_owner(&self, p: usize) {
        let used = self.owners_used.get() - 1;
        self.owners_used.set(used);
        if used == 0 {
            self.owners_gap.set(false);
        } else if !(used < INLINE_OWNERS && p == &self.owners[used] as *const LockOwner as usize)
            && self.owner_slot(used) != Some(p)
        {
            self.owners_gap.set(true); // not the last one taken: a free one among the first
        }
        let o = LockOwner::at(p);
        o.next.set(0);
        o.last.set(0);
        // last: it may drop this task (not while a call runs on it); while others hold it (the usual
        // case: the VM runs it, or holds the lock it got) no possible cycle root is recorded
        if let Some(t) = o.task.take() {
            Gc::drop_untrapped(t);
        }
    }
}

/// the lock of a mutable value: null when free, else the LockOwner of the task that holds it,
/// with the tasks waiting for it in line behind that
pub struct Lock {
    word: Cell<usize>,
}

impl Default for Lock {
    fn default() -> Lock {
        Lock { word: Cell::new(0) }
    }
}

impl Lock {
    /// the marker in the next of the last LockOwner in line: this lock, tagged
    #[inline]
    fn end(&self) -> usize {
        self as *const Lock as usize | 1
    }
    #[inline]
    fn head(&self) -> Option<&LockOwner> {
        match self.word.get() {
            0 => None,
            p => Some(LockOwner::at(p)),
        }
    }
    #[inline]
    pub fn is_free(&self) -> bool {
        self.word.get() == 0
    }
    #[inline]
    pub fn owned_by(&self, task: &Gc<Task>) -> bool {
        self.head().and_then(|o| o.task()).map_or(false, |t| Gc::ptr_eq(t, task))
    }
    pub fn owner(&self) -> Option<Gc<Task>> {
        self.head().and_then(|o| o.task()).cloned()
    }

    /// task takes the lock if it is free; false when another task holds it
    #[inline(never)]
    pub fn take(&self, task: &Gc<Task>) -> bool {
        let me = Task::take_owner(task, self);
        if cas(&self.word, me, 0) == 0 {
            return true;
        }
        task.free_owner(me);
        false
    }

    /// task gets in line, or takes the lock if it is free after all: true then
    #[inline(never)]
    fn join(&self, task: &Gc<Task>) -> bool {
        let me = Task::take_owner(task, self);
        let end = self.end();
        'again: loop {
            let o = self.word.get();
            if o == 0 {
                if cas(&self.word, me, 0) == 0 {
                    return true;
                }
                continue;
            }
            let mut t = LockOwner::at(o).last.get();
            loop {
                let n = LockOwner::at(t).next.get();
                if n != 0 && n & 1 == 0 {
                    t = n; // further in line than the hint said
                    continue;
                }
                if n != end {
                    continue 'again; // let go of (0), or a hint into another lock's line
                }
                if cas(&LockOwner::at(t).next, me, end) == end {
                    LockOwner::at(o).last.set(me);
                    return false;
                }
            }
        }
    }

    /// the owner lets go: the task now holding it (to wake), or None when nobody waited
    #[inline(never)]
    fn release(&self) -> Option<Gc<Task>> {
        let me = self.word.get();
        if me == 0 {
            return None;
        }
        let m = LockOwner::at(me);
        let owner = m.task().cloned().expect("a lock held by a task");
        let end = self.end();
        if cas(&m.next, 0, end) == end {
            // nobody in line, and nobody can join it now
            self.word.set(0);
            owner.free_owner(me);
            return None;
        }
        let n = m.next.get();
        let last = m.last.get();
        LockOwner::at(n).last.set(if last == me { n } else { last });
        self.word.set(n);
        owner.free_owner(me);
        LockOwner::at(n).task().cloned()
    }
}

/// the lock of a value, when it is a mutable one
#[inline]
pub fn lock_of(v: &Value) -> Option<&Lock> {
    match v {
        Value::UObject(o) if o.cls.mutable => Some(&o.lock),
        Value::MList(l) => Some(&l.lock),
        Value::MMap(m) => Some(&m.lock),
        Value::MSet(s) => Some(&s.lock),
        Value::Opaque(o) => o.lock(),
        Value::Env(e) => Some(&e.lock),
        _ => None,
    }
}

/// lets go of the lock of a value when the call it is under is done (a native call that went on
/// after it returned, or one that waited for the lock)
pub struct Unlock(pub Value);

impl crate::vm::NativeFrame for Unlock {
    fn name(&self) -> &str {
        "lock"
    }
    fn hidden(&self) -> bool {
        true
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> crate::vm::Step {
        vm.unlock(&self.0);
        crate::vm::Step::Done(value)
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> crate::vm::Step {
        vm.unlock(&self.0);
        crate::vm::Step::Pass(error)
    }
    fn unwound(&mut self, vm: &mut Vm) {
        vm.unlock(&self.0);
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.value(&self.0);
    }
}

impl Vm {
    /// the current task holds the lock of v: when v has one, the lock; otherwise what _with_lock
    /// marked for it
    pub fn holds_lock(&self, v: &Value) -> bool {
        match lock_of(v) {
            Some(l) => l.owned_by(&self.task),
            None => self.task.inner.borrow().locks.iter().any(|l| l.same(v)),
        }
    }

    /// take the lock of v, free or held by the current task already; false when another task holds it
    pub fn try_lock(&self, v: &Value) -> bool {
        let Some(l) = lock_of(v) else { return true };
        l.owned_by(&self.task) || l.take(&self.task)
    }

    /// the current task waits for the lock of v, held by another task; it owns the lock when it
    /// runs again. Err: a deadlock error to throw, nothing changed
    pub fn wait_lock(&mut self, v: &Value) -> Result<(), Value> {
        if self.nested > 0 {
            return Err(self.error("a task cannot wait for a lock inside a native call"));
        }
        let l = lock_of(v).expect("a value with a lock");
        if let Err(tasks) = self.wait_for(l.owner().as_ref()) {
            return Err(self.deadlock_error(&tasks, v));
        }
        self.task.inner.borrow_mut().waits_on = Some(v.clone());
        let me = self.task.clone();
        if l.join(&me) {
            // free after all: it holds the lock, and runs again right away
            me.inner.borrow_mut().wait_for = None;
            self.requeue(&me);
        }
        Ok(())
    }

    /// a call on v while another task holds its lock: the task waits its turn, then makes the call
    /// holding the lock, and lets go of it when that is done
    #[cold]
    #[inline(never)]
    /// a call that waited for the lock of a user object: what the send found before (a var field)
    /// may have changed since, so a field read gives the value as it is now (resumeInvoke in C)
    fn resolve_again(&mut self, call: Gc<Args>) -> Gc<Args> {
        let (Some(target @ Value::UObject(o)), Some(m)) = (&call.target, &call.method) else { return call };
        let Some(fn_) = crate::natives::classes::resolve(o, m) else { return call };
        let (target, m) = (target.clone(), m.clone());
        crate::heap::gc(Args::from(&call, fn_, Some(m), Some(target)))
    }

    pub(crate) fn lock_and_call(&mut self, call: Gc<Args>, v: Value) -> Delivery {
        if let Err(e) = self.wait_lock(&v) {
            // a deadlock stops as at a breakpoint, when it may (it throws e when it continues)
            if self.deadlock_stop(&e) {
                drop(call);
                self.suspend = true;
                return Ok(Value::Null);
            }
            return self.throw(e);
        }
        self.task.inner.borrow_mut().start = Some(Start::Call(call));
        self.stack.push(Frame::Native(Box::new(Unlock(v))));
        self.suspend = true;
        Ok(Value::Null)
    }

    /// let go of the lock of v: the first task waiting for it holds it now, and runs again
    #[inline(never)]
    pub fn unlock(&mut self, v: &Value) {
        let Some(l) = lock_of(v) else { return };
        if let Some(t) = l.release() {
            t.inner.borrow_mut().wait_for = None;
            self.requeue(&t);
        }
    }
}

/// how many calls a task makes before it lets the other tasks run (as C)
pub const START_TICKS: i64 = 10_000;

/// what a call may do, by the task's ticks (tlTaskTick)
pub enum Tick {
    Go,
    /// let the other tasks run first
    Yield,
    /// out of quota or time
    Throw(Value),
}

/// seconds since the start of the program, to measure how long tasks run; in wasm the embedder
/// sets Vm::clock (there is no clock without one, so no time limits either)
/// seconds since the epoch; 0 on wasm, where the host sets Vm::wall_clock
pub fn wall_clock() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    return crate::native_host::wall_clock();
    #[cfg(target_arch = "wasm32")]
    0.0
}

pub fn default_clock() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::OnceLock;
        use std::time::Instant;
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
    #[cfg(target_arch = "wasm32")]
    {
        0.0
    }
}

impl Task {
    pub fn new(id: u64, max_depth: usize, num: NumCtx) -> Task {
        Task {
            id,
            state: Cell::new(TaskState::Init),
            peeks: Cell::new(false),
            inner: RefCell::new(TaskInner {
                start: None,
                resume: None,
                stack: vec![],
                max_depth,
                num,
                error_value: None,
                caught_handler: None,
                error_stack: None,
                result: None,
                waiters: vec![],
                wait_for: None,
                waits_on: None,
                background: false,
                ticks: START_TICKS,
                limit: 0,
                time_limit: 0.0,
                run_time: 0.0,
                run_start: 0.0,
                journal: None,
                tape: None,
                taping: 0,
                trace: None,
                error_traced: false,
                swap: None,
                locals: None,
                locks: Vec::new(),
                yields: None,
            }),
            owners: Default::default(),
            more_owners: RefCell::new(Vec::new()),
            owners_used: Cell::new(0),
            owners_gap: Cell::new(false),
        }
    }
    pub fn is_done(&self) -> bool {
        matches!(self.state.get(), TaskState::Done | TaskState::Error)
    }
}

impl Opaque for Task {
    fn kind_name(&self) -> &'static str {
        "Task"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn to_text(&self, v: &Value) -> String {
        format!("<Task@{} - {}>", crate::print::addr_text(v), self.state.get().name())
    }
}

impl Vm {
    /// a new task, not started; it inherits the depth limit and number settings of the current one
    pub fn new_task(&mut self) -> Gc<Task> {
        self.next_task_id += 1;
        let t = Gc::new(Task::new(self.next_task_id, self.max_depth, self.num));
        {
            let mut i = t.inner.borrow_mut();
            i.journal = self.journal.clone();
            i.tape = self.tape.clone();
            i.trace = self.trace.clone();
            i.swap = self.swap.clone();
            i.locals = self.locals.clone();
        }
        t
    }

    /// start a task: it runs start when its turn comes
    pub fn start_task(&mut self, task: &Gc<Task>, start: Start) {
        task.inner.borrow_mut().start = Some(start);
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task.clone());
    }

    /// a waiting task can go on: with this value, or this error thrown
    pub fn ready(&mut self, task: &Gc<Task>, resume: Delivery) {
        {
            let mut t = task.inner.borrow_mut();
            t.resume = Some(resume);
            t.wait_for = None;
        }
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task.clone());
    }

    /// a parked task runs again when its turn comes, as it was (what it resumes with kept)
    pub fn requeue(&mut self, task: &Gc<Task>) {
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task.clone());
    }

    /// the current task waits (a native then returns Flow::Wait); for another task, to find
    /// deadlocks: Err with the tasks that wait for each other when that would never end
    pub fn wait_for(&mut self, other: Option<&Gc<Task>>) -> Result<(), Vec<Gc<Task>>> {
        let me = self.task.clone();
        if let Some(other) = other {
            let mut chain = vec![me.clone()];
            let mut at = Some(other.clone());
            while let Some(t) = at {
                if Gc::ptr_eq(&t, &me) {
                    return Err(chain);
                }
                if t.state.get() != TaskState::Wait {
                    break;
                }
                chain.push(t.clone());
                at = t.inner.borrow().wait_for.clone();
            }
        }
        {
            let mut inner = me.inner.borrow_mut();
            inner.wait_for = other.cloned();
            inner.waits_on = None;
        }
        me.state.set(TaskState::Wait);
        Ok(())
    }

    /// run tasks until main is done; its result
    /// run a task until it waits or is done
    pub(crate) fn run_task_now(&mut self, task: Gc<Task>) {
        // a task whose journal is paused does not run: it is parked until the journal resumes
        let paused = task.inner.borrow().journal.clone().filter(|j| j.paused.get());
        if let Some(j) = paused {
            task.state.set(TaskState::Wait);
            j.parked.borrow_mut().push(task);
            return;
        }
        let outer = std::mem::replace(&mut self.task, task.clone());
        self.switch(&task);
        task.state.set(TaskState::Run);
        if self.time_limit > 0.0 {
            self.run_start = (self.clock)();
        }
        let (start, resume) = {
            let mut t = task.inner.borrow_mut();
            (t.start.take(), t.resume.take())
        };
        let d = match start {
            Some(Start::Call(call)) => {
                let call = self.resolve_again(call);
                self.invoke(call)
            }
            Some(Start::Value(v)) => Ok(v),
            Some(Start::Frame(f)) => match self.push_frame_value(&f) {
                crate::vm::Flow::Throw(e) => self.throw(e),
                _ => Ok(Value::Null),
            },
            None => resume.unwrap_or(Ok(Value::Null)),
        };
        let d = if self.suspend { d } else { self.run_until(0, d) };
        let waits = std::mem::replace(&mut self.suspend, false);
        if self.time_limit > 0.0 {
            self.run_time += (self.clock)() - self.run_start;
        }
        self.switch(&task);
        self.task = outer;
        if !waits {
            self.task_done(&task, d);
        }
    }

    /// swap the state of a task with that of the VM: in when it starts running, out when it stops
    fn switch(&mut self, task: &Gc<Task>) {
        let mut t = task.inner.borrow_mut();
        std::mem::swap(&mut self.stack, &mut t.stack);
        std::mem::swap(&mut self.max_depth, &mut t.max_depth);
        std::mem::swap(&mut self.num, &mut t.num);
        std::mem::swap(&mut self.error_value, &mut t.error_value);
        std::mem::swap(&mut self.error_stack, &mut t.error_stack);
        std::mem::swap(&mut self.caught_handler, &mut t.caught_handler);
        std::mem::swap(&mut self.ticks, &mut t.ticks);
        std::mem::swap(&mut self.limit, &mut t.limit);
        std::mem::swap(&mut self.time_limit, &mut t.time_limit);
        std::mem::swap(&mut self.run_time, &mut t.run_time);
        std::mem::swap(&mut self.run_start, &mut t.run_start);
        std::mem::swap(&mut self.journal, &mut t.journal);
        std::mem::swap(&mut self.tape, &mut t.tape);
        std::mem::swap(&mut self.taping, &mut t.taping);
        std::mem::swap(&mut self.trace, &mut t.trace);
        std::mem::swap(&mut self.error_traced, &mut t.error_traced);
        std::mem::swap(&mut self.swap, &mut t.swap);
        std::mem::swap(&mut self.locals, &mut t.locals);
    }

    /// a call: count it against the quota and time limit of the task; every START_TICKS calls the
    /// task lets the others run (tlTaskTick)
    #[inline]
    pub fn tick(&mut self) -> Tick {
        self.ticks -= 1;
        if self.ticks <= 0 {
            self.ticks = START_TICKS;
            return Tick::Yield;
        }
        match self.tick_limits() {
            Some(e) => Tick::Throw(e),
            None => Tick::Go,
        }
    }

    /// a tick of `loop`, whose body may make no calls: it never yields itself, the call of its
    /// body does (so it counts twice per round, as in C)
    pub fn tick_loop(&mut self) -> Option<Value> {
        if self.ticks > 1 {
            self.ticks -= 1;
        }
        self.tick_limits()
    }

    #[inline]
    fn tick_limits(&mut self) -> Option<Value> {
        if self.limit != 0 {
            if self.limit == 1 {
                return Some(self.error("Out of quota"));
            }
            self.limit -= 1;
        }
        // the clock is read every 256 calls; once out of time, every call throws again (like the quota)
        if self.time_limit < 0.0
            || (self.time_limit > 0.0
                && self.ticks & 255 == 0
                && self.run_time + (self.clock)() - self.run_start > self.time_limit)
        {
            self.time_limit = -1.0;
            return Some(self.error("Out of time"));
        }
        None
    }

    /// a tick for a call the interpreter does itself (an operator, a change in place): only when it
    /// neither yields, throws nor reads the clock; false, and nothing counted, when it would
    #[inline]
    pub fn tick_quick(&mut self) -> bool {
        if self.ticks <= 1
            || self.limit == 1
            || self.time_limit < 0.0
            || (self.time_limit > 0.0 && (self.ticks - 1) & 255 == 0)
        {
            return false;
        }
        self.ticks -= 1;
        if self.limit > 1 {
            self.limit -= 1;
        }
        true
    }

    /// take back a tick_quick, for a call that is made after all
    #[inline]
    pub fn untick(&mut self) {
        self.ticks += 1;
        if self.limit > 0 {
            self.limit += 1;
        }
    }

    /// the current task lets the others run first; it makes call when it goes on
    pub fn yield_call(&mut self, call: Gc<Args>) {
        let task = self.task.clone();
        task.inner.borrow_mut().start = Some(Start::Call(call));
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task);
        self.suspend = true;
    }

    pub(crate) fn task_done_main(&mut self, task: &Gc<Task>, d: Delivery) {
        self.task_done(task, d)
    }

    fn task_done(&mut self, task: &Gc<Task>, d: Delivery) {
        let d = d.map(Value::first);
        task.state.set(if d.is_err() { TaskState::Error } else { TaskState::Done });
        let (waiters, stack) = {
            let mut t = task.inner.borrow_mut();
            t.result = Some(d.clone());
            (std::mem::take(&mut t.waiters), t.error_stack.clone())
        };
        for (w, passive) in waiters {
            if passive {
                let v = match &d { Ok(v) | Err(v) => v.clone() };
                self.ready(&w, Ok(v));
                continue;
            }
            // the error goes on in the tasks that wait, with the stack of where it was thrown
            if let (Err(e), Some(stack)) = (&d, &stack) {
                let mut wt = w.inner.borrow_mut();
                wt.error_value = Some(e.clone());
                wt.error_stack = Some(stack.clone());
            }
            self.ready(&w, d.clone());
        }
    }
}

// ---- what the collector sees (heap.rs) ----

fn trace_delivery(t: &mut crate::heap::Tracer, d: &Option<Delivery>) {
    match d {
        Some(Ok(v)) | Some(Err(v)) => t.value(v),
        None => {}
    }
}

impl crate::heap::Trace for Task {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        let Ok(i) = self.inner.try_borrow() else { return };
        match &i.start {
            Some(Start::Call(a)) => t.gc(a),
            Some(Start::Frame(f)) => t.gc(f),
            Some(Start::Value(v)) => t.value(v),
            None => {}
        }
        trace_delivery(t, &i.resume);
        i.stack.iter().for_each(|f| crate::vm::trace_frame(f, t));
        t.values(i.error_value.iter().chain(i.caught_handler.iter()));
        t.opt(&i.error_stack);
        trace_delivery(t, &i.result);
        i.waiters.iter().for_each(|(w, _)| t.gc(w));
        t.opt(&i.wait_for);
        t.opt(&i.journal);
        t.opt(&i.tape);
        t.opt(&i.trace);
        t.opt(&i.swap);
        t.opt(&i.locals);
        t.values(i.locks.iter());
        t.opt(&i.yields);
    }
    fn clear_cells(&self) {
        let Ok(mut i) = self.inner.try_borrow_mut() else { return };
        i.start = None;
        i.resume = None;
        i.stack.clear();
        i.error_value = None;
        i.caught_handler = None;
        i.error_stack = None;
        i.result = None;
        i.waiters.clear();
        i.wait_for = None;
        i.journal = None;
        i.tape = None;
        i.trace = None;
        i.swap = None;
        i.locals = None;
        i.locks.clear();
        i.yields = None;
    }
}

impl crate::heap::Trace for Vec<(Gc<crate::code::Code>, Value)> {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        self.iter().for_each(|(_, v)| t.value(v));
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use crate::heap::gc;

    fn task(id: u64) -> Gc<Task> {
        gc(Task::new(id, 1000, NumCtx::default()))
    }

    #[test]
    fn a_lock_is_one_word() {
        assert_eq!(std::mem::size_of::<Lock>(), std::mem::size_of::<usize>());
        assert_eq!(std::mem::size_of::<LockOwner>(), 3 * std::mem::size_of::<usize>());
    }

    #[test]
    fn take_and_release() {
        let l = Lock::default();
        let a = task(1);
        assert!(l.is_free());
        assert!(l.take(&a));
        assert!(l.owned_by(&a));
        assert!(!l.take(&task(2)));
        assert!(l.release().is_none());
        assert!(l.is_free());
        assert_eq!(a.owners_used.get(), 0);
    }

    #[test]
    fn line_is_fifo() {
        let l = Lock::default();
        let ts: Vec<_> = (0..20).map(task).collect();
        assert!(l.take(&ts[0]));
        for t in &ts[1..] {
            assert!(!l.join(t));
        }
        for t in &ts[1..] {
            let next = l.release().expect("a task in line");
            assert!(Gc::ptr_eq(&next, t));
            assert!(l.owned_by(t));
        }
        assert!(l.release().is_none());
        assert!(l.is_free());
        assert!(ts.iter().all(|t| t.owners_used.get() == 0));
    }

    #[test]
    fn joining_while_others_leave() {
        // the hint of the last in line is passed on, and stays right as tasks join and leave
        let l = Lock::default();
        let ts: Vec<_> = (0..50).map(task).collect();
        assert!(l.take(&ts[0]));
        let mut expect = std::collections::VecDeque::new();
        let mut next = 1;
        for round in 0..200 {
            if next < ts.len() && round % 3 != 2 {
                assert!(!l.join(&ts[next]));
                expect.push_back(next);
                next += 1;
            } else if let Some(i) = expect.pop_front() {
                let t = l.release().expect("a task in line");
                assert!(Gc::ptr_eq(&t, &ts[i]));
            }
        }
        while let Some(i) = expect.pop_front() {
            assert!(Gc::ptr_eq(&l.release().unwrap(), &ts[i]));
        }
        assert!(l.release().is_none());
    }

    #[test]
    fn many_locks_and_gaps() {
        // more locks than fit in the task: boxed LockOwners, reused after out of order releases
        let a = task(1);
        let locks: Vec<Lock> = (0..10).map(|_| Lock::default()).collect();
        for l in &locks {
            assert!(l.take(&a));
        }
        assert_eq!(a.owners_used.get(), 10);
        assert_eq!(a.more_owners.borrow().len(), 10 - INLINE_OWNERS);
        for i in [3, 0, 7] {
            locks[i].release();
        }
        assert!(a.owners_gap.get());
        for i in [3, 0, 7] {
            assert!(locks[i].take(&a));
        }
        assert_eq!(a.more_owners.borrow().len(), 10 - INLINE_OWNERS, "free ones are reused");
        for l in locks.iter().rev() {
            l.release();
        }
        assert_eq!(a.owners_used.get(), 0);
        assert!(!a.owners_gap.get());
    }

    #[test]
    fn waiting_while_holding() {
        // a task that holds one lock and waits for another uses two LockOwners
        let (l1, l2) = (Lock::default(), Lock::default());
        let (a, b) = (task(1), task(2));
        assert!(l1.take(&a));
        assert!(l2.take(&b));
        assert!(!l2.join(&a));
        assert!(!l1.join(&b));
        assert_eq!(a.owners_used.get(), 2);
        let t = l2.release().unwrap();
        assert!(Gc::ptr_eq(&t, &a));
        assert!(l2.owned_by(&a) && l1.owned_by(&a));
        let t = l1.release().unwrap();
        assert!(Gc::ptr_eq(&t, &b));
        l2.release();
        l1.release();
        assert_eq!(a.owners_used.get() + b.owners_used.get(), 0);
    }
}
