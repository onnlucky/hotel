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
    Value(Value),
}

pub struct Task {
    pub id: u64,
    pub state: Cell<TaskState>,
    pub inner: RefCell<TaskInner>,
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
    pub error_stack: Option<Gc<StackTrace>>,
    /// its result, once done (an Err: it threw)
    pub result: Option<Delivery>,
    /// the tasks waiting for it to be done
    pub waiters: Vec<Gc<Task>>,
    /// the task it waits for (to find a deadlock)
    pub wait_for: Option<Gc<Task>>,
    pub background: bool,
}

impl Task {
    pub fn new(id: u64, max_depth: usize, num: NumCtx) -> Task {
        Task {
            id,
            state: Cell::new(TaskState::Init),
            inner: RefCell::new(TaskInner {
                start: None,
                resume: None,
                stack: vec![],
                max_depth,
                num,
                error_value: None,
                error_stack: None,
                result: None,
                waiters: vec![],
                wait_for: None,
                background: false,
            }),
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
        Gc::new(Task::new(self.next_task_id, self.max_depth, self.num))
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
        me.inner.borrow_mut().wait_for = other.cloned();
        me.state.set(TaskState::Wait);
        Ok(())
    }

    /// run tasks until main is done; its result
    pub fn run_tasks(&mut self, main: &Gc<Task>) -> Delivery {
        while !main.is_done() {
            let Some(task) = self.run_q.pop_front() else {
                return Err(self.error("deadlock: all tasks wait, and nothing can wake them"));
            };
            if task.state.get() != TaskState::Ready {
                continue; // aborted, or queued twice
            }
            self.run_task(task);
        }
        main.inner.borrow().result.clone().unwrap_or(Ok(Value::Null))
    }

    /// run a task until it waits or is done
    fn run_task(&mut self, task: Gc<Task>) {
        let outer = std::mem::replace(&mut self.task, task.clone());
        self.switch(&task);
        task.state.set(TaskState::Run);
        let (start, resume) = {
            let mut t = task.inner.borrow_mut();
            (t.start.take(), t.resume.take())
        };
        let d = match start {
            Some(Start::Call(call)) => self.invoke(call),
            Some(Start::Value(v)) => Ok(v),
            None => resume.unwrap_or(Ok(Value::Null)),
        };
        let d = if self.suspend { d } else { self.run_until(0, d) };
        let waits = std::mem::replace(&mut self.suspend, false);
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
    }

    fn task_done(&mut self, task: &Gc<Task>, d: Delivery) {
        let d = d.map(Value::first);
        task.state.set(if d.is_err() { TaskState::Error } else { TaskState::Done });
        let waiters = {
            let mut t = task.inner.borrow_mut();
            t.result = Some(d.clone());
            std::mem::take(&mut t.waiters)
        };
        for w in waiters {
            self.ready(&w, d.clone());
        }
    }
}
