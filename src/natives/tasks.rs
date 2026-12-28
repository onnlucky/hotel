// The natives of tasks (see task.rs) and message queues: `!expr` (_Task_new), the Task
// class and the methods of a task, MsgQueue, its input, and the messages sent to it.

use std::cell::RefCell;
use std::collections::VecDeque;

use crate::args::Args;
use crate::heap::{AnyOpaque, Gc};
use crate::task::{Scheduler, Start, Task, TaskState};
use crate::value::Value;
use crate::vm::{downcast_opaque, Flow, NativeFrame, Opaque, Step, Vm};

fn task_value(t: &Gc<Task>) -> Value {
    let o = t.clone().into_opaque();
    Value::Opaque(o)
}

pub fn as_task(v: Option<&Value>) -> Option<Gc<Task>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<Task>(o),
        _ => None,
    }
}

/// what a new task does: call a function, or give a value
fn start_of(vm: &Vm, args: &Args) -> Start {
    let v = args.block().cloned().unwrap_or_else(|| args.arg(0));
    if vm.is_callable(&v) {
        Start::Call(crate::heap::gc(Args::new(v, vec![])))
    } else {
        Start::Value(v)
    }
}

/// `!expr`: run expr (a function, called without arguments) in a new task; the task
fn task_new_bang(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let start = start_of(vm, args);
    let task = vm.new_task();
    vm.start_task(&task, start);
    task_value(&task).into()
}

/// what Task.new takes by name
const NEW_OPTIONS: &[&str] = &["block", "limit", "depth", "time", "journal", "tape", "trace", "swap", "scheduler"];

//. Task.new(limit, fn, depth, time): a new task, which runs code at the same time as other tasks
//. [fn] a function or block to start at once; `value` waits for its result; without it, start the task with `run`
//. `!f()` is shorthand for `Task.new: f()`
//. [limit] how many function calls it may make, then it throws "Out of quota"; default no limit
//. [depth] how deep calls may nest, then "Out of recursion"; 0 is no limit, default that of the current task
//. [time] how many seconds it may run, not counting waiting, then "Out of time"; default no limit
//. > Task.new(-> 1 + 1).value == 2
//. > t = Task.new(100_000, time=0.5): slow()
//
// It has more options, for the live editor; each is by default that of the current task, null is none:
// journal: from _journal_new, records the changes the task makes to var slots and mutable collections,
//   so _journal_undo can put them back
// tape: from _tape_new, records outside effects (io, time), to replay them when the task does them
//   again (see io.effect)
// trace: from _trace_new, records what the functions and blocks the live editor registered did (see
//   src/trace.rs)
// swap: a list of pairs [code, to]: in the task (and the tasks it starts) a call of a function whose
//   code is code (or that of a function) runs to instead, new code in the scope of the function
//   (compiled in a scope laid out the same, see _closure_with_code); undefined returns undefined
//   without running anything, a String throws it. The live editor runs a focused call with the code
//   as edited
fn task_class_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    // the function to run: a block, or the last argument
    let mut count = args.size();
    let mut code = args.block().filter(|b| !b.is_null()).cloned();
    if code.is_none() && count > 0 && vm.is_runnable(&args.arg(count - 1)) {
        count -= 1;
        code = Some(args.arg(count));
    }
    if count > 1 {
        let what = vm.preview(&args.arg(1));
        return vm.fail(format!("Task.new takes a limit and a function, not also: {}", what));
    }
    for (name, _) in args.named_pairs() {
        if !NEW_OPTIONS.contains(&name.as_str()) {
            return vm.fail(format!("Task.new has no option '{}', it has: limit, depth, time", name.as_str()));
        }
    }
    let limit = match args.named("limit") {
        Some(_) if count > 0 => return vm.fail("Task.new was given the limit twice"),
        Some(v) => Some(v.clone()),
        None if count > 0 => Some(args.arg(0)),
        None => None,
    };
    let in_limit_pause = vm.journal_limit_pause_root().is_some();
    let task = vm.new_task();
    {
        let mut t = task.inner.borrow_mut();
        // 0 is no limit, 1 is at the limit: one more than the calls it may make; default inherited
        match &limit {
            None | Some(Value::Undef(_)) => {}
            Some(Value::Null) => {
                t.limit = 0;
                t.init_limit = 0;
                t.own_limit = in_limit_pause;
            }
            Some(Value::Int(n)) if *n >= 0 => {
                t.limit = *n as u64 + 1;
                t.init_limit = t.limit;
                t.own_limit = in_limit_pause;
            }
            Some(v) => {
                let what = vm.preview(v);
                return vm.fail(format!("limit must be a whole number of calls >= 0, or null for no limit, not: {}", what));
            }
        }
        match args.get_named(&crate::value::Str::sym("depth")) {
            None | Some(Value::Undef(_)) | Some(Value::Null) => {}
            Some(Value::Int(n)) if *n >= 0 => t.max_depth = *n as usize,
            Some(v) => {
                let what = vm.preview(v);
                return vm.fail(format!("depth must be a whole number >= 0, not: {}", what));
            }
        }
        // journal=, tape=, trace=: those of the task, null for none (it inherits them otherwise)
        if let Some(v) = args.named("journal") {
            t.journal = super::journals::journal_of(Some(v));
            if t.journal.is_none() && !v.is_null() {
                return vm.fail("journal must be from _journal_new, or null");
            }
        }
        if let Some(v) = args.named("tape") {
            t.tape = super::journals::tape_of(Some(v));
            if t.tape.is_none() && !v.is_null() {
                return vm.fail("tape must be from _tape_new, or null");
            }
        }
        if let Some(v) = args.named("trace") {
            t.trace = match v {
                Value::Opaque(o) => crate::vm::downcast_opaque::<crate::trace::Trace>(o),
                _ => None,
            };
            if t.trace.is_none() && !v.is_null() {
                return vm.fail("trace must be from _trace_new, or null");
            }
        }
        match args.named("swap") {
            None | Some(Value::Undef(_)) => {}
            Some(Value::Null) => t.swap = None,
            Some(v) => match swap_list(v) {
                Ok(l) => t.swap = Some(crate::heap::gc(l)),
                Err(e) => return vm.fail(e),
            },
        }
        match args.get_named(&crate::value::Str::sym("time")) {
            None | Some(Value::Undef(_)) => {}
            Some(Value::Null) => {
                t.time_limit = 0.0;
                t.init_time_limit = 0.0;
                t.own_time_limit = in_limit_pause;
            }
            Some(v) if v.is_number() && crate::number::to_f64(v) >= 0.0 => {
                t.time_limit = crate::number::to_f64(v);
                t.init_time_limit = t.time_limit;
                t.own_time_limit = in_limit_pause;
            }
            Some(_) => return vm.fail("time must be a number of seconds >= 0"),
        }
        match args.named("scheduler") {
            None | Some(Value::Undef(_)) => {}
            Some(Value::Null) => t.scheduler = None,
            Some(v) => match opaque_of::<Scheduler>(Some(v)) {
                Some(s) => t.scheduler = Some(s),
                None => return vm.fail("scheduler must be a Scheduler or null"),
            },
        }
    }
    if let Some(code) = code {
        vm.start_task(&task, Start::Call(crate::heap::gc(Args::new(code, vec![]))));
    }
    task_value(&task).into()
}

//. Task.abort: stop the task at once; its `catch` handlers do not run, so what it was changing may be left half done
fn task_abort(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let task = match target_task(vm, args) {
        Ok(t) => t,
        Err(f) => return f,
    };
    vm.abort_task(&task);
    task_value(&task).into()
}

//. Task.current: the task this code runs on
fn task_current(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    task_value(&vm.task.clone()).into()
}

//. Task.id: the number of the current task; `task.id` gives that of another
fn task_class_id(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Int(vm.task.id as i64).into()
}

//. Task.sleep(seconds): pause this task while others go on
//. > Task.sleep(0.5)

//. Task.yield: let other tasks that are ready run first
fn task_yield(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let me = vm.task.clone();
    let _ = vm.wait_for(None);
    if vm.scheduler.is_some() {
        let sched = vm.scheduler.clone().unwrap();
        {
            let mut inner = me.inner.borrow_mut();
            inner.pending_kind = Some("yield");
            inner.pending_target = None;
            inner.pending_immutable = false;
        }
        *sched.event.borrow_mut() = Some("yield");
        *sched.target.borrow_mut() = None;
    }
    vm.ready(&me, Ok(Value::Null));
    Flow::Wait
}

fn target_task(vm: &Vm, args: &Args) -> Result<Gc<Task>, Flow> {
    as_task(args.target.as_ref()).ok_or_else(|| vm.fail("expected a Task"))
}

//. Task.run(fn): start the task: it calls a function or block; returns the task, use `value` to wait for its result
//. a task can run only once
//. > t = Task.new.run(-> 1 + 1); t.value == 2
fn task_run(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let task = match target_task(vm, args) {
        Ok(t) => t,
        Err(f) => return f,
    };
    if task.state.get() != TaskState::Init {
        return vm.fail("cannot reuse tasks");
    }
    let given = args.block().filter(|b| !b.is_null()).cloned().unwrap_or_else(|| args.arg(0));
    if !vm.is_runnable(&given) {
        let what = vm.preview(&given);
        return vm.fail(format!("run expects a function or block, not: {}", what));
    }
    vm.start_task(&task, Start::Call(crate::heap::gc(Args::new(given, vec![]))));
    task_value(&task).into()
}

fn task_id(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match target_task(vm, args) {
        Ok(t) => Value::Int(t.id as i64).into(),
        Err(f) => f,
    }
}

//. Task.isDone: true if the task has ended, with a result or an error
fn task_is_done(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match target_task(vm, args) {
        Ok(t) => Value::Bool(t.is_done()).into(),
        Err(f) => f,
    }
}

fn task_wait_impl(vm: &mut Vm, args: &Gc<Args>, passive: bool) -> Flow {
    let task = match target_task(vm, args) {
        Ok(t) => t,
        Err(f) => return f,
    };
    if let Some(sched) = vm.scheduler.clone() {
        let same_sched = vm.task_scheduler(&task).is_some_and(|s| Gc::ptr_eq(&s, &sched));
        if same_sched {
            sched.joins.borrow_mut().push((vm.task.clone(), task.clone()));
        }
    }
    if task.is_done() {
        task.seen.set(true);
        let (result, stack) = {
            let t = task.inner.borrow();
            (t.result.clone().unwrap_or(Ok(Value::Null)), t.error_stack.clone())
        };
        if passive {
            return match result { Ok(v) | Err(v) => v.into() };
        }
        return match result {
            Ok(v) => v.into(),
            Err(e) => {
                // thrown again here, with the stack of the task it was thrown in
                vm.rethrow_stack = stack;
                Flow::Throw(e)
            }
        };
    }
    if vm.nested > 0 {
        return vm.fail("a task cannot wait inside a native call");
    }
    if let Err(tasks) = vm.wait_for(Some(Waiting::Task(task.clone()))) {
        let on = Value::Opaque(task.clone().into_opaque());
        let e = vm.deadlock_error(&tasks, &on);
        // a deadlock stops as at a breakpoint, when it may (it throws e when it continues)
        if vm.deadlock_stop(&e) {
            return Flow::Wait;
        }
        return Flow::Throw(e);
    }
    task.inner.borrow_mut().waiters.push((vm.task.clone(), passive));
    Flow::Wait
}

//. Task.value: wait for the task to end and return its result; if it threw an error, that is thrown here
//. An error of a task that nobody can ask for its `value` or `result` any more is printed, and `tl` exits with 1.
//. > t = !(1 + 1); t.value == 2
//. Task.wait: the same as `value`
/// wait (and value): the result of a task, waiting for it to be done; throws what it threw
fn task_wait(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    task_wait_impl(vm, args, false)
}

//. Task.result: wait for the task to end and return its result, or the error it threw, without throwing it
fn task_result(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    task_wait_impl(vm, args, true)
}

//. Task.errorStack: where the task last threw an error, as a `StackTrace`, or null if it never did
fn task_error_stack(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let task = match target_task(vm, args) {
        Ok(t) => t,
        Err(f) => return f,
    };
    task.seen.set(true);
    let stack = if Gc::ptr_eq(&task, &vm.task) { vm.error_stack.clone() } else { task.inner.borrow().error_stack.clone() };
    match stack {
        Some(s) => {
            let o = s.into_opaque();
            Value::Opaque(o).into()
        }
        None => Value::Null.into(),
    }
}

/// _lost_tasks(all): `[error, stack]` for each task that threw, and nobody asked for its result nor
/// can any more; with all also those somebody still could, as the program ends
fn lost_tasks(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let all = args.arg(0).truthy();
    let lost = vm.take_lost(all).into_iter().map(|(error, stack)| Value::list(vec![error, stack]));
    Value::list(lost.collect()).into()
}

//. Task.toString: the task as text, like `<Task@0x.. - ready>`
fn task_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &args.target {
        Some(t @ Value::Opaque(o)) => Value::string(o.to_text(t)).into(),
        _ => vm.fail("expected a Task"),
    }
}

//. Task.background(on): true if the program does not wait for this task to end
//. it ends when only such tasks are left; what one writes is still written, and one your script waits for goes on
//. [on] true or false to change it
/// background(flag?): its timers and reads do not count for the io loop (see Vm::io_block), its writes do
fn task_background(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let task = match target_task(vm, args) {
        Ok(t) => t,
        Err(f) => return f,
    };
    if args.size() == 0 {
        return Value::Bool(task.inner.borrow().background).into();
    }
    if !Gc::ptr_eq(&task, &vm.task) && task.state.get() != TaskState::Init {
        return vm.fail("cannot change a running task from the outside");
    }
    let b = args.arg(0).truthy();
    task.inner.borrow_mut().background = b;
    Value::Bool(b).into()
}

// ---- Queue: add waits for a get to take its values ----

pub struct Queue {
    state: RefCell<RendezvousState>,
}

#[derive(Default)]
struct RendezvousState {
    adders: VecDeque<(Gc<Task>, Value)>, // a task waiting in add, and what it adds
    getters: VecDeque<Gc<Task>>,
}

impl Opaque for Queue {
    fn kind_name(&self) -> &'static str {
        "Queue"
    }
}

/// what a parked task is waiting on: single source of truth for deadlock detection, error/scheduler
/// reporting, and abort cleanup
pub(crate) enum Waiting {
    Lock(Value),
    Task(Gc<Task>),
    Queue(Gc<Queue>),
    MsgQueue(Gc<RefCell<QueueState>>),
    Message(Gc<RefCell<QueueState>>, Gc<Message>),
}

impl Waiting {
    /// the task currently blocking this wait, for deadlock cycle detection
    pub fn owner(&self) -> Option<Gc<Task>> {
        match self {
            Waiting::Lock(v) => crate::task::lock_of(v).and_then(|l| l.owner()),
            Waiting::Task(t) => Some(t.clone()),
            _ => None,
        }
    }
    /// the hotel Value being waited on, for deadlock messages and the controlled scheduler
    pub fn target_value(&self) -> Option<Value> {
        match self {
            Waiting::Lock(v) => Some(v.clone()),
            Waiting::Task(t) => Some(Value::Opaque(t.clone().into_opaque())),
            _ => None,
        }
    }
    pub fn trace(&self, t: &mut crate::heap::Tracer) {
        match self {
            Waiting::Lock(v) => t.value(v),
            Waiting::Task(task) => t.gc(task),
            Waiting::Queue(q) => t.gc(q),
            Waiting::MsgQueue(q) => t.gc(q),
            Waiting::Message(q, m) => {
                t.gc(q);
                t.gc(m);
            }
        }
    }
    /// unlink task from its wait queue; returns true if task should be woken with "Out of quota"
    pub fn cancel(self, task: &Gc<Task>) -> bool {
        match self {
            Waiting::Lock(_) => false,
            Waiting::Task(target) => {
                let mut inner = target.inner.borrow_mut();
                let before = inner.waiters.len();
                inner.waiters.retain(|(w, _)| !Gc::ptr_eq(w, task));
                inner.waiters.len() < before
            }
            Waiting::Queue(q) => {
                let mut s = q.state.borrow_mut();
                let before = s.adders.len() + s.getters.len();
                s.adders.retain(|(a, _)| !Gc::ptr_eq(a, task));
                s.getters.retain(|g| !Gc::ptr_eq(g, task));
                s.adders.len() + s.getters.len() < before
            }
            Waiting::MsgQueue(q) => {
                let mut s = q.borrow_mut();
                let before = s.getters.len();
                s.getters.retain(|g| !Gc::ptr_eq(g, task));
                s.getters.len() < before
            }
            Waiting::Message(q, msg) => {
                q.borrow_mut().messages.retain(|m| !Gc::ptr_eq(m, &msg));
                if !msg.replied.replace(true) {
                    msg.cancelled.set(true);
                    true
                } else {
                    false
                }
            }
        }
    }
}

fn task_is_waiting(task: &Gc<Task>) -> bool {
    task.state.get() == TaskState::Wait && !task.inner.borrow().aborted
}

impl Queue {
    pub fn new() -> Gc<Queue> {
        Gc::new(Queue { state: RefCell::new(RendezvousState::default()) })
    }

    /// the values of an add, as a get gives them
    fn values(args: &Args) -> Value {
        let mut vs = args.positional();
        match vs.len() {
            0 => Value::Null,
            1 => vs.pop().unwrap(),
            _ => Value::Result(crate::heap::gc(vs)),
        }
    }

    /// add: hand the values to a waiting getter, or wait for one
    fn add(q: &Gc<Queue>, vm: &mut Vm, args: &Args) -> Flow {
        let values = Queue::values(args);
        let getter = {
            let mut s = q.state.borrow_mut();
            let mut found = None;
            if s.adders.is_empty() {
                while let Some(g) = s.getters.pop_front() {
                    if task_is_waiting(&g) {
                        found = Some(g);
                        break;
                    }
                }
            }
            found
        };
        if let Some(g) = getter {
            vm.ready(&g, Ok(values));
            return Value::Null.into();
        }
        if vm.nested > 0 {
            return vm.fail("a task cannot wait inside a native call");
        }
        let _ = vm.wait_for(Some(Waiting::Queue(q.clone())));
        q.state.borrow_mut().adders.push_back((vm.task.clone(), values));
        Flow::Wait
    }

    /// get: take the values of a waiting adder, or wait for one
    fn get(q: &Gc<Queue>, vm: &mut Vm) -> Flow {
        let adder = {
            let mut s = q.state.borrow_mut();
            let mut found = None;
            if s.getters.is_empty() {
                while let Some((a, values)) = s.adders.pop_front() {
                    if task_is_waiting(&a) {
                        found = Some((a, values));
                        break;
                    }
                }
            }
            found
        };
        if let Some((a, values)) = adder {
            vm.ready(&a, Ok(Value::Null));
            return values.into();
        }
        if vm.nested > 0 {
            return vm.fail("a task cannot wait inside a native call");
        }
        let _ = vm.wait_for(Some(Waiting::Queue(q.clone())));
        q.state.borrow_mut().getters.push_back(vm.task.clone());
        Flow::Wait
    }

    /// poll: as get, but null when no adder waits
    fn poll(&self, vm: &mut Vm) -> Flow {
        let adder = {
            let mut s = self.state.borrow_mut();
            let mut found = None;
            if s.getters.is_empty() {
                while let Some((a, values)) = s.adders.pop_front() {
                    if task_is_waiting(&a) {
                        found = Some((a, values));
                        break;
                    }
                }
            }
            found
        };
        match adder {
            Some((a, values)) => {
                vm.ready(&a, Ok(Value::Null));
                values.into()
            }
            None => Value::Null.into(),
        }
    }
}

//. object Queue: passes values from one task to another, in order
//. Queue.new: a new queue
fn queue_new(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let q = Queue::new().into_opaque();
    Value::Opaque(q).into()
}

fn queue_target(vm: &Vm, args: &Args) -> Result<Gc<Queue>, Flow> {
    opaque_of::<Queue>(args.target.as_ref()).ok_or_else(|| vm.fail("expected a Queue"))
}

//. Queue.add(*values): send values, and wait until another task takes them with `get`
fn queue_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match queue_target(vm, args) {
        Ok(q) => Queue::add(&q, vm, args),
        Err(f) => f,
    }
}

//. Queue.get: take the next value, waiting until there is one
fn queue_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match queue_target(vm, args) {
        Ok(q) => Queue::get(&q, vm),
        Err(f) => f,
    }
}

//. Queue.poll: take the next value, or null if there is none, without waiting
fn queue_poll(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match queue_target(vm, args) {
        Ok(q) => q.poll(vm),
        Err(f) => f,
    }
}

/// the queue of what a task yields (Task.add), made when first used
fn yields_of(t: &Gc<Task>) -> Gc<Queue> {
    let mut i = t.inner.borrow_mut();
    i.yields.get_or_insert_with(Queue::new).clone()
}

/// the task a method is called on, or a Flow when it is done (undefined) or no task
fn other_task(vm: &mut Vm, args: &Args) -> Result<Gc<Task>, Flow> {
    let Some(t) = opaque_of::<Task>(args.target.as_ref()) else { return Err(vm.fail("expected a Task")) };
    if t.is_done() {
        return Err(Value::undef().into());
    }
    Ok(t)
}

/// task.add(values): post values to the task, waiting until its get takes them
fn task_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match other_task(vm, args) {
        Ok(t) => Queue::add(&yields_of(&t), vm, args),
        Err(f) => f,
    }
}

//. Task.add(*values): send values from this task, waiting until another takes them with `task.get`
fn task_class_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let t = vm.task.clone();
    Queue::add(&yields_of(&t), vm, args)
}

//. Task.get: take the next value the task sends with `Task.add`, waiting until there is one
fn task_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match other_task(vm, args) {
        Ok(t) => Queue::get(&yields_of(&t), vm),
        Err(f) => f,
    }
}

//. Task.poll: take the next value the task sends with `Task.add`, or null if there is none, without waiting
fn task_poll(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match other_task(vm, args) {
        Ok(t) => yields_of(&t).poll(vm),
        Err(f) => f,
    }
}

//. Task.bindToThread: does nothing: all tasks run on one thread
/// Task.bindToThread: would give a task its own thread; with one worker there is nothing to do
fn task_bind_to_thread(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Null.into()
}

//. Task.holdsLock(value): true if the current task is inside a call on this mutable value, so other tasks wait for it
/// Task.holdsLock(value): whether the current task holds the lock of value (_with_lock)
fn task_holds_lock(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.get(0).cloned().unwrap_or(Value::Null);
    Value::Bool(super::core::holds_lock(vm, &v)).into()
}

// ---- MsgQueue ----

/// a queue of messages: what its input receives as method calls, for a task to `get`
pub(crate) struct QueueState {
    messages: VecDeque<Gc<Message>>,
    getters: VecDeque<Gc<Task>>,
}

pub struct MsgQueue {
    state: Gc<RefCell<QueueState>>,
    input: Value,
}

/// the input of a MsgQueue: any method called on it is a message (the caller waits for its reply)
pub struct MsgQueueInput {
    state: Gc<RefCell<QueueState>>,
    send: Value,
}

pub struct Message {
    sender: Gc<Task>,
    args: Gc<Args>,
    replied: std::cell::Cell<bool>,
    cancelled: std::cell::Cell<bool>,
}

impl Opaque for MsgQueue {
    fn kind_name(&self) -> &'static str {
        "MsgQueue"
    }
}
impl Opaque for MsgQueueInput {
    fn kind_name(&self) -> &'static str {
        "MsgQueueInput"
    }
}
impl Opaque for Message {
    fn kind_name(&self) -> &'static str {
        "Message"
    }
}

fn opaque_of<T: crate::vm::Opaque>(v: Option<&Value>) -> Option<Gc<T>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<T>(o),
        _ => None,
    }
}

fn msg_queue_new(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let state = Gc::new(RefCell::new(QueueState { messages: VecDeque::new(), getters: VecDeque::new() }));
    let send = Value::Native(Vm::native_fn("send", msg_queue_send));
    let input = crate::heap::gc_opaque(MsgQueueInput { state: state.clone(), send });
    let queue = crate::heap::gc_opaque(MsgQueue { state, input: Value::Opaque(input) });
    Value::Opaque(queue).into()
}

fn msg_queue_input(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match opaque_of::<MsgQueue>(args.target.as_ref()) {
        Some(q) => q.input.clone().into(),
        None => vm.fail("expected a MsgQueue"),
    }
}

fn message_value(m: Gc<Message>) -> Value {
    let o = m.into_opaque();
    Value::Opaque(o)
}

fn pop_live_message(q: &Gc<RefCell<QueueState>>) -> Option<Gc<Message>> {
    let mut s = q.borrow_mut();
    while let Some(m) = s.messages.pop_front() {
        if !m.cancelled.get() {
            return Some(m);
        }
    }
    None
}

/// get: the next message, waiting for one
fn msg_queue_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(q) = opaque_of::<MsgQueue>(args.target.as_ref()) else { return vm.fail("expected a MsgQueue") };
    if let Some(m) = pop_live_message(&q.state) {
        return message_value(m).into();
    }
    if vm.nested > 0 {
        return vm.fail("a task cannot wait inside a native call");
    }
    let _ = vm.wait_for(Some(Waiting::MsgQueue(q.state.clone())));
    q.state.borrow_mut().getters.push_back(vm.task.clone());
    Flow::Wait
}

/// poll: the next message, or null when there is none
fn msg_queue_poll(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(q) = opaque_of::<MsgQueue>(args.target.as_ref()) else { return vm.fail("expected a MsgQueue") };
    pop_live_message(&q.state).map_or(Value::Null, message_value).into()
}

/// a method called on a queue's input: a message, the caller waits until it is replied to
fn msg_queue_send(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(input) = opaque_of::<MsgQueueInput>(args.target.as_ref()) else { return vm.fail("expected a MsgQueueInput") };
    if vm.nested > 0 {
        return vm.fail("a task cannot wait inside a native call");
    }
    let msg = Gc::new(Message {
        sender: vm.task.clone(),
        args: args.clone(),
        replied: Default::default(),
        cancelled: Default::default(),
    });
    let _ = vm.wait_for(Some(Waiting::Message(input.state.clone(), msg.clone())));
    let getter = {
        let mut s = input.state.borrow_mut();
        let mut found = None;
        while let Some(g) = s.getters.pop_front() {
            if task_is_waiting(&g) {
                found = Some(g);
                break;
            }
        }
        found
    };
    match getter {
        Some(g) => vm.ready(&g, Ok(message_value(msg))),
        None => input.state.borrow_mut().messages.push_back(msg),
    }
    Flow::Wait
}

/// every method of a queue's input sends a message
pub fn msg_queue_input_resolve(o: &AnyOpaque) -> Option<Value> {
    o.downcast_ref::<MsgQueueInput>().map(|i| i.send.clone())
}

fn target_message(vm: &Vm, args: &Args) -> Result<Gc<Message>, Flow> {
    opaque_of::<Message>(args.target.as_ref()).ok_or_else(|| vm.fail("expected a Message"))
}

fn deliver(vm: &mut Vm, m: &Message, d: crate::vm::Delivery) -> Result<(), Flow> {
    if m.cancelled.get() {
        return Ok(());
    }
    if m.replied.replace(true) {
        return Err(vm.fail("message already replied to"));
    }
    vm.ready(&m.sender, d);
    Ok(())
}

/// reply(value): the result of the method call that sent the message
fn message_reply(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = match target_message(vm, args) {
        Ok(m) => m,
        Err(f) => return f,
    };
    let v = match args.get(0) {
        None | Some(Value::Undef(_)) => Value::Null,
        Some(v) => v.clone(),
    };
    match deliver(vm, &m, Ok(v.clone())) {
        Ok(()) => v.into(),
        Err(f) => f,
    }
}

/// throw(value): the method call that sent the message throws value
fn message_throw(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = match target_message(vm, args) {
        Ok(m) => m,
        Err(f) => return f,
    };
    let v = match args.get(0) {
        None | Some(Value::Undef(_)) => Value::Null,
        Some(v) => v.clone(),
    };
    match deliver(vm, &m, Err(v.clone())) {
        Ok(()) => v.into(),
        Err(f) => f,
    }
}

/// name: the name of the method called
fn message_name(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match target_message(vm, args) {
        Ok(m) => m.args.method.clone().map_or(Value::Null, Value::Str).into(),
        Err(f) => f,
    }
}

/// get(n) or get(name): an argument of the method call, by position (from 1) or name
fn message_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = match target_message(vm, args) {
        Ok(m) => m,
        Err(f) => return f,
    };
    let key = args.get(0);
    if let Some(Value::Int(_)) = key {
        return match super::kinds::at_offset(key, m.args.size()) {
            Some(i) => m.args.get(i).cloned().unwrap_or_else(Value::undef).into(),
            None => Value::undef().into(),
        };
    }
    match key.and_then(|k| k.as_sym()) {
        Some(name) => m.args.get_named(&name).cloned().unwrap_or_else(Value::undef).into(),
        None => Value::undef().into(),
    }
}

//. Task.locals: an object with values that belong to the current task, like `cwd`; tasks it starts get them too
fn task_locals(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Object(vm.task_locals()).into()
}

//. Task.setLocals(object): replace `Task.locals`; use `Object.set(Task.locals, {name=value})` to keep the others
fn task_set_locals(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Task.setLocals requires an object") };
    vm.locals = Some(o.clone());
    Value::Object(o.clone()).into()
}

// ---- Scheduler (controlled tasks) ----

fn scheduler_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let locks = match args.named("locks") {
        None | Some(Value::Undef(_)) => true,
        Some(v) => v.truthy(),
    };
    let random = match args.named("random") {
        None | Some(Value::Undef(_)) => true,
        Some(v) => v.truthy(),
    };
    let s = crate::heap::gc_opaque(Scheduler::new(locks, random));
    Value::Opaque(s).into()
}

fn target_scheduler(vm: &Vm, args: &Args) -> Result<Gc<Scheduler>, Flow> {
    opaque_of::<Scheduler>(args.target.as_ref()).ok_or_else(|| vm.fail("expected a Scheduler"))
}

fn scheduler_ready(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    let items: Vec<Value> = sched.ready.borrow().iter().map(task_value).collect();
    Value::list(items).into()
}

fn scheduler_pending(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    let Some(other) = as_task(args.get(0)) else { return vm.fail("expected a Task") };
    let same = vm.task_scheduler(&other).is_some_and(|s| Gc::ptr_eq(&s, &sched));
    if !same {
        return Value::Null.into();
    }
    let inner = other.inner.borrow();
    let Some(kind) = inner.pending_kind else { return Value::Null.into() };
    let mut obj = crate::collections::Object::empty();
    obj = obj.set(&crate::value::sym("kind"), Value::str(kind));
    obj = obj.set(&crate::value::sym("target"), inner.pending_target.clone().unwrap_or(Value::Null));
    obj = obj.set(&crate::value::sym("immutable"), Value::Bool(inner.pending_immutable));
    Value::Object(obj).into()
}

fn scheduler_owner(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let _sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    let Some(v) = args.get(0) else { return Value::Null.into() };
    match crate::task::lock_of(v).and_then(|l| l.owner()) {
        Some(t) => task_value(&t).into(),
        None => Value::Null.into(),
    }
}

fn scheduler_joins(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    let items: Vec<Value> = sched
        .joins
        .borrow()
        .iter()
        .map(|(a, b)| Value::list(vec![task_value(a), task_value(b)]))
        .collect();
    Value::list(items).into()
}

fn scheduler_pause_locks(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    let was = sched.pause_on_lock.get();
    if let Some(v) = args.get(0) {
        if !v.is_undef() {
            sched.pause_on_lock.set(v.truthy());
        }
    }
    Value::Bool(was).into()
}

fn scheduler_pause_random(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    let was = sched.pause_on_random.get();
    if let Some(v) = args.get(0) {
        if !v.is_undef() {
            sched.pause_on_random.set(v.truthy());
        }
    }
    Value::Bool(was).into()
}

struct SchedulerWaitFrame {
    sched: Gc<Scheduler>,
}

impl NativeFrame for SchedulerWaitFrame {
    fn name(&self) -> &str {
        "scheduler.wait"
    }
    fn resume(&mut self, vm: &mut Vm, _value: Value) -> Step {
        if !self.sched.ready.borrow().is_empty() {
            return Step::Done(Value::Bool(true));
        }
        let others = vm
            .run_q
            .iter()
            .filter(|t| !vm.io_loop_task.as_ref().is_some_and(|io| Gc::ptr_eq(io, t)))
            .count();
        let pending_io = vm.has_pending_io();
        if others == 0 && !pending_io {
            return Step::Done(Value::Bool(false));
        }
        if others == 0 && pending_io {
            *self.sched.controller.borrow_mut() = Some(vm.task.clone());
            self.sched.wait_mode.set(true);
            vm.waiting_schedulers.retain(|s| s.waits() && !Gc::ptr_eq(s, &self.sched));
            vm.waiting_schedulers.push(self.sched.clone());
            let _ = vm.wait_for(None);
            return Step::Wait;
        }
        let me = vm.task.clone();
        let _ = vm.wait_for(None);
        vm.ready(&me, Ok(Value::Null));
        Step::Wait
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.sched);
    }
}

//. Scheduler.wait: wait until a task has ended; returns its result, or throws its error
fn scheduler_wait(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    if sched.active.borrow().is_some() {
        return vm.fail("scheduler already running a task");
    }
    if !sched.ready.borrow().is_empty() {
        return Value::Bool(true).into();
    }
    Flow::Push(Box::new(SchedulerWaitFrame { sched }))
}

fn scheduler_step(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let sched = match target_scheduler(vm, args) { Ok(s) => s, Err(f) => return f };
    if sched.active.borrow().is_some() {
        return vm.fail("scheduler already running a task");
    }
    let idx = {
        let ready = sched.ready.borrow();
        if ready.is_empty() {
            return vm.fail("no ready tasks to step");
        }
        match args.get(0) {
            None | Some(Value::Null) | Some(Value::Undef(_)) => 0,
            Some(v) => match as_task(Some(v)) {
                Some(want) => match ready.iter().position(|t| Gc::ptr_eq(t, &want)) {
                    Some(i) => i,
                    None => return vm.fail("task is not ready in this scheduler"),
                },
                None => return vm.fail("expected a Task or null"),
            },
        }
    };
    let other = sched.ready.borrow()[idx].clone();
    let (is_random, upto, rand_offset) = {
        let inner = other.inner.borrow();
        let is_r = inner.pending_kind == Some("random");
        let u = match &inner.pending_target {
            Some(Value::Int(n)) => *n,
            _ => 0,
        };
        (is_r, u, inner.pending_random_offset.clone())
    };
    let random_val = if is_random {
        match args.get(1) {
            None | Some(Value::Null) | Some(Value::Undef(_)) => Some(super::math::rng_range(vm, upto)),
            Some(Value::Int(c)) => {
                if *c < 0 || *c >= upto {
                    return vm.fail("random choice out of range");
                }
                Some(*c)
            }
            Some(_) => return vm.fail("random choice must be an integer"),
        }
    } else {
        None
    };

    sched.ready.borrow_mut().remove(idx);
    {
        let mut inner = other.inner.borrow_mut();
        inner.pending_kind = None;
        inner.pending_target = None;
        inner.pending_immutable = false;
        inner.pending_random_offset = None;
        inner.step_granted = true;
    }
    *sched.active.borrow_mut() = Some(other.clone());
    *sched.controller.borrow_mut() = Some(vm.task.clone());
    sched.wait_mode.set(false);
    *sched.event.borrow_mut() = None;
    *sched.target.borrow_mut() = None;

    let _ = vm.wait_for(None);
    if let Some(c) = random_val {
        let res = match rand_offset {
            Some(Value::Int(off)) => match off.checked_add(c) {
                Some(sum) => Value::Int(sum),
                None => crate::number::int_from_big(num_bigint::BigInt::from(off) + num_bigint::BigInt::from(c)),
            },
            Some(Value::Big(off)) => crate::number::int_from_big(&*off + num_bigint::BigInt::from(c)),
            _ => Value::Int(c),
        };
        vm.ready(&other, Ok(res));
    } else {
        vm.requeue(&other);
    }
    Flow::Wait
}

//. object Task: runs code at the same time as other tasks; `!f()` starts one, and `Task.waitAll` waits for several
pub fn install(vm: &mut Vm) {
    vm.natives(&[("_Task_new", task_new_bang), ("_scheduler_new", scheduler_new), ("_lost_tasks", lost_tasks)]);
    let sched_klass = Vm::methods(&[
        ("ready", Some(scheduler_ready)),
        ("step", Some(scheduler_step)),
        ("pending", Some(scheduler_pending)),
        ("owner", Some(scheduler_owner)),
        ("joins", Some(scheduler_joins)),
        ("wait", Some(scheduler_wait)),
        ("pauseLocks", Some(scheduler_pause_locks)),
        ("pauseRandom", Some(scheduler_pause_random)),
    ]);
    *vm.kind("Scheduler").klass.borrow_mut() = Some(sched_klass);
    let class = Vm::methods(&[
        ("new", Some(task_class_new)),
        ("id", Some(task_class_id)),
        ("current", Some(task_current)),
        ("yield", Some(task_yield)),
        ("stacktrace", Some(task_stacktrace)),
        ("locals", Some(task_locals)),
        ("setLocals", Some(task_set_locals)),
        ("add", Some(task_class_add)),
        ("bindToThread", Some(task_bind_to_thread)),
        ("holdsLock", Some(task_holds_lock)),
        ("waitAll", None),
        ("sleep", None),
    ]);
    vm.global("Task", Value::Object(class));
    let klass = Vm::methods(&[
        ("id", Some(task_id)),
        ("run", Some(task_run)),
        ("isDone", Some(task_is_done)),
        ("abort", Some(task_abort)),
        ("wait", Some(task_wait)),
        ("value", Some(task_wait)),
        ("result", Some(task_result)),
        ("errorStack", Some(task_error_stack)),
        ("toString", Some(task_to_string)),
        ("add", Some(task_add)),
        ("get", Some(task_get)),
        ("poll", Some(task_poll)),
        ("background", Some(task_background)),
    ]);
    *vm.kind("Task").klass.borrow_mut() = Some(klass);

    let class = Vm::methods(&[("new", Some(queue_new))]);
    vm.global("Queue", Value::Object(class));
    let klass = Vm::methods(&[("add", Some(queue_add)), ("get", Some(queue_get)), ("poll", Some(queue_poll))]);
    *vm.kind("Queue").klass.borrow_mut() = Some(klass);

    let class = Vm::methods(&[("new", Some(msg_queue_new))]);
    vm.global("MsgQueue", Value::Object(class));
    let klass = Vm::methods(&[("input", Some(msg_queue_input)), ("get", Some(msg_queue_get)), ("poll", Some(msg_queue_poll))]);
    *vm.kind("MsgQueue").klass.borrow_mut() = Some(klass);
    let klass = Vm::methods(&[
        ("reply", Some(message_reply)),
        ("throw", Some(message_throw)),
        ("name", Some(message_name)),
        ("get", Some(message_get)),
    ]);
    *vm.kind("Message").klass.borrow_mut() = Some(klass);
}

// ---- for the host (host.rs) and io natives ----

/// reply to a message (a Value holding one); nothing when it is no message or was replied to
pub fn reply_message(vm: &mut Vm, m: &Value, d: crate::vm::Delivery) {
    if let Some(m) = opaque_of::<Message>(Some(m)) {
        let _ = deliver(vm, &m, d);
    }
}

/// the task that sent a message
pub fn message_sender(m: &Value) -> Option<Gc<Task>> {
    opaque_of::<Message>(Some(m)).map(|m| m.sender.clone())
}

/// whether a MsgQueue has no messages; None when it is no queue
pub fn queue_is_empty(q: &Value) -> Option<bool> {
    opaque_of::<MsgQueue>(Some(q)).map(|q| q.state.borrow().messages.is_empty())
}

/// a new MsgQueue (_io_init)
pub fn new_queue(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    msg_queue_new(vm, args)
}

//. Task.stacktrace(skip=0): the function calls the current task is in now, as a `StackTrace`
//. [skip] how many of the innermost calls to leave out
fn task_stacktrace(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let skip = match args.get(0) {
        Some(Value::Int(i)) if *i > 0 => *i as usize,
        _ => 0,
    };
    let t = vm.stack_trace(skip).into_opaque();
    Value::Opaque(t).into()
}

/// the pairs of Task.new(swap=[[code or fn, to], ...]): to is code (or a function), undefined, or
/// a String to throw
fn swap_list(v: &Value) -> Result<crate::vm::Swaps, String> {
    let Value::List(list) = v else { return Err("swap must be a list of pairs [code, to] or null".into()) };
    let mut res = vec![];
    for pair in list.items.iter() {
        let Value::List(pair) = pair else { return Err("swap must be a list of pairs [code, to]".into()) };
        if pair.items.len() != 2 {
            return Err("swap must be a list of pairs [code, to]".into());
        }
        let from = match &pair.items[0] {
            Value::Closure(c) => c.code.clone(),
            Value::Code(c) => c.clone(),
            v => return Err(format!("swap: expect code or a function, not {}", crate::print::tl_str(v))),
        };
        let to = match &pair.items[1] {
            Value::Closure(c) => Value::Code(c.code.clone()),
            v @ (Value::Code(_) | Value::Undef(_) | Value::Str(_)) => v.clone(),
            v => return Err(format!("swap: expect code, undefined or a String to run instead, not {}", crate::print::tl_str(v))),
        };
        res.push((from, to));
    }
    Ok(res)
}

// ---- what the collector sees (heap.rs) ----

impl crate::heap::Trace for Queue {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(s) = self.state.try_borrow() {
            s.adders.iter().for_each(|(a, v)| {
                t.gc(a);
                t.value(v);
            });
            s.getters.iter().for_each(|g| t.gc(g));
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut s) = self.state.try_borrow_mut() {
            *s = RendezvousState::default();
        }
    }
}

impl crate::heap::Trace for RefCell<QueueState> {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(q) = self.try_borrow() {
            q.messages.iter().for_each(|m| t.gc(m));
            q.getters.iter().for_each(|g| t.gc(g));
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut q) = self.try_borrow_mut() {
            q.messages.clear();
            q.getters.clear();
        }
    }
}
impl crate::heap::Trace for MsgQueue {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.state);
        t.value(&self.input);
    }
}
impl crate::heap::Trace for MsgQueueInput {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.state);
        t.value(&self.send);
    }
}
impl crate::heap::Trace for Message {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.sender);
        t.gc(&self.args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::gc;

    #[test]
    fn nested_wait_does_not_leave_dangling_queue_waiter() {
        let mut vm = Vm::new();
        super::super::install(&mut vm);
        let q = Queue::new();
        let q_val = Value::Opaque(q.clone().into_opaque());
        let get_fn = Value::Native(Vm::native_fn("get", queue_get));
        let call = gc(Args::method_call(q_val.clone(), crate::value::sym("get"), get_fn, vec![]));
        let res = vm.call(call);
        assert!(res.is_err(), "waiting inside vm.call() must fail");
        assert!(q.state.borrow().getters.is_empty(), "failed nested wait left a dangling task in Queue.getters");
    }
}
