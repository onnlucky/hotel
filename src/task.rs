// Tasks: lightweight threads of hotel code, run one at a time by a single worker.
//
// A task owns a stack of frames. The VM runs the current task's stack (Vm::stack); switching tasks
// swaps the stack and the state that belongs to a task (its depth limit, number settings and last
// error) in and out. Hotel code never runs on the host stack, so a task that waits just stops: a
// native returns Flow::Wait, the frame that called it is on the task's stack, and the task is
// resumed with what it waited for (a value, or an error to throw), delivered to that frame.
//
// Tasks are scheduled in order: a task made ready goes to the end of the run queue. The program
// ends when the main task is done, whatever other tasks still have to do.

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
    /// somebody got its result, or the error it threw
    pub seen: Cell<bool>,
    /// registered in HostState::failed so Drop / clear_cells can report or unlink it
    pub failed_tracked: Cell<bool>,
    /// how many StackTraces refer to it (that of its own error does)
    pub stacks: Cell<i32>,
    /// currently parked in a journal's parked list (skip scheduler_after_run while paused)
    pub journal_parked: Cell<bool>,
    /// the id of the timer or command of the host it waits for, or did the last time (Vm::cancel_wait)
    pub awaits: Cell<u64>,
    /// its places in the lines of locks, one per lock it holds or waits for (see LockOwner); the
    /// first ones in the task, more boxed in a list that only grows, so none of them ever moves
    owners: [LockOwner; INLINE_OWNERS],
    #[expect(clippy::vec_box, reason = "a lock points to its owner, which so may not move when the list grows")]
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
    /// what this parked task is waiting on (lock, task, queue, or message)
    pub(crate) waiting: Option<crate::natives::tasks::Waiting>,
    pub background: bool,
    /// see the fields of the same name on Vm, swapped in while it runs
    pub ticks: i64,
    pub limit: u64,
    pub init_limit: u64,
    pub time_limit: f64,
    pub init_time_limit: f64,
    pub run_time: f64,
    pub run_start: f64,
    pub aborted: bool,
    pub own_limit: bool,
    pub own_time_limit: bool,
    pub journal: Option<Gc<crate::journal::Journal>>,
    pub tape: Option<Gc<crate::journal::Tape>>,
    pub taping: i64,
    pub trace: Option<Gc<crate::trace::Trace>>,
    pub error_traced: bool,
    pub swap: Option<Gc<crate::vm::Swaps>>,
    pub locals: Option<Gc<crate::collections::Object>>,
    /// what _with_lock holds for it (by identity): with one worker a lock only marks ownership
    pub locks: Vec<Value>,
    /// what Task.add posts to it and task.get takes (_task_add), made when first used
    pub yields: Option<Gc<crate::natives::tasks::Queue>>,
    /// if set, this task (and children) is scheduled by this controller
    pub scheduler: Option<Gc<Scheduler>>,
    /// true when controller explicitly put this task on run_q for one step
    pub step_granted: bool,
    /// true when resuming from a lock pause (so invoke does not pause again for the same call)
    pub lock_pause_resume: bool,
    /// parked action metadata for the controller
    pub pending_kind: Option<&'static str>,
    pub pending_target: Option<Value>,
    pub pending_immutable: bool,
    pub pending_random_offset: Option<Value>,
}

/// Controller for deterministic / systematic scheduling of a group of tasks (inherited by children).
pub struct Scheduler {
    pub ready: RefCell<Vec<Gc<Task>>>,
    pub joins: RefCell<Vec<(Gc<Task>, Gc<Task>)>>,
    pub active: RefCell<Option<Gc<Task>>>,
    pub controller: RefCell<Option<Gc<Task>>>,
    pub event: RefCell<Option<&'static str>>,
    pub target: RefCell<Option<Value>>,
    pub pause_on_lock: Cell<bool>,
    pub pause_on_random: Cell<bool>,
    pub wait_mode: Cell<bool>,
}

impl Scheduler {
    pub fn new(pause_on_lock: bool, pause_on_random: bool) -> Scheduler {
        Scheduler {
            ready: RefCell::new(Vec::new()),
            joins: RefCell::new(Vec::new()),
            active: RefCell::new(None),
            controller: RefCell::new(None),
            event: RefCell::new(None),
            target: RefCell::new(None),
            pause_on_lock: Cell::new(pause_on_lock),
            pause_on_random: Cell::new(pause_on_random),
            wait_mode: Cell::new(false),
        }
    }

    /// a task waits in Scheduler.wait until one of the tasks here is ready
    pub fn waits(&self) -> bool {
        self.wait_mode.get() && self.controller.borrow().as_ref().is_some_and(|c| c.state.get() == TaskState::Wait)
    }
}

impl Opaque for Scheduler {
    fn kind_name(&self) -> &'static str {
        "Scheduler"
    }
    fn to_text(&self, v: &Value) -> String {
        format!("<Scheduler@{}>", crate::print::addr_text(v))
    }
}

impl crate::heap::Trace for Scheduler {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(r) = self.ready.try_borrow() {
            r.iter().for_each(|task| t.gc(task));
        }
        if let Ok(j) = self.joins.try_borrow() {
            j.iter().for_each(|(a, b)| {
                t.gc(a);
                t.gc(b);
            });
        }
        if let Ok(a) = self.active.try_borrow() {
            t.opt(&*a);
        }
        if let Ok(c) = self.controller.try_borrow() {
            t.opt(&*c);
        }
        if let Ok(tgt) = self.target.try_borrow() {
            if let Some(v) = tgt.as_ref() {
                t.value(v);
            }
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut r) = self.ready.try_borrow_mut() {
            r.clear();
        }
        if let Ok(mut j) = self.joins.try_borrow_mut() {
            j.clear();
        }
        if let Ok(mut a) = self.active.try_borrow_mut() {
            *a = None;
        }
        if let Ok(mut c) = self.controller.try_borrow_mut() {
            *c = None;
        }
        if let Ok(mut tgt) = self.target.try_borrow_mut() {
            *tgt = None;
        }
    }
}

// ---- locks ----
//
// Every mutable value (a MutableList, MutableMap, MutableSet, MutableBytes, Buffer, an object of a
// class with var fields) has a lock, so that it works as an actor: a call on it is a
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
// waiting for it are a line behind that LockOwner: each LockOwner's `next` is the one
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
                let mut more = task.more_owners.borrow_mut();
                more.push(Box::new(LockOwner::default()));
                &**more.last().unwrap() as *const LockOwner as usize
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
        self.head().and_then(|o| o.task()).is_some_and(|t| Gc::ptr_eq(t, task))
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
        if let Err(tasks) = self.wait_for(Some(crate::natives::tasks::Waiting::Lock(v.clone()))) {
            return Err(self.deadlock_error(&tasks, v));
        }
        let me = self.task.clone();
        if l.join(&me) {
            // free after all: it holds the lock, and runs again right away
            me.inner.borrow_mut().waiting = None;
            self.requeue(&me);
        }
        Ok(())
    }

    /// a call on v while another task holds its lock: the task waits its turn, then makes the call
    /// holding the lock, and lets go of it when that is done
    #[cold]
    #[inline(never)]
    /// a call that waited for the lock of a user object: what the send found before (a var field)
    /// may have changed since, so a field read gives the value as it is now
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
            t.inner.borrow_mut().waiting = None;
            self.requeue(&t);
        }
    }
}

/// how many calls a task makes before it lets the other tasks run
pub const START_TICKS: i64 = 10_000;

/// what a call may do, by the task's ticks
pub enum Tick {
    Go,
    /// let the other tasks run first
    Yield,
    /// pause on limit (quota or time) in a limit-pausing journal
    LimitPause(&'static str),
    /// out of quota or time
    Throw(Value),
}

/// result of checking quota / time limits
pub enum LimitCheck {
    Go,
    Pause(&'static str),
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
            seen: Cell::new(false),
            failed_tracked: Cell::new(false),
            stacks: Cell::new(0),
            journal_parked: Cell::new(false),
            awaits: Cell::new(0),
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
                waiting: None,
                background: false,
                ticks: START_TICKS,
                limit: 0,
                init_limit: 0,
                time_limit: 0.0,
                init_time_limit: 0.0,
                run_time: 0.0,
                run_start: 0.0,
                aborted: false,
                own_limit: false,
                own_time_limit: false,
                journal: None,
                tape: None,
                taping: 0,
                trace: None,
                error_traced: false,
                swap: None,
                locals: None,
                locks: Vec::new(),
                yields: None,
                scheduler: None,
                step_granted: false,
                lock_pause_resume: false,
                pending_kind: None,
                pending_target: None,
                pending_immutable: false,
                pending_random_offset: None,
            }),
            owners: Default::default(),
            more_owners: RefCell::new(Vec::new()),
            owners_used: Cell::new(0),
            owners_gap: Cell::new(false),
        }
    }
    /// is an error it threw to be printed when nobody asks for it: not when it was aborted, nor in the
    /// live editor and explore, which follow their tasks themselves
    pub fn reports(&self) -> bool {
        let t = self.inner.borrow();
        !(self.seen.get() || t.aborted || t.journal.is_some() || t.tape.is_some() || t.trace.is_some() || t.scheduler.is_some())
    }
    pub fn is_done(&self) -> bool {
        matches!(self.state.get(), TaskState::Done | TaskState::Error)
    }
}

impl Opaque for Task {
    fn kind_name(&self) -> &'static str {
        "Task"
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
            i.limit = self.init_limit;
            i.init_limit = self.init_limit;
            i.time_limit = self.init_time_limit;
            i.init_time_limit = self.init_time_limit;
            i.own_limit = self.own_limit;
            i.own_time_limit = self.own_time_limit;
            i.journal = self.journal.clone();
            i.tape = self.tape.clone();
            i.trace = self.trace.clone();
            i.swap = self.swap.clone();
            i.locals = self.locals.clone();
            i.scheduler = self.scheduler.clone();
        }
        t
    }

    pub fn task_scheduler(&self, task: &Gc<Task>) -> Option<Gc<Scheduler>> {
        if Gc::ptr_eq(task, &self.task) {
            self.scheduler.clone()
        } else {
            task.inner.borrow().scheduler.clone()
        }
    }

    pub fn scheduler_should_pause_lock(&self) -> bool {
        self.scheduler.as_ref().is_some_and(|s| s.pause_on_lock.get())
    }

    pub fn scheduler_should_pause_random(&self) -> bool {
        self.scheduler.as_ref().is_some_and(|s| s.pause_on_random.get())
    }

    pub fn scheduler_park(&mut self, sched: &Gc<Scheduler>, task: &Gc<Task>) {
        {
            let mut r = sched.ready.borrow_mut();
            if !r.iter().any(|t| Gc::ptr_eq(t, task)) {
                r.push(task.clone());
            }
        }
        if sched.wait_mode.get() {
            sched.wait_mode.set(false);
            let ctrl = sched.controller.borrow_mut().take();
            if let Some(ctrl) = ctrl {
                self.ready(&ctrl, Ok(Value::Null));
            }
        }
    }

    /// is a task that is not in the background in Scheduler.wait
    pub fn has_scheduler_wait(&self) -> bool {
        self.waiting_schedulers
            .iter()
            .any(|s| s.waits() && s.controller.borrow().as_ref().is_some_and(|c| !c.inner.borrow().background))
    }

    /// nothing goes on any more that could make a task of a scheduler ready: a task in Scheduler.wait looks again,
    /// and gives false. One at a time, as two would each see the other as something that goes on. False if none waits
    pub fn wake_scheduler_wait(&mut self) -> bool {
        while let Some(sched) = self.waiting_schedulers.pop() {
            if sched.waits() {
                sched.wait_mode.set(false);
                let ctrl = sched.controller.borrow_mut().take();
                if let Some(ctrl) = ctrl {
                    self.ready(&ctrl, Ok(Value::Null));
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn scheduler_pause_lock_call(&mut self, call: Gc<Args>, v: Value) -> Delivery {
        let sched = self.scheduler.clone().expect("scheduler_pause_lock_call without scheduler");
        let imm = match (&call.target, &call.method) {
            (Some(Value::UObject(o)), Some(m)) if call.data.is_empty() && call.names.is_none() => {
                crate::natives::classes::is_immutable_field(o, m, self)
            }
            _ => false,
        };
        let me = self.task.clone();
        {
            let mut inner = me.inner.borrow_mut();
            inner.start = Some(Start::Call(call));
            inner.lock_pause_resume = true;
            inner.pending_kind = Some("lock");
            inner.pending_target = Some(v.clone());
            inner.pending_immutable = imm;
            inner.waiting = None;
        }
        *sched.event.borrow_mut() = Some("lock");
        *sched.target.borrow_mut() = Some(v);
        me.state.set(TaskState::Wait);
        self.scheduler_park(&sched, &me);
        self.suspend = true;
        Ok(Value::Null)
    }

    pub fn scheduler_pause_with_lock(&mut self, v: Value) {
        let sched = self.scheduler.clone().expect("scheduler_pause_with_lock without scheduler");
        let me = self.task.clone();
        {
            let mut inner = me.inner.borrow_mut();
            inner.pending_kind = Some("lock");
            inner.pending_target = Some(v.clone());
            inner.pending_immutable = false;
            inner.waiting = None;
        }
        *sched.event.borrow_mut() = Some("lock");
        *sched.target.borrow_mut() = Some(v);
        me.state.set(TaskState::Wait);
        self.scheduler_park(&sched, &me);
    }

    pub fn scheduler_pause_random(&mut self, upto: i64, offset: Option<Value>) -> crate::vm::Flow {
        let sched = self.scheduler.clone().expect("scheduler_pause_random without scheduler");
        let me = self.task.clone();
        {
            let mut inner = me.inner.borrow_mut();
            inner.pending_kind = Some("random");
            inner.pending_target = Some(Value::Int(upto));
            inner.pending_immutable = false;
            inner.pending_random_offset = offset;
            inner.waiting = None;
        }
        *sched.event.borrow_mut() = Some("random");
        *sched.target.borrow_mut() = Some(Value::Int(upto));
        me.state.set(TaskState::Wait);
        self.scheduler_park(&sched, &me);
        crate::vm::Flow::Wait
    }

    fn scheduler_after_run(&mut self, task: &Gc<Task>, sched: &Gc<Scheduler>) {
        *sched.active.borrow_mut() = None;
        let ctrl = sched.controller.borrow_mut().take();
        let ev = sched.event.borrow_mut().take();
        let tgt = sched.target.borrow_mut().take();
        let Some(ctrl) = ctrl else { return };

        let (ev_name, tgt_val) = match ev {
            Some(e) => (e, tgt.unwrap_or(Value::Null)),
            None => match task.state.get() {
                TaskState::Done => {
                    let v = task.inner.borrow().result.clone().and_then(|r| r.ok()).unwrap_or(Value::Null);
                    ("done", v)
                }
                TaskState::Error => {
                    let v = task.inner.borrow().result.clone().and_then(|r| r.err()).unwrap_or(Value::Null);
                    ("error", v)
                }
                TaskState::Wait => {
                    let w = task.inner.borrow().waiting.as_ref().and_then(|w| w.target_value()).unwrap_or(Value::Null);
                    ("wait", w)
                }
                _ => ("yield", Value::Null),
            },
        };
        let mut obj = crate::collections::Object::empty();
        obj = obj.set(&crate::value::sym("event"), Value::str(ev_name));
        obj = obj.set(&crate::value::sym("target"), tgt_val);
        obj = obj.set(&crate::value::sym("task"), Value::Opaque(task.clone().into_opaque()));
        self.ready(&ctrl, Ok(Value::Object(obj)));
    }

    /// start a task: it runs start when its turn comes
    pub fn start_task(&mut self, task: &Gc<Task>, start: Start) {
        if let Some(j) = task.inner.borrow().journal.clone() {
            j.tasks.borrow_mut().push(task.clone());
        }
        if let Some(sched) = self.task_scheduler(task) {
            {
                let mut t = task.inner.borrow_mut();
                t.start = Some(start);
                t.waiting = None;
                t.pending_kind = Some("start");
                t.pending_target = None;
                t.pending_immutable = false;
            }
            task.state.set(TaskState::Wait);
            self.scheduler_park(&sched, task);
            return;
        }
        task.inner.borrow_mut().start = Some(start);
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task.clone());
    }

    /// a waiting task can go on: with this value, or this error thrown
    pub fn ready(&mut self, task: &Gc<Task>, resume: Delivery) {
        let park_sched = {
            let mut t = task.inner.borrow_mut();
            t.resume = Some(resume);
            t.waiting = None;
            let has = if Gc::ptr_eq(task, &self.task) { self.scheduler.is_some() } else { t.scheduler.is_some() };
            if has {
                if t.step_granted {
                    t.step_granted = false;
                    None
                } else {
                    if t.pending_kind.is_none() {
                        t.pending_kind = Some("ready");
                        t.pending_target = None;
                        t.pending_immutable = false;
                    }
                    if Gc::ptr_eq(task, &self.task) { self.scheduler.clone() } else { t.scheduler.clone() }
                }
            } else {
                None
            }
        };
        if let Some(sched) = park_sched {
            task.state.set(TaskState::Wait);
            self.scheduler_park(&sched, task);
            return;
        }
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task.clone());
    }

    /// a parked task runs again when its turn comes, as it was (what it resumes with kept)
    pub fn requeue(&mut self, task: &Gc<Task>) {
        let park_sched = {
            let mut t = task.inner.borrow_mut();
            let sched = if Gc::ptr_eq(task, &self.task) { self.scheduler.clone() } else { t.scheduler.clone() };
            if let Some(s) = sched {
                if t.step_granted {
                    t.step_granted = false;
                    None
                } else {
                    if t.pending_kind.is_none() {
                        t.pending_kind = Some("ready");
                        t.pending_target = None;
                        t.pending_immutable = false;
                    }
                    Some(s)
                }
            } else {
                None
            }
        };
        if let Some(sched) = park_sched {
            task.state.set(TaskState::Wait);
            self.scheduler_park(&sched, task);
            return;
        }
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task.clone());
    }

    /// the current task waits (a native then returns Flow::Wait); when waiting on a lock or task,
    /// checks for deadlocks and returns Err with the tasks in the cycle
    pub(crate) fn wait_for(&mut self, waiting: Option<crate::natives::tasks::Waiting>) -> Result<(), Vec<Gc<Task>>> {
        let me = self.task.clone();
        if let Some(other) = waiting.as_ref().and_then(|w| w.owner()) {
            let mut chain = vec![me.clone()];
            let mut at = Some(other);
            while let Some(t) = at {
                if Gc::ptr_eq(&t, &me) {
                    return Err(chain);
                }
                if t.state.get() != TaskState::Wait {
                    break;
                }
                chain.push(t.clone());
                at = t.inner.borrow().waiting.as_ref().and_then(|w| w.owner());
            }
        }
        me.inner.borrow_mut().waiting = waiting;
        me.state.set(TaskState::Wait);
        Ok(())
    }

    /// run tasks until main is done; its result
    /// run a task until it waits or is done
    pub(crate) fn run_task_now(&mut self, task: Gc<Task>) {
        // a task whose journal (or ancestor) is paused does not run: it is parked until resumed
        let paused = task
            .inner
            .borrow()
            .journal
            .as_ref()
            .and_then(crate::journal::Journal::paused_root);
        if let Some(j) = paused {
            task.state.set(TaskState::Wait);
            task.journal_parked.set(true);
            j.parked.borrow_mut().push(task);
            return;
        }
        let outer = std::mem::replace(&mut self.task, task.clone());
        self.switch(&task);
        task.state.set(TaskState::Run);
        if self.time_limit > 0.0 {
            self.run_start = (self.clock)();
        }
        let (start, resume, lock_pause_resume) = {
            let mut t = task.inner.borrow_mut();
            let lpr = t.lock_pause_resume;
            t.lock_pause_resume = false;
            (t.start.take(), t.resume.take(), lpr)
        };
        let d = match start {
            Some(Start::Call(call)) => {
                if lock_pause_resume
                    && (self.aborted
                        || (self.limit == 1
                            && (self.own_limit || self.journal_limit_pause_root().is_none())))
                {
                    let e = self.error("Out of quota");
                    self.throw(e)
                } else {
                    if lock_pause_resume {
                        self.lock_pause_granted = true;
                    }
                    let call = self.resolve_again(call);
                    self.invoke(call)
                }
            }
            Some(Start::Value(v)) => Ok(v),
            Some(Start::Frame(f)) => match self.push_frame_value(&f) {
                crate::vm::Flow::Throw(e) => self.throw(e),
                _ => Ok(Value::Null),
            },
            None => match resume {
                Some(Err(e)) => self.throw(e),
                Some(Ok(v)) => Ok(v),
                None => Ok(Value::Null),
            },
        };
        self.lock_pause_granted = false;
        let d = if self.suspend { d } else { self.run_until(0, d) };
        let waits = std::mem::replace(&mut self.suspend, false);
        if self.time_limit > 0.0 {
            self.run_time += (self.clock)() - self.run_start;
        }
        let has_sched = self.scheduler.is_some();
        self.switch(&task);
        self.task = outer;
        if !waits {
            self.task_done(&task, d);
        }
        if has_sched && !task.journal_parked.get() {
            let sched = task.inner.borrow().scheduler.clone();
            if let Some(sched) = sched {
                let is_active = sched.active.borrow().as_ref().is_some_and(|a| Gc::ptr_eq(a, &task));
                if is_active {
                    self.scheduler_after_run(&task, &sched);
                }
            }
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
        std::mem::swap(&mut self.init_limit, &mut t.init_limit);
        std::mem::swap(&mut self.time_limit, &mut t.time_limit);
        std::mem::swap(&mut self.init_time_limit, &mut t.init_time_limit);
        std::mem::swap(&mut self.run_time, &mut t.run_time);
        std::mem::swap(&mut self.run_start, &mut t.run_start);
        std::mem::swap(&mut self.aborted, &mut t.aborted);
        std::mem::swap(&mut self.own_limit, &mut t.own_limit);
        std::mem::swap(&mut self.own_time_limit, &mut t.own_time_limit);
        std::mem::swap(&mut self.journal, &mut t.journal);
        std::mem::swap(&mut self.tape, &mut t.tape);
        std::mem::swap(&mut self.taping, &mut t.taping);
        std::mem::swap(&mut self.trace, &mut t.trace);
        std::mem::swap(&mut self.error_traced, &mut t.error_traced);
        std::mem::swap(&mut self.swap, &mut t.swap);
        std::mem::swap(&mut self.locals, &mut t.locals);
        std::mem::swap(&mut self.scheduler, &mut t.scheduler);
    }

    pub fn journal_limit_pause_root(&self) -> Option<Gc<crate::journal::Journal>> {
        self.journal.as_ref().and_then(crate::journal::Journal::limit_pause_root)
    }

    fn park_current_on_limit(&mut self, kind: &'static str) {
        let root = self.journal_limit_pause_root().expect("park_current_on_limit without limit_pause");
        let me = self.task.clone();
        me.state.set(TaskState::Wait);
        me.journal_parked.set(true);
        root.parked.borrow_mut().push(me.clone());
        root.paused.set(true);
        let hit = {
            let mut lh = root.limit_hit.borrow_mut();
            if lh.is_none() {
                *lh = Some(kind);
                *root.limit_task.borrow_mut() = Some(me);
            }
            lh.unwrap()
        };
        let waiter = root.limit_waiter.borrow_mut().take();
        if let Some(w) = waiter {
            *root.limit_root.borrow_mut() = None;
            self.ready(&w, Ok(Value::str(hit)));
        }
    }

    pub fn park_call_on_limit(&mut self, call: Gc<Args>, kind: &'static str) {
        self.task.inner.borrow_mut().start = Some(Start::Call(call));
        self.park_current_on_limit(kind);
        self.suspend = true;
    }

    pub fn park_frame_on_limit(&mut self, kind: &'static str) {
        self.park_current_on_limit(kind);
    }

    pub fn unpark_journal(&mut self, j: &Gc<crate::journal::Journal>) -> usize {
        let parked = std::mem::take(&mut *j.parked.borrow_mut());
        let n = parked.len();
        for t in parked {
            t.journal_parked.set(false);
            let is_active = {
                let inner = t.inner.borrow();
                inner.scheduler.as_ref().is_some_and(|s| {
                    s.active.borrow().as_ref().is_some_and(|a| Gc::ptr_eq(a, &t))
                })
            };
            if is_active {
                t.inner.borrow_mut().step_granted = true;
            }
            self.requeue(&t);
        }
        n
    }

    /// a tick that only counts, as most: the task has no quota or time limit, and does not yield now;
    /// false, and nothing counted, when tick must look at it
    #[inline(always)]
    pub fn tick_plain(&mut self) -> bool {
        if self.ticks <= 1 || self.limit | self.time_limit.to_bits() != 0 {
            return false;
        }
        self.ticks -= 1;
        true
    }

    /// a call: count it against the quota and time limit of the task; every START_TICKS calls the
    /// task lets the others run
    #[inline(always)]
    pub fn tick(&mut self) -> Tick {
        if self.tick_plain() {
            return Tick::Go;
        }
        self.tick_full()
    }

    #[inline(never)]
    fn tick_full(&mut self) -> Tick {
        self.ticks -= 1;
        if self.ticks <= 0 {
            self.ticks = START_TICKS;
            return Tick::Yield;
        }
        match self.tick_limits() {
            LimitCheck::Go => Tick::Go,
            LimitCheck::Pause(kind) => Tick::LimitPause(kind),
            LimitCheck::Throw(e) => Tick::Throw(e),
        }
    }

    /// a tick of `loop`, whose body may make no calls: it never yields itself, the call of its
    /// body does (so it counts twice per round)
    pub fn tick_loop(&mut self) -> LimitCheck {
        if self.ticks > 1 {
            self.ticks -= 1;
        }
        self.tick_limits()
    }

    #[inline]
    fn tick_limits(&mut self) -> LimitCheck {
        if self.limit != 0 {
            if self.limit == 1 {
                if !self.aborted && !self.own_limit && self.journal_limit_pause_root().is_some() {
                    return LimitCheck::Pause("quota");
                }
                return LimitCheck::Throw(self.error("Out of quota"));
            }
            self.limit -= 1;
        }
        // the clock is read every 256 calls; once out of time, every call throws again (like the quota)
        if self.time_limit < 0.0
            || (self.time_limit > 0.0
                && self.ticks & 255 == 0
                && self.run_time + (self.clock)() - self.run_start > self.time_limit)
        {
            if !self.aborted
                && !self.own_time_limit
                && self.time_limit > 0.0
                && self.journal_limit_pause_root().is_some()
            {
                return LimitCheck::Pause("time");
            }
            self.time_limit = -1.0;
            return LimitCheck::Throw(self.error("Out of time"));
        }
        LimitCheck::Go
    }

    /// a tick for a call the interpreter does itself (an operator, a change in place): only when it
    /// neither yields, throws nor reads the clock; false, and nothing counted, when it would
    #[inline(always)]
    pub fn tick_quick(&mut self) -> bool {
        self.tick_plain() || self.tick_quick_limited()
    }
    #[inline(never)]
    fn tick_quick_limited(&mut self) -> bool {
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

    /// tick_quick for n calls at once, that run nothing else: all or none
    #[inline]
    pub fn tick_quick_n(&mut self, n: i64) -> bool {
        if self.ticks > n && self.limit | self.time_limit.to_bits() == 0 {
            self.ticks -= n;
            return true;
        }
        if self.ticks <= n
            || (self.limit != 0 && self.limit <= n as u64)
            || self.time_limit < 0.0
            || (self.time_limit > 0.0 && (self.ticks - 1) & 255 < n)
        {
            return false;
        }
        self.ticks -= n;
        if self.limit > 1 {
            self.limit -= n as u64;
        }
        true
    }

    /// a native did the work of about n calls: the next call counts for all of them, and looks at the clock
    pub fn spend(&mut self, n: i64) {
        self.ticks = ((self.ticks - n) & !255).max(0) + 1;
        if self.limit > 1 {
            self.limit = self.limit.saturating_sub(n as u64).max(1);
        }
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
        if let Some(sched) = self.scheduler.clone() {
            {
                let mut inner = task.inner.borrow_mut();
                inner.start = Some(Start::Call(call));
                inner.pending_kind = Some("yield");
                inner.pending_target = None;
                inner.pending_immutable = false;
            }
            *sched.event.borrow_mut() = Some("yield");
            *sched.target.borrow_mut() = None;
            task.state.set(TaskState::Wait);
            self.scheduler_park(&sched, &task);
            self.suspend = true;
            return;
        }
        task.inner.borrow_mut().start = Some(Start::Call(call));
        task.state.set(TaskState::Ready);
        self.run_q.push_back(task);
        self.suspend = true;
    }

    /// abort a task: it throws "Out of quota" on its next call, at once when it waits for a timer or the host
    pub fn abort_task(&mut self, task: &Gc<Task>) -> bool {
        if task.is_done() {
            return false;
        }
        if Gc::ptr_eq(task, &self.task) {
            self.aborted = true;
            self.limit = 1;
        } else {
            let mut inner = task.inner.borrow_mut();
            inner.aborted = true;
            inner.limit = 1;
        }
        self.cancel_wait(task);
        true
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
        if self.tr.trapped_task.as_ref().is_some_and(|t| Gc::ptr_eq(t, task)) {
            self.tr.trapped_task = None;
        }
        if !waiters.is_empty() {
            task.seen.set(true);
        } else if d.is_err() {
            task.failed_tracked.set(true);
            self.host.failed.push_back((task.id, TaskWeak::from_live(task)));
        }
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
        let mut cur = task.inner.borrow().journal.clone();
        while let Some(j) = cur {
            let wake = {
                let lr = j.limit_root.borrow();
                lr.as_ref().is_some_and(|r| Gc::ptr_eq(r, task))
            };
            if wake {
                if let Some(w) = j.limit_waiter.borrow_mut().take() {
                    *j.limit_root.borrow_mut() = None;
                    self.ready(&w, Ok(Value::str("done")));
                }
            }
            cur = j.parent.clone();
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
        if let Some(w) = i.waiting.as_ref() {
            w.trace(t);
        }
        t.opt(&i.journal);
        t.opt(&i.tape);
        t.opt(&i.trace);
        t.opt(&i.swap);
        t.opt(&i.locals);
        t.values(i.locks.iter());
        t.opt(&i.yields);
        t.opt(&i.scheduler);
        if let Some(v) = i.pending_target.as_ref() {
            t.value(v);
        }
        if let Some(v) = i.pending_random_offset.as_ref() {
            t.value(v);
        }
    }
    fn clear_cells(&self) {
        if self.failed_tracked.replace(false) {
            let msg = if self.reports() {
                self.seen.set(true);
                self.inner
                    .try_borrow()
                    .ok()
                    .and_then(|i| match &i.result {
                        Some(Err(e)) => Some(crate::print::tl_str(e)),
                        _ => None,
                    })
            } else {
                None
            };
            record_dead_failed(self.id, msg);
        }
        let Ok(mut i) = self.inner.try_borrow_mut() else { return };
        i.start = None;
        i.resume = None;
        i.stack.clear();
        i.error_value = None;
        i.caught_handler = None;
        i.error_stack = None;
        i.result = None;
        i.waiters.clear();
        i.waiting = None;
        i.journal = None;
        i.tape = None;
        i.trace = None;
        i.swap = None;
        i.locals = None;
        i.locks.clear();
        i.yields = None;
        i.scheduler = None;
        i.pending_target = None;
        i.pending_random_offset = None;
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        if self.failed_tracked.replace(false) {
            let msg = if self.reports() {
                self.seen.set(true);
                self.inner
                    .try_borrow()
                    .ok()
                    .and_then(|i| match &i.result {
                        Some(Err(e)) => Some(crate::print::tl_str(e)),
                        _ => None,
                    })
            } else {
                None
            };
            record_dead_failed(self.id, msg);
        }
    }
}

/// non-owning reference to a failed Task in HostState::failed so cycles can still be collected
pub struct TaskWeak(std::mem::ManuallyDrop<Gc<Task>>);

impl TaskWeak {
    pub fn from_live(task: &Gc<Task>) -> TaskWeak {
        // SAFETY: TaskWeak is ManuallyDrop and only dereferenced when take_dead_failed(id) is None
        TaskWeak(std::mem::ManuallyDrop::new(unsafe { std::ptr::read(task) }))
    }
    /// clone as a live Gc<Task> (caller must first confirm take_dead_failed(id) is None)
    pub fn upgrade(&self) -> Option<Gc<Task>> {
        if Gc::strong_count(&self.0) > 0 {
            Some((*self.0).clone())
        } else {
            None
        }
    }
}

thread_local! {
    /// failed tasks that were freed or cycle-collected while in HostState::failed: task id -> optional error text
    static DEAD_FAILED: RefCell<std::collections::HashMap<u64, Option<String>>> = Default::default();
}

fn record_dead_failed(id: u64, msg: Option<String>) {
    let _ = DEAD_FAILED.try_with(|d| {
        d.borrow_mut().insert(id, msg);
    });
}

pub fn take_dead_failed(id: u64) -> Option<Option<String>> {
    DEAD_FAILED.try_with(|d| d.borrow_mut().remove(&id)).ok().flatten()
}

/// extract `[error, stack]` from a failed task
pub fn task_lost_entry(task: &Task) -> (Value, Value) {
    let t = task.inner.borrow();
    let error = match &t.result {
        Some(Ok(v) | Err(v)) => v.clone(),
        None => Value::Null,
    };
    let stack = t.error_stack.clone().map_or(Value::Null, |s| Value::Opaque(s.into_opaque()));
    (error, stack)
}

impl crate::heap::Trace for crate::vm::Swaps {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        self.iter().for_each(|(c, v)| {
            t.gc(c);
            t.value(v);
        });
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
