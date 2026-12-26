// Tracing for the live editor: what the functions and blocks of a script did.
//
// The compiler puts an OP_STMT before every statement that came from the source. The live editor
// registers the bodies it wants traced on their code (_code_trace): an id for the body, and per
// statement the point its value shows at. A task with a trace (Task.new(trace=t), tasks it starts
// get the same) then records every call of such a body as a run, when its first statement starts:
// the value of each statement as the next one starts (or the body ends), the errors that unwind it,
// and the runs of the bodies inside it.
//
// A run is a MutableList [values, children, n, parent, body, runs, seq, versions, errors, stmt]:
// values a MutableMap point -> value (see record), children a MutableMap body -> runs of the bodies
// that ran inside it (or null), n its number in runs, parent the run it is in (null at the top),
// body its id, runs where it is counted, seq its number among all runs in the order they started,
// versions null or a MutableMap point -> _mutable_version of a mutable value recorded, errors null or
// a MutableMap point -> [error, origin] of the errors that unwound it, stmt the statement it is at.
// runs is a MutableList [count, first, second, third, third last, second last, last, kept], kept null
// or a MutableMap n -> run of other runs the live editor keeps (those that printed, threw, or that a
// body inside them ran in), and the runs of an outermost body can have a 9th element (ran_in).
//
// The run a call is in hangs off its env (env.run), so the lazy arguments it evaluates (a lazy frame
// shares the env) and the blocks it makes (their scope is this env) find it.
//
// Breakpoints: the live editor stops a traced task in front of a statement, and steps. A statement
// of a registered body has a breakpoint when _code_break says so. When armed (_break_set), a task
// with a trace checks at each statement whether it stops there: at a breakpoint, or stepping: in
// (at the next statement anywhere), over (the next one in a frame no deeper than depth), out (one
// less deep). Depth counts the frames running registered code. Only tasks of a trace made to break
// stop. Stopping parks the task (only _break_resume makes it ready) and wakes the task waiting in
// _break_wait.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::args::Args;
use crate::code::Code;
use crate::collections::{List, MList, MMap};
use crate::env::Env;
use crate::heap::{gc, Gc};
use crate::task::Task;
use crate::value::{Sym, Value};
use crate::vm::{downcast_opaque, CodeFrame, Flow, Frame, NativeFrame, Opaque, Step, Vm};

pub struct Trace {
    /// body -> runs of the bodies that are not inside another traced run
    pub top: Gc<MMap>,
    /// false after _trace_stop: the tasks that have it record no more
    pub active: Cell<bool>,
    /// a `return` returned from the code of a module
    pub returned: Cell<bool>,
    /// its tasks stop at breakpoints and step
    pub breaks: bool,
}

impl Opaque for Trace {
    fn kind_name(&self) -> &'static str {
        "Trace"
    }
    fn to_text(&self, v: &Value) -> String {
        format!("<Trace@{}>", crate::print::addr_text(v))
    }
}

/// what to record of the value of a statement
const TRACE_FIRST: u8 = 1;
const TRACE_ALL: u8 = 2;
const TRACE_RETURN: u8 = 3;

pub struct Param {
    point: i64,
    local: Option<usize>,
    arg: Option<usize>,
}

/// what the live editor registered for a body (see _code_trace)
pub struct TraceInfo {
    /// the id of the body, or None: no runs (a module's main code), only print sites
    pub body: Option<Value>,
    pub size: usize,
    values: Vec<i64>,
    modes: Vec<u8>,
    errors: Vec<i64>,
    sites: Vec<i64>,
    params: Vec<Param>,
    /// per statement (and one more: the end) whether a task stops in front of it
    breaks: RefCell<Option<Vec<bool>>>,
    /// per statement whether stepping never stops in front of it (not in the source)
    quiet: Option<Vec<bool>>,
    /// stepping stops at the end of a run of it (a function)
    ends: bool,
}

// the slots of a run
const RUN_VALUES: usize = 0;
const RUN_CHILDREN: usize = 1;
const RUN_N: usize = 2;
const RUN_PARENT: usize = 3;
const RUN_BODY: usize = 4;
const RUN_RUNS: usize = 5;
const RUN_VERSIONS: usize = 7;
const RUN_ERRORS: usize = 8;
const RUN_STMT: usize = 9;
const RUN_SIZE: usize = 10;

/// how many runs of the body a body is in are kept because the body ran in them
const RAN_IN_RUNS: i64 = 3;
/// how many runs are kept besides the first three and the last three
const KEEP_RUNS: usize = 200;

const STEP_NONE: i64 = 0;
const STEP_OVER: i64 = 2;
const STEP_OUT: i64 = 3;

/// the state of tracing shared by all tasks
pub struct TraceGlobals {
    pub seq: i64,
    /// the path of the trap of _trace_trap, and the run it caught
    trap: Option<Gc<List>>,
    trapped: Option<Value>,
    /// what a task caught by the trap throws, past all its catch handlers
    pub trapped_error: Value,
    pub trapped_task: Option<Gc<Task>>,
    pub armed: bool,
    step: i64,
    depth: i64,
    pub stopped: Option<Gc<Task>>,
    at: Option<Value>,
    /// what the stopped task continues with
    value: Value,
    /// what the stopped task throws when it continues (it stopped at a deadlock)
    throw: Option<Value>,
    waiter: Option<Gc<Task>>,
    signaled: bool,
    /// the frame that stopped at its end: when it continues it ends again, and goes on
    ended: Option<u64>,
    /// a return that stopped is done again when the task continues: that one goes on
    pub return_resumed: bool,
}

impl Default for TraceGlobals {
    fn default() -> TraceGlobals {
        TraceGlobals::new()
    }
}

impl TraceGlobals {
    pub fn new() -> TraceGlobals {
        TraceGlobals {
            seq: 0,
            trap: None,
            trapped: None,
            trapped_error: Value::sym("trapped at a run (see _trace_trap)"),
            trapped_task: None,
            armed: false,
            step: STEP_NONE,
            depth: 0,
            stopped: None,
            at: None,
            value: Value::Null,
            throw: None,
            waiter: None,
            signaled: false,
            ended: None,
            return_resumed: false,
        }
    }
}

/// where a task stops: at statement `at` of info's code (one more than it has: its end), depth traced
/// calls deep; kind null, "end", "return" or "deadlock", with the values that go with it
struct Stop<'a> {
    info: &'a TraceInfo,
    at: i64,
    depth: i64,
    kind: Option<&'a str>,
    values: Value,
}

// ---- runs ----

fn slot(run: &Gc<MList>, at: usize) -> Value {
    run.items.borrow().get(at).cloned().unwrap_or(Value::Null)
}
fn set_slot(run: &Gc<MList>, at: usize, v: Value) {
    let mut items = run.items.borrow_mut();
    if items.len() <= at {
        items.resize(at + 1, Value::Null);
    }
    items[at] = v;
}
fn as_run(v: &Value) -> Option<Gc<MList>> {
    match v {
        Value::MList(l) if l.items.borrow().len() >= RUN_SIZE => Some(l.clone()),
        _ => None,
    }
}
fn as_mlist(v: &Value) -> Option<Gc<MList>> {
    match v {
        Value::MList(l) => Some(l.clone()),
        _ => None,
    }
}
fn mmap_slot(run: &Gc<MList>, at: usize) -> Gc<MMap> {
    if let Value::MMap(m) = slot(run, at) {
        return m;
    }
    let m = gc(MMap::new());
    set_slot(run, at, Value::MMap(m.clone()));
    m
}
fn int(v: &Value) -> i64 {
    v.as_int().unwrap_or(0)
}
fn mmap_set(m: &Gc<MMap>, k: Value, v: Value) {
    m.table.borrow_mut().set(k, v);
}
fn mmap_get(m: &Gc<MMap>, k: &Value) -> Option<Value> {
    m.table.borrow().get(k).cloned()
}

/// the version of a mutable value, None for others
fn mutable_version(v: &Value) -> Option<i64> {
    match v {
        Value::MList(l) => Some(l.version.get()),
        Value::MMap(m) => Some(m.version.get()),
        Value::MSet(s) => Some(s.version.get()),
        Value::Opaque(o) => downcast_opaque::<crate::natives::buffers::MutableBytes>(o)
            .map(|b| b.version.get())
            .or_else(|| crate::natives::weakmap::weakmap_of(Some(v)).map(|m| m.version())),
        _ => None,
    }
}

fn record_version(run: &Gc<MList>, point: Value, version: Value) {
    let versions = mmap_slot(run, RUN_VERSIONS);
    mmap_set(&versions, point, version);
}

/// record value v for point in run: an undefined value as -point -> [undefined]
/// (in a list, a map holds none; it knows its cause); several values (a Result)
/// as a List of them, with -point -> how many; the version of a mutable value in the versions of run
fn record(run: &Gc<MList>, point: i64, v: &Value) {
    let Value::MMap(values) = slot(run, RUN_VALUES) else { return };
    if let Value::Result(r) = v {
        if r.len() != 1 {
            let list: Vec<Value> = r.iter().cloned().collect();
            let mut versions: Option<Vec<Value>> = None;
            for (i, e) in list.iter().enumerate() {
                if let Some(ver) = mutable_version(e) {
                    let vs = versions.get_or_insert_with(|| vec![Value::Null; list.len()]);
                    vs[i] = Value::Int(ver);
                }
            }
            mmap_set(&values, Value::Int(point), Value::list(list.clone()));
            mmap_set(&values, Value::Int(-point), Value::Int(list.len() as i64));
            if let Some(vs) = versions {
                record_version(run, Value::Int(point), Value::list(vs));
            }
            return;
        }
    }
    let v = v.clone().first();
    if v.is_undef() {
        mmap_set(&values, Value::Int(-point), Value::list(vec![v]));
    } else {
        if let Some(ver) = mutable_version(&v) {
            record_version(run, Value::Int(point), Value::Int(ver));
        }
        mmap_set(&values, Value::Int(point), v);
    }
}

/// keep run, and the runs it is in, in the kept runs of their bodies
fn keep(run: &Gc<MList>) {
    let mut run = Some(run.clone());
    while let Some(r) = run {
        let Some(runs) = as_mlist(&slot(&r, RUN_RUNS)) else { return };
        if runs.items.borrow().len() < 8 {
            return;
        }
        let kept = mmap_slot(&runs, 7);
        let n = slot(&r, RUN_N);
        if mmap_get(&kept, &n).is_none() {
            if kept.table.borrow().len() >= KEEP_RUNS {
                return;
            }
            mmap_set(&kept, n, Value::MList(r.clone()));
        }
        run = as_run(&slot(&r, RUN_PARENT));
    }
}

/// body starts its first run in run parent: keep parent when it is one of the first RAN_IN_RUNS
/// runs body ran in, counted in the runs of the outermost run parent is in (slot 8)
fn ran_in(parent: &Gc<MList>, body: &Value) {
    let mut top = parent.clone();
    while let Some(up) = as_run(&slot(&top, RUN_PARENT)) {
        top = up;
    }
    let Some(runs) = as_mlist(&slot(&top, RUN_RUNS)) else { return };
    if runs.items.borrow().len() < 8 {
        return;
    }
    let ran = mmap_slot(&runs, 8);
    let n = mmap_get(&ran, body).map_or(0, |v| int(&v));
    if n >= RAN_IN_RUNS {
        return;
    }
    mmap_set(&ran, body.clone(), Value::Int(n + 1));
    keep(parent);
}

/// whether run is the one at the path of the trap
fn trap_matches(path: &Gc<List>, run: &Gc<MList>) -> bool {
    let mut run = Some(run.clone());
    for step in path.items.iter().rev() {
        let Value::List(step) = step else { return false };
        let Some(r) = run else { return false };
        if step.items.len() < 2 {
            return false;
        }
        if !crate::ops::value_eq(&slot(&r, RUN_BODY), &step.items[0]) || !crate::ops::value_eq(&slot(&r, RUN_N), &step.items[1]) {
            return false;
        }
        run = as_run(&slot(&r, RUN_PARENT));
    }
    run.is_none()
}

impl Vm {
    /// a run of body starts, in env: a new run, in the children of the run it is in (the closest
    /// env up that has one), else in the top of trace; None when the trap caught it
    fn trace_enter(&mut self, trace: &Gc<Trace>, env: &Gc<Env>, body: &Value) -> Option<Gc<MList>> {
        let mut parent = None;
        let mut up = env.parent.clone();
        while let Some(e) = up {
            if let Some(r) = e.run.borrow().as_ref().and_then(as_run) {
                parent = Some(r);
                break;
            }
            up = e.parent.clone();
        }
        let children = match &parent {
            Some(p) => mmap_slot(p, RUN_CHILDREN),
            None => trace.top.clone(),
        };
        let runs = match mmap_get(&children, body).as_ref().and_then(as_mlist) {
            Some(r) => r,
            None => {
                let mut items = vec![Value::Int(0)];
                items.extend(std::iter::repeat_n(Value::Null, 7));
                let r = gc(MList::new(items));
                mmap_set(&children, body.clone(), Value::MList(r.clone()));
                r
            }
        };
        let count = int(&slot(&runs, 0)) + 1;
        set_slot(&runs, 0, Value::Int(count));
        if count == 1 {
            if let Some(p) = &parent {
                ran_in(p, body);
            }
        }
        self.tr.seq += 1;
        let run = gc(MList::new(vec![
            Value::MMap(gc(MMap::new())),
            Value::Null,
            Value::Int(count),
            parent.map(Value::MList).unwrap_or(Value::Null),
            body.clone(),
            Value::MList(runs.clone()),
            Value::Int(self.tr.seq),
            Value::Null,
            Value::Null,
            Value::Int(0),
        ]));
        if count <= 3 {
            set_slot(&runs, count as usize, Value::MList(run.clone()));
        }
        let (r5, r6) = (slot(&runs, 5), slot(&runs, 6));
        set_slot(&runs, 4, r5);
        set_slot(&runs, 5, r6);
        set_slot(&runs, 6, Value::MList(run.clone()));
        if let Some(path) = self.tr.trap.clone() {
            if trap_matches(&path, &run) {
                self.tr.trap = None;
                self.tr.trapped = Some(Value::MList(run));
                self.tr.trapped_task = Some(self.task.clone());
                return None;
            }
        }
        Some(run)
    }

    /// start the run of a call of code, recording its parameters; false when the trap caught it
    fn trace_start(&mut self, trace: &Gc<Trace>, env: &Gc<Env>, args: &Args, code: &Code, info: &TraceInfo) -> bool {
        let Some(body) = &info.body else { return true };
        let Some(run) = self.trace_enter(trace, env, body) else { return false };
        *env.run.borrow_mut() = Some(Value::MList(run.clone()));
        for p in info.params.iter() {
            let mut value = p.local.and_then(|l| env.get_var(l));
            if value.is_none() {
                if let Some(a) = p.arg {
                    value = Some(self.arg_value(args, a));
                }
            }
            record(&run, p.point, &value.unwrap_or_else(Value::undef));
        }
        let _ = code;
        set_slot(&run, RUN_STMT, Value::Int(1));
        true
    }

    /// OP_STMT of a traced body: v the value of the statement before; false when the trap caught it
    pub fn trace_stmt(&mut self, f: &CodeFrame, info: &TraceInfo, v: &Value) -> bool {
        let Some(trace) = self.trace.clone() else { return true };
        if !trace.active.get() || info.body.is_none() {
            return true;
        }
        let run = f.env.run.borrow().as_ref().and_then(as_run);
        let Some(run) = run else { return self.trace_start(&trace, &f.env, f.args(), &f.code, info) };
        let at = int(&slot(&run, RUN_STMT));
        statement_value(&run, info, at, v);
        set_slot(&run, RUN_STMT, Value::Int(at + 1));
        true
    }

    /// OP_END of a traced body: v the value of its last statement; false when the trap caught it
    pub fn trace_end(&mut self, f: &CodeFrame, info: &TraceInfo, v: &Value) -> bool {
        let Some(trace) = self.trace.clone() else { return true };
        if !trace.active.get() || info.body.is_none() {
            return true;
        }
        let run = f.env.run.borrow().as_ref().and_then(as_run);
        let Some(run) = run else {
            return info.size > 0 || self.trace_start(&trace, &f.env, f.args(), &f.code, info);
        };
        statement_value(&run, info, int(&slot(&run, RUN_STMT)), v);
        true
    }

    /// a return from frame `from` (the top code frame) out of the frame at `to`
    pub fn trace_return(&mut self, from: usize, to: usize, res: &Value) {
        let Some(trace) = self.trace.clone() else { return };
        if !trace.active.get() {
            return;
        }
        let (Some(from), Some(to)) = (self.stack[from].as_code(), self.stack[to].as_code()) else { return };
        if to.code.is_module_body() {
            trace.returned.set(true);
        }
        let Some(info) = from.code.trace.borrow().clone() else { return };
        let Some(run) = from.env.run.borrow().as_ref().and_then(as_run) else { return };
        let at = int(&slot(&run, RUN_STMT));
        if at < 1 || at as usize > info.size {
            return;
        }
        let i = at as usize - 1;
        if info.modes[i] != TRACE_RETURN || info.values[i] == 0 {
            return;
        }
        record(&run, info.values[i], res);
    }

    /// an error unwinds a code frame: when the frame is in a run, the run records the error at the
    /// error point of the statement the frame was at, [error, origin], origin true for the first
    /// traced run the error unwinds; the run is kept. Not break, continue, or the trap
    pub fn trace_unwind(&mut self, f: &CodeFrame, error: &Value) {
        if self.is_jump(error) {
            return;
        }
        if error.same(&self.tr.trapped_error) {
            return;
        }
        let Some(run) = f.env.run.borrow().as_ref().and_then(as_run) else { return };
        let Some(info) = f.code.trace.borrow().clone() else { return };
        let at = f.code.stmt_at(f.pc.saturating_sub(1));
        if at < 1 || at > info.size || info.errors[at - 1] == 0 {
            return;
        }
        let point = Value::Int(info.errors[at - 1]);
        let errors = mmap_slot(&run, RUN_ERRORS);
        let origin = !self.error_traced;
        self.error_traced = true;
        if mmap_get(&errors, &point).is_some() {
            return;
        }
        mmap_set(&errors, point, Value::list(vec![error.clone(), Value::Bool(origin)]));
        keep(&run);
    }

    // ---- breakpoints ----

    /// how deep the stack is from frame `upto` (an index) down: the frames running registered code
    /// (not lazy ones)
    fn break_depth_from(&self, upto: usize) -> i64 {
        let mut depth = 0;
        for f in self.stack[..=upto.min(self.stack.len().saturating_sub(1))].iter() {
            if let Frame::Code(c) = f {
                if !c.lazy && c.code.trace.borrow().is_some() {
                    depth += 1;
                }
            }
        }
        depth
    }

    fn break_step_stops(&self, depth: i64) -> bool {
        match self.tr.step {
            STEP_NONE => false,
            STEP_OVER => depth <= self.tr.depth,
            STEP_OUT => depth < self.tr.depth,
            _ => true,
        }
    }

    fn may_break(&self) -> bool {
        self.tr.armed
            && self.tr.stopped.is_none()
            && self.nested == 0
            && self.trace.as_ref().is_some_and(|t| t.active.get() && t.breaks)
    }

    /// stop: where goes in tr.at, [task, run, body, statement, depth, kind, values]
    fn break_stop(&mut self, run: Option<Value>, stop: Stop, v: Value) {
        let Stop { info, at, depth, kind, values } = stop;
        self.tr.step = STEP_NONE;
        self.tr.stopped = Some(self.task.clone());
        self.tr.value = v;
        self.tr.at = Some(Value::list(vec![
            Value::Opaque(self.task.clone().into_opaque()),
            run.unwrap_or(Value::Null),
            info.body.clone().unwrap_or(Value::Null),
            Value::Int(at),
            Value::Int(depth),
            kind.map(Value::str).unwrap_or(Value::Null),
            values,
        ]));
        // the other tasks of its journal stop now too, where they next run, so all is as it was
        // when it stopped; _journal_resume lets them go on (the running task's journal is the vm's)
        if let Some(j) = self.journal.as_ref() {
            j.paused.set(true);
        }
        let _ = self.wait_for(None);
        self.break_signal();
    }

    /// the current task finds it would wait for itself, through tasks waiting for each other (e
    /// the DeadlockError it is about to throw): when it may stop at breakpoints it stops here
    /// instead, as at one (kind "deadlock", values [e]), in its innermost frame of traced code, so
    /// all tasks are as they were when the circle closed; it throws e when it continues
    /// (_break_resume). False when it does not stop: the caller throws e. Breakpoints need only be
    /// armed, no statement marked
    pub fn deadlock_stop(&mut self, e: &Value) -> bool {
        if !self.tr.armed || !self.may_break() {
            return false;
        }
        let found = self.stack.iter().enumerate().rev().find_map(|(i, f)| match f {
            Frame::Code(c) if !c.lazy => c.code.trace.borrow().clone().map(|info| (i, c.env.run.borrow().clone(), info, c.code.stmt_at(c.pc.saturating_sub(1)))),
            _ => None,
        });
        let Some((i, run, info, at)) = found else { return false };
        if run.is_none() {
            return false;
        }
        let depth = self.break_depth_from(i);
        self.break_stop(run, Stop { info: &info, at: at as i64, depth, kind: Some("deadlock"), values: Value::list(vec![e.clone()]) }, Value::Null);
        self.tr.throw = Some(e.clone());
        true
    }

    fn break_signal(&mut self) {
        match self.tr.waiter.take() {
            None => self.tr.signaled = true,
            Some(w) => self.ready(&w, Ok(Value::Null)),
        }
    }

    /// OP_STMT (frame f is on top of the stack, not on it while it runs: index len): whether the
    /// task stops in front of the statement at pc
    pub fn break_at(&mut self, f: &CodeFrame, info: &TraceInfo, pc: usize, v: &Value) -> bool {
        if !self.may_break() || f.lazy {
            return false;
        }
        let at = f.code.stmt_at(pc.saturating_sub(1));
        if at >= 1 && at <= info.size && info.quiet.as_ref().is_some_and(|q| q[at - 1]) {
            return false;
        }
        let stop = at >= 1 && at <= info.size && info.breaks.borrow().as_ref().is_some_and(|b| b[at - 1]);
        let depth = self.break_depth_from(self.stack.len()) + 1;
        if !stop && !self.break_step_stops(depth) {
            return false;
        }
        let run = f.env.run.borrow().clone();
        self.break_stop(run, Stop { info, at: at as i64, depth, kind: None, values: Value::Null }, v.clone());
        true
    }

    /// OP_END of a traced body: stop at a breakpoint at its end, or stepping when it is a function
    pub fn break_at_end(&mut self, f: &CodeFrame, info: &TraceInfo, v: &Value) -> bool {
        if self.tr.ended == Some(f.id) {
            self.tr.ended = None;
            return false;
        }
        if !self.may_break() || f.lazy {
            return false;
        }
        if info.body.is_none() || info.size == 0 || f.env.run.borrow().is_none() {
            return false;
        }
        let stop = info.breaks.borrow().as_ref().is_some_and(|b| b[info.size]);
        let depth = self.break_depth_from(self.stack.len()) + 1;
        if !stop && !(info.ends && self.break_step_stops(depth)) {
            return false;
        }
        self.tr.ended = Some(f.id);
        let run = f.env.run.borrow().clone();
        let values = values_list(v);
        self.break_stop(run, Stop { info, at: info.size as i64 + 1, depth, kind: Some("end"), values }, v.clone());
        true
    }

    /// a return from the top code frame `from` out of frame `to`: stepping stops when `to` is a
    /// function, as at its end
    pub fn break_at_return(&mut self, from: usize, to: usize, res: &Value) -> bool {
        if !self.may_break() {
            return false;
        }
        let (Some(fr), Some(tf)) = (self.stack[from].as_code(), self.stack[to].as_code()) else { return false };
        let Some(info) = fr.code.trace.borrow().clone() else { return false };
        let to_ends = tf.code.trace.borrow().as_ref().is_some_and(|i| i.ends);
        let run = fr.env.run.borrow().clone();
        if info.body.is_none() || !to_ends || run.is_none() {
            return false;
        }
        let depth = self.break_depth_from(to);
        if !self.break_step_stops(depth) {
            return false;
        }
        let at = run.as_ref().and_then(as_run).map_or(0, |r| int(&slot(&r, RUN_STMT)));
        let values = values_list(res);
        self.break_stop(run, Stop { info: &info, at, depth, kind: Some("return"), values }, res.clone());
        true
    }
}

/// record value v of statement at (from 1) of run, as info says
fn statement_value(run: &Gc<MList>, info: &TraceInfo, at: i64, v: &Value) {
    if at < 1 || at as usize > info.size {
        return;
    }
    let i = at as usize - 1;
    let point = info.values[i];
    if point == 0 {
        return;
    }
    match info.modes[i] {
        TRACE_FIRST => record(run, point, &v.clone().first()),
        TRACE_ALL => record(run, point, v),
        _ => {}
    }
}

/// all values v has, a List
fn values_list(v: &Value) -> Value {
    match v {
        Value::Result(r) => Value::list(r.iter().cloned().collect()),
        v => Value::list(vec![v.clone()]),
    }
}

// ---- natives ----

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_trace_new", trace_new),
        ("_trace_runs", trace_runs),
        ("_trace_stop", trace_stop),
        ("_trace_active", trace_active),
        ("_trace_clear", trace_clear),
        ("_trace_returned", trace_returned),
        ("_trace_value", trace_value),
        ("_trace_seq", trace_seq),
        ("_trace_trap", trace_trap),
        ("_trace_trapped", trace_trapped),
        ("_trace_here", trace_here),
        ("_code_trace", code_trace),
        ("_code_break", code_break),
        ("_break_set", break_set),
        ("_break_stopped", break_stopped),
        ("_break_resume", break_resume),
        ("_break_wait", break_wait),
        ("_break_signal", break_signal),
        ("_break_stack", break_stack),
    ]);
    let n = vm.native("_values_of", values_of);
    n.lazy.set(0x1);
}

pub fn trace_of(v: Option<&Value>) -> Option<Gc<Trace>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<Trace>(o),
        _ => None,
    }
}

// _trace_new(breaks): a trace, for Task.new(trace=t): the tasks that have it record the runs of
// the bodies registered with _code_trace; _trace_runs(t) gives them. Only the tasks of a trace made
// with breaks true stop at breakpoints and step (see _break_set)
fn trace_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let t = Trace {
        top: gc(MMap::new()),
        active: Cell::new(true),
        returned: Cell::new(false),
        breaks: args.get(0).is_some_and(|v| v.truthy()),
    };
    Value::Opaque(crate::heap::gc_opaque(t)).into()
}

// _trace_runs(t): the runs of the bodies that ran outside any other traced run: a MutableMap body ->
// runs (see src/trace.rs)
fn trace_runs(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = trace_of(args.get(0)) else { return vm.fail("expect a trace") };
    Value::MMap(t.top.clone()).into()
}

// _trace_stop(t): the tasks that have trace t record nothing more (a task the script started goes
// on after its statement ended)
fn trace_stop(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = trace_of(args.get(0)) else { return vm.fail("expect a trace") };
    t.active.set(false);
    Value::Null.into()
}

// _trace_active(t, [on]): get or set whether trace t records runs
fn trace_active(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = trace_of(args.get(0)) else { return vm.fail("expect a trace") };
    if let Some(v) = args.get(1) {
        t.active.set(v.truthy());
    }
    Value::Bool(t.active.get()).into()
}

// _trace_clear(t): drop all recorded runs from trace t
fn trace_clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = trace_of(args.get(0)) else { return vm.fail("expect a trace") };
    t.top.table.borrow_mut().clear();
    t.returned.set(false);
    Value::Null.into()
}

// _trace_returned(t): whether a `return` returned from the main code of a module (a statement of
// the live editor) in a task that has trace t
fn trace_returned(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = trace_of(args.get(0)) else { return vm.fail("expect a trace") };
    Value::Bool(t.returned.get()).into()
}

// _trace_value(run, point, value): record value for point in run (as a statement's value is), and
// return it; the live editor records what a print printed at its site with it
fn trace_value(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.get(2).cloned().unwrap_or_else(Value::undef);
    if let (Some(run), Some(Value::Int(point))) = (args.get(0).and_then(as_mlist), args.get(1)) {
        record(&run, *point, &v);
    }
    v.into()
}

// _trace_seq(): the number the last traced run got when it started; a run with a higher number
// started after now
fn trace_seq(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Int(vm.tr.seq).into()
}

// _trace_trap(path): stop at a run as it starts: when the run at path starts, a #List of [body, n]
// from a run at the top (n counted in the runs of its trace) to the run itself, the task throws,
// unwinding past all its catch handlers (a task waiting for it can catch it, `task.value`). Its
// errorStack then has the frame of that call, and the state is what it was when the call started;
// _trace_trapped() gives the run. _trace_trap(null) takes the trap away. The live editor replays a
// statement up to a run with it.
fn trace_trap(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    vm.tr.trap = match args.get(0) {
        Some(Value::List(l)) => Some(l.clone()),
        _ => None,
    };
    vm.tr.trapped = None;
    vm.tr.trapped_task = None;
    Value::Null.into()
}

// _trace_trapped(): the run the trap of _trace_trap caught, or null; once
fn trace_trapped(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    vm.tr.trapped.take().unwrap_or(Value::Null).into()
}

// _trace_here(): where the code that called the function calling this is, when that code has a
// trace (see _code_trace): [run, site], run the run it is in (or null), site the print site of the
// statement it is at (or null); null when it has none. The live editor's print uses it
fn trace_here(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let mut seen = 0;
    for f in vm.stack.iter().rev() {
        let Frame::Code(c) = f else { continue };
        seen += 1;
        if seen == 1 {
            continue;
        }
        let Some(info) = c.code.trace.borrow().clone() else { return Value::Null.into() };
        let at = c.code.stmt_at(c.pc.saturating_sub(1));
        let site = if at >= 1 && at <= info.size { info.sites[at - 1] } else { 0 };
        let run = c.env.run.borrow().clone().unwrap_or(Value::Null);
        let site = if site != 0 { Value::Int(site) } else { Value::Null };
        return Value::list(vec![run, site]).into();
    }
    Value::Null.into()
}

fn ints(v: Option<&Value>, size: usize) -> Vec<i64> {
    let items = match v {
        Some(Value::List(l)) => l.items.clone(),
        _ => vec![],
    };
    (0..size).map(|i| items.get(i).and_then(|v| v.as_int()).unwrap_or(0)).collect()
}

// _code_trace(code, body, values, modes, errors, sites, params): trace the runs of code (see
// _module_codes) as body, an id (null: no runs, only print sites). Per statement (in order, as its
// OP_STMTs) values the point its value is recorded at, modes what is recorded (1 the first value,
// 2 all values, 3 what a return in it returns, 0 nothing), errors the point an error that unwinds it
// is recorded at, sites the print site of the print in it (see _trace_here); 0 or null for none.
// params [[name, point]] the parameters, recorded when the first statement starts. quiet the
// statements (numbers from 1) not in the source, which stepping never stops in front of (the one the
// compiler adds before a constructor seals its object). ends true: stepping stops at the end of a
// run of it, before it returns (a function, see _break_set). False when the lists do not have a
// value for each statement of code (nothing is traced then)
fn code_trace(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Code(code)) = args.get(0) else { return vm.fail("expect code as args[1]") };
    let size = code.nstmts();
    for i in 2..6 {
        if let Some(Value::List(l)) = args.get(i) {
            if l.items.len() != size {
                *code.trace.borrow_mut() = None;
                return Value::Bool(false).into();
            }
        }
    }
    let body = args.get(1).filter(|b| !b.is_null() && !b.is_undef()).cloned();
    let quiet = match args.get(7) {
        Some(Value::List(l)) => {
            let mut q = vec![false; size + 1];
            let mut any = false;
            for n in l.items.iter() {
                if let Some(n) = n.as_int() {
                    if n >= 1 && n as usize <= size {
                        q[n as usize - 1] = true;
                        any = true;
                    }
                }
            }
            any.then_some(q)
        }
        _ => None,
    };
    let mut params = vec![];
    if let Some(Value::List(ps)) = args.get(6) {
        for p in ps.items.iter() {
            let Value::List(p) = p else { continue };
            let (Some(Value::Str(name)), Some(Value::Int(point))) = (p.items.first(), p.items.get(1)) else { continue };
            let name: Sym = name.intern();
            let local = code.localnames.items.iter().position(|n| matches!(n, Value::Str(s) if s.ptr_eq(&name)));
            let arg = code.args.iter().position(|a| a.name.as_ref().is_some_and(|n| n.ptr_eq(&name)));
            if local.is_none() && arg.is_none() {
                continue;
            }
            params.push(Param { point: *point, local, arg });
        }
    }
    let info = TraceInfo {
        body,
        size,
        values: ints(args.get(2), size),
        modes: ints(args.get(3), size).into_iter().map(|m| m as u8).collect(),
        errors: ints(args.get(4), size),
        sites: ints(args.get(5), size),
        params,
        breaks: RefCell::new(None),
        quiet,
        ends: args.get(8).is_some_and(|v| v.truthy()),
    };
    *code.trace.borrow_mut() = Some(Rc::new(info));
    Value::Bool(true).into()
}

// _code_break(code, statements): stop in front of these statements of code (registered with
// _code_trace; a #List of their numbers, from 1; one more than it has: at its end, after the last
// ran, before it returns), when a task with a trace runs them and breakpoints are armed
// (_break_set); null or [] for none
fn code_break(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let info = match args.get(0) {
        Some(Value::Code(c)) => c.trace.borrow().clone(),
        _ => None,
    };
    let Some(info) = info else { return vm.fail("expect code with a trace (see _code_trace) as args[1]") };
    let stmts = match args.get(1) {
        Some(Value::List(l)) if !l.items.is_empty() => l.clone(),
        _ => {
            *info.breaks.borrow_mut() = None;
            return Value::Null.into();
        }
    };
    let mut breaks = vec![false; info.size + 1];
    for n in stmts.items.iter() {
        match n.as_int() {
            Some(n) if n >= 1 && n as usize <= info.size + 1 => breaks[n as usize - 1] = true,
            _ => return vm.fail(format!("not a statement of that code: {}", crate::print::tl_str(n))),
        }
    }
    *info.breaks.borrow_mut() = Some(breaks);
    Value::Null.into()
}

// _break_set(step, depth): arm breakpoints (see _code_break), and step: 0 (no stepping, only at a
// breakpoint), 1 (in: at the next statement), 2 (over: the next statement no deeper than depth), 3
// (out: less deep than depth); into and over also stop at the end of a function and at a return
// (see _code_trace); _break_set() or _break_set(null) disarms, no task stops
fn break_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let step = args.get(0).and_then(|v| v.as_int());
    vm.tr.armed = step.is_some();
    if !vm.tr.armed {
        vm.tr.ended = None;
    }
    vm.tr.step = step.unwrap_or(STEP_NONE);
    vm.tr.depth = args.get(1).and_then(|v| v.as_int()).unwrap_or(0);
    vm.tr.signaled = false;
    Value::Null.into()
}

// _break_stopped(): where a task stopped, [task, run, body, statement, depth, kind, values], or null:
// run the run of the frame (null for code without runs, a module's main code), body its id,
// statement the one it stopped in front of (from 1), depth how deep it is (see _break_set); kind
// null there, `end` at the end of a body (statement one more than it has), `return` at a return
// (the statement returning; depth that of the function it returns from), values a #List of what
// it returns; `deadlock` where it found it would wait for itself (values [the DeadlockError], it
// throws that when it runs on)
fn break_stopped(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    vm.tr.at.clone().unwrap_or(Value::Null).into()
}

// _break_resume(): let the stopped task run on; false if none was stopped
fn break_resume(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let Some(stopped) = vm.tr.stopped.take() else { return Value::Bool(false).into() };
    vm.tr.at = None;
    vm.tr.signaled = false;
    let v = std::mem::replace(&mut vm.tr.value, Value::Null);
    match vm.tr.throw.take() {
        Some(e) => vm.ready(&stopped, Err(e)),
        None => vm.ready(&stopped, Ok(v)),
    }
    Value::Bool(true).into()
}

// _break_wait(): wait until a task stops, or _break_signal is called (once for each)
fn break_wait(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    if vm.tr.signaled {
        vm.tr.signaled = false;
        return Value::Null.into();
    }
    vm.tr.waiter = Some(vm.task.clone());
    let _ = vm.wait_for(None);
    Flow::Wait
}

// _break_signal(): wake the task in _break_wait (the live editor's run of the statements ended)
fn break_signal(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    vm.break_signal();
    Value::Null.into()
}

// _break_stack(): the #StackTrace of the stopped task, its frames as they are now
fn break_stack(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let Some(t) = vm.tr.stopped.clone() else { return Value::Null.into() };
    let task = t.clone().into_opaque();
    let trace = crate::vm::stack_trace_of(&t.inner.borrow().stack, 0, Value::Opaque(task));
    Value::Opaque(trace.into_opaque()).into()
}

// _values_of(value): all values value has, a #List (`f()` returning `1, 2`: [1, 2]); value is lazy
fn values_of(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Flow::Push(Box::new(ValuesOfFrame { lazy: Some(args.arg(0)) }))
}

struct ValuesOfFrame {
    lazy: Option<Value>,
}
impl NativeFrame for ValuesOfFrame {
    fn name(&self) -> &str {
        "_values_of"
    }
    fn resume(&mut self, _vm: &mut Vm, value: Value) -> Step {
        if let Some(l) = self.lazy.take() {
            return match l {
                Value::Lazy(_) | Value::LazyData(_) | Value::Closure(_) => Step::Call(gc(Args::new(l, vec![]))),
                v => Step::Done(values_list(&v)),
            };
        }
        Step::Done(values_list(&value))
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Some(l) = &self.lazy {
            t.value(l);
        }
    }
}

impl crate::heap::Trace for Trace {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.top)
    }
}
