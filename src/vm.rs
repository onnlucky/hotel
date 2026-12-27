// The VM: the frame stack, the run loop, calling and the bytecode interpreter.
//
// Hotel code never runs on the host stack: all frames live in `Vm::stack`, and one loop
// (`run_until`) resumes the top frame with the value (or error) of what it waited for. A code frame
// runs bytecode until it needs a call; the loop makes the call: a function of hotel pushes a new
// frame, a native runs right away and gives back a `Flow` (a value, an error, a call to make in its
// place, or a native frame to push that is resumed with the results of the calls it makes).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;

thread_local! {
    /// > 0 while inside a `catch_native` boundary: the panic hook records the location/message
    /// silently instead of printing an uncaught crash report.
    static CATCHING_PANIC: Cell<u32> = const { Cell::new(0) };
    static LAST_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// True while inside a `catch_native` boundary: the panic hook should record the message/location
/// via `record_caught_panic` instead of printing an uncaught crash report.
pub fn in_catch_panic() -> bool {
    CATCHING_PANIC.with(|c| c.get() > 0)
}

pub fn panic_payload_msg(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// Called by the panic hook when `in_catch_panic()` is true so `catch_native` can include the
/// Rust source file:line in the hotel Error message.
pub fn record_caught_panic(info: &std::panic::PanicHookInfo<'_>) {
    let msg = panic_payload_msg(info.payload());
    let detail = match info.location() {
        Some(loc) => format!("{} (at {}:{})", msg, loc.file(), loc.line()),
        None => msg,
    };
    LAST_PANIC.with(|slot| *slot.borrow_mut() = Some(detail));
}

/// Format a copy-paste-ready bug report for an uncaught VM panic.
pub fn format_panic_report(version: &str, info: &std::panic::PanicHookInfo<'_>) -> String {
    let msg = panic_payload_msg(info.payload());
    let mut out = String::new();
    out.push_str("hotel internal error (please report this bug):\n");
    out.push_str(&format!("  version: {} ({}/{})\n", version, std::env::consts::OS, std::env::consts::ARCH));
    out.push_str(&format!("  message: {}\n", msg));
    if let Some(loc) = info.location() {
        out.push_str(&format!("  at:      {}:{}:{}\n", loc.file(), loc.line(), loc.column()));
    }
    let bt = std::backtrace::Backtrace::force_capture();
    out.push_str(&format!("backtrace:\n{}\n", bt));
    out
}

/// Run a native function or library call inside `catch_unwind`, turning any Rust panic into
/// a descriptive detail string for hotel. On wasm32 (no unwinding) this runs `f` directly.
#[inline]
pub fn catch_native<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    #[cfg(target_arch = "wasm32")]
    {
        Ok(f())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                CATCHING_PANIC.with(|c| c.set(c.get().saturating_sub(1)));
            }
        }
        CATCHING_PANIC.with(|c| c.set(c.get() + 1));
        let _guard = Guard;
        LAST_PANIC.with(|slot| *slot.borrow_mut() = None);
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            Ok(v) => Ok(v),
            Err(payload) => {
                let detail = LAST_PANIC
                    .with(|slot| slot.borrow_mut().take())
                    .unwrap_or_else(|| panic_payload_msg(&*payload));
                Err(detail)
            }
        }
    }
}

impl Vm {
    #[cold]
    #[inline(never)]
    fn native_panic_error(&mut self, name: &str, detail: String) -> Value {
        let _ = crate::ops::take_unhashable();
        self.error(format!("internal error in {}: {}", name, detail))
    }
}

use crate::args::Args;
use crate::code::*;
use crate::collections::{List, Object};
use crate::env::Env;
use crate::heap::{gc, AnyOpaque, Gc};
use crate::number::NumCtx;
use crate::undefined::{Cause, Undef};
use crate::value::{Str, Sym, Value};

// ---- natives, classes and other kinds of values ----

pub type NativeFn = fn(&mut Vm, &Gc<Args>) -> Flow;

pub struct Native {
    pub name: Sym,
    pub f: NativeFn,
    pub lazy: Cell<u32>,  // bit n: positional argument n is passed lazily
    pub undef: Cell<u32>, // bit n: positional argument n may be undefined
    /// it ends at once, does not look at the stack, and throws or makes a call only before it changed
    /// anything: one that does either is run a second time as any other call is, so until there it must
    /// be cheap, and change nothing (see Vm::call_leaf)
    pub leaf: Cell<bool>,
    pub op: Cell<u8>,     // an operator the interpreter does itself (see fast_op), or an OP_IS_
    /// for a method of an immutable value: the same operation done on the target itself, when it
    /// is the only reference to it; None when it cannot, and then `f` makes a new value
    pub inplace: Cell<Option<InPlaceFn>>,
    /// the names of its parameters (see natives/params.rs); None: it gets a call as it is
    pub params: Cell<Option<&'static str>>,
}

/// an operation on an immutable value that changes it in place when nothing else refers to it:
/// gets the Args of a call that nothing else refers to; gives the result, the target changed, or
/// None to leave it to the native (which then makes a new value, as it always may)
pub type InPlaceFn = fn(&mut Vm, &mut Args) -> Option<Value>;

/// code, and what a call of it runs instead (Task.new(swap)): code, undefined or a String
pub type Swaps = Vec<(Gc<Code>, Value)>;

// the operators the interpreter does itself when both operands are Ints (Native::op)
pub const FAST_ADD: u8 = 1;
pub const FAST_SUB: u8 = 2;
pub const FAST_MUL: u8 = 3;
pub const FAST_MOD: u8 = 4;
pub const FAST_EQ: u8 = 5;
pub const FAST_NEQ: u8 = 6;
pub const FAST_LT: u8 = 7;
pub const FAST_LTE: u8 = 8;
pub const FAST_GT: u8 = 9;
pub const FAST_GTE: u8 = 10;

/// their names, in the order of the numbers above
pub const FAST_OPS: &[&str] = &["add", "sub", "mul", "mod", "eq", "neq", "lt", "lte", "gt", "gte"];

/// not operators, but natives the interpreter knows
pub const OP_IS_MLIST_SET: u8 = 239;
pub const OP_IS_MLIST_ADD: u8 = 240;
pub const OP_IS_SETTABLE: u8 = 241;
pub const OP_IS_SETFIELD: u8 = 242;
pub const OP_IS_SEAL: u8 = 243;
pub const OP_IS_AND: u8 = 244;
pub const OP_IS_OR: u8 = 245;
pub const OP_IS_LIST: u8 = 246;
pub const OP_IS_BREAK: u8 = 247;
pub const OP_IS_CONTINUE: u8 = 248;
pub const OP_IS_LOOP: u8 = 249;
pub const OP_IS_RETURN: u8 = 250;
pub const OP_IS_IF: u8 = 251;
pub const OP_IS_LIST_GET: u8 = 252;
pub const OP_IS_MLIST_GET: u8 = 253;
pub const OP_IS_OPASSIGN: u8 = 254;
pub const OP_IS_GOTO: u8 = 255;

/// the result of operator op, exactly as its native gives it, for two Ints and for what is quickly
/// compared; None when the native has to do it (an overflow to a bignum, a modulo by zero)
#[inline(always)]
fn fast_op(op: u8, l: &Value, r: &Value) -> Option<Value> {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => int_op(op, *a, *b),
        _ if op == FAST_EQ => scalar_eq(l, r).map(Value::Bool),
        _ if op == FAST_NEQ => scalar_eq(l, r).map(|b| Value::Bool(!b)),
        _ => None,
    }
}

/// are l and r equal (as value_eq), when one is a string or a plain value
#[inline]
fn scalar_eq(l: &Value, r: &Value) -> Option<bool> {
    let scalar = |v: &Value| matches!(v, Value::Null | Value::Bool(_) | Value::Int(_) | Value::Str(_));
    match (l, r) {
        (Value::Str(a), Value::Str(b)) => Some(a == b),
        _ if scalar(l) || scalar(r) => Some(crate::ops::value_eq(l, r)),
        _ => None,
    }
}

#[inline(always)]
fn int_op(op: u8, a: i64, b: i64) -> Option<Value> {
    Some(match op {
        FAST_EQ => Value::Bool(a == b),
        FAST_NEQ => Value::Bool(a != b),
        FAST_LT => Value::Bool(a < b),
        FAST_LTE => Value::Bool(a <= b),
        FAST_GT => Value::Bool(a > b),
        FAST_GTE => Value::Bool(a >= b),
        op => Value::Int(int_arith(op, a, b)?),
    })
}

#[inline(always)]
fn int_arith(op: u8, a: i64, b: i64) -> Option<i64> {
    match op {
        FAST_ADD => a.checked_add(b),
        FAST_SUB => a.checked_sub(b),
        FAST_MUL => a.checked_mul(b),
        FAST_MOD if b != 0 => {
            let m = a.checked_rem(b)?;
            Some(if m != 0 && (m < 0) != (b < 0) { m + b } else { m })
        }
        _ => None,
    }
}

/// a class of native values: methods for its values, statics for the class itself
pub struct Class {
    pub name: Sym,
    pub constructor: RefCell<Option<Value>>,
    pub methods: RefCell<Gc<Object>>,
    pub statics: RefCell<Gc<Object>>,
    pub superclass: Option<Gc<Class>>,
    pub mixins: RefCell<Vec<Value>>,
}

/// any other kind of value: buffers, stack traces, user objects, ...
pub trait Opaque: Any {
    fn kind_name(&self) -> &'static str;
    fn to_text(&self, v: &Value) -> String {
        format!("<{}@{}>", self.kind_name(), crate::print::addr_text(v))
    }
    fn equals(&self, _other: &Value) -> bool {
        false
    }
    fn hash(&self) -> Option<u64> {
        None
    }
    fn compare(&self, _other: &Value) -> Option<Ordering> {
        None
    }
    /// the lock of a mutable value (see task.rs)
    fn lock(&self) -> Option<&crate::task::Lock> {
        None
    }
}

pub fn opaque<T: Opaque>(v: &Value) -> Option<&T> {
    match v {
        Value::Opaque(o) => o.downcast_ref::<T>(),
        _ => None,
    }
}

/// what natives give back
pub enum Flow {
    Value(Value),
    Throw(Value),
    /// make this call in place of the native: its result is the result
    Call(Gc<Args>),
    /// push a native frame; it is resumed with null to start
    Push(Box<dyn NativeFrame>),
    /// remove frames down to (not including) frame `to`, then deliver to the frame below it
    Unwind(usize, Then),
    /// the current task waits (see Vm::wait_for): it stops here, and is resumed with what
    /// another task delivers (Vm::ready) as the result of this call
    Wait,
    /// the native pushed a code frame itself; its result is the result
    Pushed,
}

pub enum Then {
    Value(Value),
    Call(Gc<Args>),
}

impl From<Value> for Flow {
    fn from(v: Value) -> Flow {
        Flow::Value(v)
    }
}

/// what a frame does next
pub enum Step {
    /// the frame is done with this value, for the frame below it
    Done(Value),
    /// the frame throws (it is unwound, its handler first)
    Throw(Value),
    /// the frame waits for the result of this call
    Call(Gc<Args>),
    /// the frame is done, the result of this call is its result
    TailCall(Gc<Args>),
    /// while unwinding: not handled, keep unwinding
    Pass(Value),
    /// `goto`: unwind down to the scope `depth` scopes up, and make the call there
    Goto(usize, Gc<Args>),
    /// the frame waits for this one, a new one
    Push(Box<dyn NativeFrame>),
    /// the frame stays, and the task waits (stopped at a breakpoint, see trace.rs)
    Wait,
}

pub trait NativeFrame {
    fn name(&self) -> &str;
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step;
    /// an error unwinds this frame (it is no longer on the stack)
    fn error(&mut self, _vm: &mut Vm, error: Value) -> Step {
        Step::Pass(error)
    }
    /// a `return` or `goto` removes this frame (it is no longer on the stack)
    fn unwound(&mut self, _vm: &mut Vm) {}
    /// a `loop` or `while`: the interpreter knows how it goes on, and a return or break may pass it
    fn as_loop(&mut self) -> Option<&mut crate::natives::core::LoopFrame> {
        None
    }
    fn is_loop(&self) -> bool {
        false
    }
    /// the values it holds, for the cycle collector (heap.rs): one left out only leaks
    fn trace(&self, t: &mut crate::heap::Tracer);
    /// left out of stack traces (a frame the VM adds, not a call)
    fn hidden(&self) -> bool {
        false
    }
}

// ---- frames ----

/// a call being built: its parts go into the Args it will be made with
pub struct CallEntry {
    /// nothing else refers to it until the call is made
    pub args: Gc<Args>,
    /// the next part: 0 target, 1 function, 2.. the arguments
    pub at: u32,
    /// how many arguments
    pub size: u32,
    /// CALL_ flags (code.rs), and those below
    pub flags: u8,
}

/// the function may take lazy arguments
const ENTRY_LAZY: u8 = 64;
/// the function is `goto`: its argument is a call to make after unwinding
const ENTRY_GOTO: u8 = 128;

impl CallEntry {
    #[inline(always)]
    fn args_mut(&mut self) -> &mut Args {
        Gc::get_mut_acyclic(&mut self.args).expect("Args of a call being built is shared")
    }
    #[inline(always)]
    fn set_fn(&mut self, f: Value) {
        match &f {
            Value::Native(n) => {
                if n.lazy.get() != 0 {
                    self.flags |= ENTRY_LAZY;
                }
                if n.op.get() == OP_IS_GOTO {
                    self.flags |= ENTRY_GOTO;
                }
            }
            Value::Closure(c) if c.code.has_lazy => self.flags |= ENTRY_LAZY,
            _ => {}
        }
        self.args_mut().fn_ = f;
        self.at = 2;
    }
    #[inline(always)]
    fn add(&mut self, v: Value) {
        self.args_mut().data.push(v);
        self.at += 1;
    }
}

/// what a loop does next (see Vm::next_round)
enum Round {
    Run(Box<CodeFrame>),
    /// run the frame of the last round, that is made ready for it
    Again,
    Over,
    Ask,
}

/// a running call of code. Its arguments, the scope around it and its module are reached through
/// env and code, so a call counts each once
pub struct CodeFrame {
    pub id: u64,
    pub code: Gc<Code>,
    pub env: Gc<Env>,
    pub pc: usize,
    pub depth: usize,
    pub lazy: bool,
    pub started: bool,
    /// stopped at a breakpoint (see trace.rs): it continues at pc, with what it is resumed with
    pub stopped: bool,
    pub bcall: u8,
    pub calls: Vec<CallEntry>,
    pub handler: Option<Value>,
    pub invoke: Option<Gc<Args>>,
    /// the value whose lock this call holds, let go of when the frame is done (see task.rs)
    pub unlock: Option<Value>,
    /// of a lazy frame, that runs in the env of another: its own Env, empty, for the next call that
    /// uses this frame (see Vm::free_frame)
    own_env: Option<Gc<Env>>,
}

impl CodeFrame {
    fn new(code: Gc<Code>) -> Box<CodeFrame> {
        Box::new(CodeFrame {
            id: 0,
            calls: Vec::with_capacity(code.calldepth.get().max(4)),
            code,
            env: Env::blank(),
            pc: 0,
            depth: 0,
            lazy: false,
            started: false,
            stopped: false,
            bcall: 0,
            handler: None,
            invoke: None,
            unlock: None,
            own_env: None,
        })
    }
    #[inline]
    pub fn args(&self) -> &Gc<Args> {
        self.env.args.as_ref().expect("a frame without args")
    }
    #[inline(always)]
    pub fn module(&self) -> std::cell::Ref<'_, crate::code::Module> {
        self.code.module_ref()
    }
}

/// boxed, so that the run loop takes a frame off the stack and puts it back by its pointer
pub enum Frame {
    Code(Box<CodeFrame>),
    Native(Box<dyn NativeFrame>),
}

impl Frame {
    pub fn as_code(&self) -> Option<&CodeFrame> {
        match self {
            Frame::Code(c) => Some(c),
            _ => None,
        }
    }
}

// ---- stack traces ----

#[derive(Clone)]
pub enum TraceEntry {
    Code { code: Gc<Code>, env: Gc<Env>, args: Gc<Args>, pc: usize, lazy: bool },
    Native(String),
    Omitted(usize),
}

pub struct StackTrace {
    pub entries: Vec<TraceEntry>,
    /// the task it was taken in
    pub task: Value,
}

impl StackTrace {
    /// the task counts the stacks that refer to it (Task.stacks)
    fn new(entries: Vec<TraceEntry>, task: Value) -> StackTrace {
        let s = StackTrace { entries, task };
        s.count(1);
        s
    }
    fn count(&self, n: i32) {
        if let Value::Opaque(o) = &self.task {
            if let Some(t) = downcast_opaque::<crate::task::Task>(o) {
                t.stacks.set(t.stacks.get() + n);
            }
        }
    }
}
impl Drop for StackTrace {
    fn drop(&mut self) {
        self.count(-1);
    }
}

impl Opaque for StackTrace {
    fn kind_name(&self) -> &'static str {
        "StackTrace"
    }
    fn to_text(&self, _v: &Value) -> String {
        match self.entries.first() {
            None => "<StackTrace>".into(),
            Some(e) => {
                let (file, function, line) = entry_info(e);
                format!("<StackTrace: {}:{} {}>", file, crate::print::tl_str(&line), function)
            }
        }
    }
}

pub fn entry_info(e: &TraceEntry) -> (Str, Str, Value) {
    match e {
        TraceEntry::Code { code, pc, .. } => code.info_at(*pc),
        TraceEntry::Native(name) => (Str::new("<native>"), Str::new(name), Value::Int(0)),
        TraceEntry::Omitted(n) => (Str::new("..."), Str::new("frames omitted"), Value::Int(*n as i64)),
    }
}

const STACKTRACE_HEAD: usize = 50;
const STACKTRACE_TAIL: usize = 10;

// ---- kinds: the methods of native values ----

#[derive(Default)]
pub struct Kind {
    pub klass: RefCell<Option<Gc<Object>>>, // methods as an object (field lookup, with a class chain)
    pub cls: RefCell<Option<Gc<Class>>>,
    /// a klass seen before, and whether it has a `call`: the keys of an object do not change
    callable: RefCell<Option<(Gc<Object>, bool)>>,
}

impl Kind {
    /// have its values a `call`
    #[inline]
    fn is_callable(&self, call: &Sym) -> bool {
        let klass = self.klass.borrow();
        let Some(k) = klass.as_ref() else { return false };
        if let Some((seen, is)) = self.callable.borrow().as_ref() {
            if Gc::ptr_eq(seen, k) {
                return *is;
            }
        }
        let is = k.get(call).is_some();
        *self.callable.borrow_mut() = Some((k.clone(), is));
        is
    }
}

/// a quick hash for the names of kinds: they are short, and few
#[derive(Default, Clone, Copy)]
pub struct NameHash(u64);
impl std::hash::Hasher for NameHash {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut n = [0; 8];
            n[..c.len()].copy_from_slice(c);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(n)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
}

// ---- the vm ----

pub struct Vm {
    pub stack: Vec<Frame>,
    pub globals: HashMap<Sym, Value>,
    pub kinds: HashMap<&'static str, Gc<Kind>, std::hash::BuildHasherDefault<NameHash>>, // the kinds of Opaque values, by name
    pub kind_table: Vec<Option<Gc<Kind>>>,       // the built-in kinds, by Value::kind_slot
    pub num: NumCtx,
    pub next_frame_id: u64,
    pub max_depth: usize,
    pub error_value: Option<Value>,
    /// the undo journal, tape and trace of the current task (see journal.rs, trace.rs)
    pub journal: Option<Gc<crate::journal::Journal>>,
    pub tape: Option<Gc<crate::journal::Tape>>,
    pub taping: i64,
    pub trace: Option<Gc<crate::trace::Trace>>,
    pub scheduler: Option<Gc<crate::task::Scheduler>>,
    pub lock_pause_granted: bool,
    pub io_loop_task: Option<Gc<crate::task::Task>>,
    /// schedulers a task waits on in Scheduler.wait, see Vm::wake_scheduler_wait (and some that are done)
    pub waiting_schedulers: Vec<Gc<crate::task::Scheduler>>,
    /// a traced run recorded the error being thrown (see trace.rs unwind)
    pub error_traced: bool,
    /// the epoch of the random state (see journal.rs)
    pub rng_epoch: i64,
    /// the task locals (Task.locals): an Object, with cwd its working directory; None until asked
    /// for, then {cwd=host.cwd}
    pub locals: Option<Gc<crate::collections::Object>>,
    /// what calls of code run instead in this task (Task.new(swap)): code, undefined or a String
    pub swap: Option<Gc<Swaps>>,
    /// tracing state shared by all tasks: runs counted, the trap, breakpoints (see trace.rs)
    pub tr: crate::trace::TraceGlobals,
    /// the handler of the last error caught (a value thrown again in it keeps its stack)
    pub caught_handler: Option<Value>,
    /// the stack the next throw of a plain value gets (a task's error, thrown again where it is
    /// waited for)
    pub rethrow_stack: Option<Gc<StackTrace>>,
    pub error_stack: Option<Gc<StackTrace>>,
    pub error_class: Gc<Object>,
    pub undefined_error_class: Gc<Object>,
    pub argument_error_class: Gc<Object>,
    pub deadlock_error_class: Gc<Object>,
    pub class_class: Option<Gc<Class>>,
    /// `_envstore`, that a store to a var calls while another task holds the lock of its env
    pub envstore_native: Option<Gc<Native>>,
    pub exit_code: Option<i32>,
    /// the state of random numbers (xorshift64*)
    pub rng: u64,
    pub out: Vec<u8>,
    /// the hotel functions init.tl sets for `"$x"` and `print` of values that are not plain
    pub text_fallback: Option<Value>,
    pub print_fallback: Option<Value>,
    /// the boot module: _install_global also sets its link of that name
    pub init_module: Option<Gc<Module>>,
    /// the compiled compiler (modules/compiler.tlb), for _vm_get_compiler
    pub compiler: Option<std::rc::Rc<[u8]>>,
    /// seconds since the epoch, for time() (the clock above only measures)
    pub wall_clock: fn() -> f64,
    /// fills the bytes from a secure random source; false when there is none (crypto.randomBytes)
    pub entropy: fn(&mut [u8]) -> bool,
    /// the main task: the program is done when it is
    pub main: Option<Gc<crate::task::Task>>,
    /// timers, commands for the host, and its environment (host.rs)
    pub host: crate::host::HostState,
    /// the task running now, the tasks ready to run, the last task id
    pub task: Gc<crate::task::Task>,
    pub run_q: std::collections::VecDeque<Gc<crate::task::Task>>,
    pub next_task_id: u64,
    /// the current task waits: the run loop stops
    pub suspend: bool,
    /// of the current task: calls until it lets others run, its quota of calls (0 none, 1 used
    /// up), how long it may run (0 no limit, < 0 ran out), how long it ran before and since when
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
    /// seconds, to measure the time tasks run (see task::default_clock)
    pub clock: fn() -> f64,
    /// where a Canvas draws (natives/canvas.rs): a real canvas in the browser, none on its own
    pub canvas: Option<Box<dyn crate::natives::canvas::CanvasHost>>,
    /// how many runs of hotel code natives started inside each other (Vm::call): a task cannot wait
    /// inside one, it would have to leave the native
    pub(crate) nested: usize,
    pub syms: Syms,
    args_pool: Vec<Gc<Args>>,   // Args of finished calls, to use again with their argument lists
    #[expect(clippy::vec_box, reason = "a frame goes to and from the stack in its box, without copying it")]
    frame_pool: Vec<Box<CodeFrame>>, // finished frames, each with an empty Env and call list
}

pub struct Syms {
    pub class: Sym,
    pub call: Sym,
    pub get: Sym,
    pub set: Sym,
    /// the methods `get` and `set` (x[k] and x[k] = v)
    pub get_m: Sym,
    pub rbuf: Sym,
    pub set_m: Sym,
    pub this: Sym,
    pub block: Sym,
    pub lhs: Sym,
    pub rhs: Sym,
    pub msg: Sym,
    pub stack: Sym,
    pub origin: Sym,
    pub methods: Sym,
    /// what `break` and `continue` throw: texts of their own, no symbols, so `throw "break"` is no jump
    pub break_: Sym,
    pub continue_: Sym,
    pub else_: Sym,
}

pub type Delivery = Result<Value, Value>;

const POOL_MAX: usize = 256; // how many Args (and argument lists) to keep for use again
const POOL_VEC_MAX: usize = 16; // the largest argument list to keep

impl Default for Vm {
    fn default() -> Vm {
        Vm::new()
    }
}

impl Vm {
    pub fn new() -> Vm {
        let s = |n: &str| Str::sym(n);
        let syms = Syms {
            class: s("class"),
            call: s("call"),
            get: s("_get"),
            set: s("_set"),
            get_m: s("get"),
            rbuf: s("rbuf"),
            set_m: s("set"),
            this: s("this"),
            block: s("block"),
            lhs: s("lhs"),
            rhs: s("rhs"),
            msg: s("msg"),
            stack: s("stack"),
            origin: s("origin"),
            methods: s("methods"),
            break_: crate::value::Str::new("break"),
            continue_: crate::value::Str::new("continue"),
            else_: s("else"),
        };
        let error_class = Object::from_pairs(vec![(s("call"), Value::Null), (s("class"), Value::Null)]);
        let undefined_error_class =
            Object::from_pairs(vec![(s("call"), Value::Null), (s("class"), Value::Object(error_class.clone()))]);
        let argument_error_class =
            Object::from_pairs(vec![(s("call"), Value::Null), (s("class"), Value::Object(error_class.clone()))]);
        let deadlock_error_class = Object::from_pairs(vec![(s("class"), Value::Null)]);
        let mut vm = Vm {
            stack: vec![],
            globals: HashMap::new(),
            kinds: HashMap::default(),
            kind_table: vec![None; crate::value::KIND_SLOTS.len()],
            num: NumCtx::default(),
            next_frame_id: 1,
            max_depth: 1_000_000,
            error_value: None,
            caught_handler: None,
            rethrow_stack: None,
            journal: None,
            tape: None,
            taping: 0,
            trace: None,
            scheduler: None,
            lock_pause_granted: false,
            io_loop_task: None,
            waiting_schedulers: vec![],
            error_traced: false,
            rng_epoch: 0,
            tr: crate::trace::TraceGlobals::new(),
            swap: None,
            locals: None,
            error_stack: None,
            task: Gc::new(crate::task::Task::new(0, 1_000_000, NumCtx::default())),
            run_q: Default::default(),
            next_task_id: 0,
            suspend: false,
            ticks: crate::task::START_TICKS,
            limit: 0,
            init_limit: 0,
            time_limit: 0.0,
            init_time_limit: 0.0,
            run_time: 0.0,
            run_start: 0.0,
            aborted: false,
            own_limit: false,
            own_time_limit: false,
            clock: crate::task::default_clock,
            canvas: None,
            nested: 0,
            error_class,
            undefined_error_class,
            argument_error_class,
            deadlock_error_class,
            class_class: None,
            envstore_native: None,
            exit_code: None,
            rng: 88172645463325252,
            text_fallback: None,
            print_fallback: None,
            init_module: None,
            main: None,
            compiler: None,
            wall_clock: crate::task::wall_clock,
            entropy: crate::natives::crypto::entropy,
            host: Default::default(),
            out: Vec::with_capacity(8192),
            syms,
            args_pool: Vec::with_capacity(POOL_MAX),
            frame_pool: Vec::with_capacity(POOL_MAX),
        };
        crate::natives::install(&mut vm);
        for (name, class) in [
            ("Error", vm.error_class.clone()),
            ("UndefinedError", vm.undefined_error_class.clone()),
            ("ArgumentError", vm.argument_error_class.clone()),
            ("DeadlockError", vm.deadlock_error_class.clone()),
        ] {
            vm.global(name, Value::Object(class));
        }
        vm
    }

    // ---- globals, natives, kinds ----

    pub fn global(&mut self, name: &str, v: Value) {
        self.globals.insert(Str::sym(name), v);
    }
    pub fn get_global(&self, name: &str) -> Option<Value> {
        self.globals.get(&Str::sym(name)).cloned()
    }

    pub fn native_fn(name: &str, f: NativeFn) -> Gc<Native> {
        gc(Native { name: Str::sym(name), f, lazy: Cell::new(0), undef: Cell::new(0),
            leaf: Cell::new(false), op: Cell::new(0), inplace: Cell::new(None), params: Cell::new(None) })
    }
    pub fn native(&mut self, name: &str, f: NativeFn) -> Gc<Native> {
        let n = Vm::native_fn(name, f);
        self.global(name, Value::Native(n.clone()));
        n
    }
    pub fn natives(&mut self, list: &[(&str, NativeFn)]) {
        for (name, f) in list {
            self.native(name, *f);
        }
    }

    /// an object of methods; a None is a placeholder the boot script fills in
    pub fn methods(list: &[(&str, Option<NativeFn>)]) -> Gc<Object> {
        Object::from_pairs(
            list.iter()
                .map(|(n, f)| {
                    let v = match f {
                        Some(f) => Value::Native(Vm::native_fn(n, *f)),
                        None => Value::Null,
                    };
                    (Str::sym(n), v)
                })
                .collect(),
        )
    }

    pub fn class(name: &str, ctor: Option<Value>, methods: Gc<Object>, statics: Gc<Object>) -> Gc<Class> {
        gc(Class {
            name: Str::sym(name),
            constructor: RefCell::new(ctor),
            methods: RefCell::new(methods),
            statics: RefCell::new(statics),
            superclass: None,
            mixins: RefCell::new(vec![]),
        })
    }

    pub fn kind(&mut self, name: &'static str) -> Gc<Kind> {
        if let Some(slot) = crate::value::KIND_SLOTS.iter().position(|n| *n == name) {
            return self.kind_table[slot].get_or_insert_with(Default::default).clone();
        }
        self.kinds.entry(name).or_default().clone()
    }

    /// the kind entry of a value (the methods of numbers, strings, lists, ...)
    #[inline]
    pub fn kind_of(&self, v: &Value) -> Option<&Gc<Kind>> {
        match v.kind_slot() {
            Some(slot) => self.kind_table[slot].as_ref(),
            None => self.kinds.get(v.kind_name()),
        }
    }

    pub fn class_for(&self, v: &Value) -> Option<Gc<Class>> {
        self.kind_of(v).and_then(|k| k.cls.borrow().clone())
    }

    // ---- errors ----

    pub fn error_object(&self, class: &Gc<Object>, msg: Value) -> Value {
        let s = &self.syms;
        Value::Object(Object::from_pairs(vec![
            (s.msg.clone(), msg),
            (s.stack.clone(), Value::Null),
            (s.class.clone(), Value::Object(class.clone())),
            (s.origin.clone(), Value::Null),
        ]))
    }
    /// an Error with this message, to throw
    pub fn error(&self, msg: impl Into<String>) -> Value {
        self.error_object(&self.error_class, Value::string(msg.into()))
    }
    pub fn fail(&self, msg: impl Into<String>) -> Flow {
        Flow::Throw(self.error(msg))
    }
    /// a DeadlockError: tasks that wait for each other in a circle, the current one first, waiting
    /// for `on` (a value whose lock the next one holds, or the next task's result). They are named
    /// "task 1" to "task n" around the circle, from the one started first. Its `cycle` has for each
    /// {name, text, task, waitsFor, stack, threw}: what it waits for in words, the value or task it
    /// waits for, its StackTrace, and whether it is the current one, that throws; the message has
    /// the texts in one line
    /// `stacks` are the stacks alone, each StackTrace's `task` the task of it
    pub fn deadlock_error(&self, tasks: &[Gc<crate::task::Task>], on: &Value) -> Value {
        let s = &self.syms;
        let sym = crate::value::Str::sym;
        let n = tasks.len();
        let first = (0..n).min_by_key(|&i| tasks[i].id).unwrap_or(0);
        let name = |j: usize| format!("task {}", j % n + 1);
        let mut parts = Vec::new();
        let mut stacks = Vec::new();
        let mut cycle = Vec::new();
        for j in 0..n {
            let i = (first + j) % n;
            let t = &tasks[i];
            let stack = if Gc::ptr_eq(t, &self.task) {
                self.stack_trace(0)
            } else {
                stack_trace_of(&t.inner.borrow().stack, 0, Value::Opaque(t.clone().into_opaque()))
            };
            let o = stack.into_opaque();
            let stack = Value::Opaque(o);
            let waits = if i == 0 { Some(on.clone()) } else { t.inner.borrow().waiting.as_ref().and_then(|w| w.target_value()) };
            let next = &tasks[(i + 1) % n];
            let waits_task = matches!(&waits, Some(Value::Opaque(o))
                if downcast_opaque::<crate::task::Task>(o).is_some_and(|w| Gc::ptr_eq(&w, next)));
            let text = match &waits {
                _ if waits_task && n == 1 => "task 1 waits for its own result".to_string(),
                _ if waits_task => format!("{} waits for the result of {}", name(j), name(j + 1)),
                // the lock of the vars closures share, held by an op-assign (see Env.lock)
                Some(Value::Env(_)) => format!("{} waits for a var, held by {}", name(j), name(j + 1)),
                Some(v) => format!("{} waits for {}, held by {}", name(j), self.preview(v), name(j + 1)),
                None => format!("{} waits for {}", name(j), name(j + 1)),
            };
            parts.push(text.clone());
            cycle.push(Value::Object(Object::from_pairs(vec![
                (sym("name"), Value::string(name(j))),
                (sym("text"), Value::string(text)),
                (sym("task"), Value::Opaque(t.clone().into_opaque())),
                (sym("waitsFor"), waits.unwrap_or(Value::Null)),
                (sym("stack"), stack.clone()),
                (sym("threw"), Value::Bool(i == 0)),
            ])));
            stacks.push(stack);
        }
        Value::Object(Object::from_pairs(vec![
            (s.msg.clone(), Value::string(format!("deadlock: {}", parts.join("; ")))),
            (sym("stacks"), Value::list(stacks)),
            (sym("cycle"), Value::list(cycle)),
            (s.class.clone(), Value::Object(self.deadlock_error_class.clone())),
        ]))
    }
    pub fn argument_error(&self, msg: impl Into<String>) -> Flow {
        Flow::Throw(self.error_object(&self.argument_error_class, Value::string(msg.into())))
    }
    /// an UndefinedError caused by undefined u, its origin where u came from
    pub fn undefined_error(&mut self, msg: impl Into<String>, u: &Value) -> Value {
        let mut msg = msg.into();
        if let Value::Undef(u) = u {
            if let Some(why) = u.cause() {
                msg = format!("{} (undefined: {})", msg, why.text());
            }
        }
        self.undefined_error_as(msg, u)
    }
    /// the same with a message that has the cause of u already
    pub fn undefined_error_as(&mut self, msg: String, u: &Value) -> Value {
        let err = self.error_object(&self.undefined_error_class.clone(), Value::string(msg));
        if let (Value::Object(o), Value::Undef(u)) = (&err, u) {
            let origin = self.undefined_origin(u);
            o.set_in_place(&self.syms.origin.clone(), Value::Opaque(origin.into_opaque()));
        }
        err
    }

    fn is_error_object(&self, v: &Value) -> Option<Gc<Object>> {
        let o = v.as_object()?;
        if o.len() == 4 && o.index(&self.syms.stack).is_some() && o.index(&self.syms.origin).is_some() {
            return Some(o.clone());
        }
        None
    }

    /// throw: an Error gets the stack it is thrown from; any other value but break and continue
    /// gets one kept in error_stack
    pub fn throw(&mut self, error: Value) -> Delivery {
        let is_jump = self.is_jump(&error);
        if is_jump && self.trace.is_none() {
            self.rethrow_stack = None;
            return Err(error);
        }
        let mut stack = None;
        if let Some(o) = self.is_error_object(&error) {
            match o.get(&self.syms.stack) {
                Some(Value::Opaque(t)) => {
                    if let Some(t) = downcast_opaque::<StackTrace>(&t) {
                        stack = Some(t)
                    }
                }
                _ => {
                    let t = self.stack_trace(0);
                    o.set_in_place(&self.syms.stack.clone(), Value::Opaque(t.clone().into_opaque()));
                    stack = Some(t);
                }
            }
        }
        if self.trace.is_some() && !(self.error_value.as_ref().is_some_and(|v| v.same(&error)) && self.in_handler()) {
            self.error_traced = false;
        }
        let rethrow = self.rethrow_stack.take();
        if stack.is_none() && !is_jump {
            let again = self.error_stack.is_some()
                && self.error_value.as_ref().is_some_and(|v| v.same(&error))
                && self.in_handler();
            stack = if let Some(s) = rethrow {
                Some(s)
            } else if again {
                self.error_stack.clone()
            } else {
                Some(self.stack_trace(0))
            };
        }
        if let Some(stack) = stack {
            self.error_value = Some(error.clone());
            self.error_stack = Some(stack);
        }
        Err(error)
    }

    /// before a native changes mutable value v: counts the change, and records v in the journal
    /// of the task; Some(throw) when a read-only journal refuses it
    #[inline]
    pub fn change<T: crate::journal::Journaled>(&mut self, v: &Gc<T>) -> Option<Flow> {
        v.bump();
        let j = self.journal.as_ref()?;
        match crate::journal::record(j, v) {
            Ok(()) => None,
            Err(crate::journal::ReadOnly) => Some(self.fail(crate::journal::REFUSED)),
        }
    }

    /// before a var slot of env changes: record env in the journal; Some(error) when refused
    #[inline]
    fn record_env(&mut self, env: &Gc<Env>) -> Option<Value> {
        let j = self.journal.as_ref()?;
        match crate::journal::record(j, env) {
            Ok(()) => None,
            Err(crate::journal::ReadOnly) => Some(self.error(crate::journal::REFUSED)),
        }
    }

    /// whether a read-only journal refuses outside effects and changes not made in it
    pub fn readonly(&self) -> bool {
        self.journal.as_ref().is_some_and(|j| j.readonly)
    }

    /// the error for a native that tried to hash an object not fully constructed
    fn unhashable_error(&mut self, u: &Value, flow: &Flow) -> Flow {
        let name = match u {
            Value::UObject(o) => o.cls.name.to_string(),
            u => crate::natives::objects::type_name_of(u).to_string(),
        };
        match flow {
            Flow::Value(Value::Map(_)) => self.fail(format!("a {} cannot be a key of a Map, it is not fully constructed", name)),
            Flow::Value(Value::MMap(_)) => self.fail(format!("a {} cannot be a key, it is not fully constructed", name)),
            _ => self.fail(format!("a {} cannot be in a Set, it is not fully constructed", name)),
        }
    }

    /// is the task running the handler of the last error it caught (or something it called)
    fn in_handler(&self) -> bool {
        let Some(h) = &self.caught_handler else { return false };
        self.stack.iter().any(|f| matches!(f, Frame::Code(c) if c.args().fn_.same(h)))
    }

    /// the stack as it is now, from the top code frame, skipping `skip` code frames
    pub fn stack_trace(&self, skip: usize) -> Gc<StackTrace> {
        stack_trace_of(&self.stack, skip, Value::Opaque(self.task.clone().into_opaque()))
    }

    /// where an undefined came from: its steps, then the frames below the newest step when that
    /// frame is still on the stack
    pub fn undefined_origin(&self, u: &Undef) -> Gc<StackTrace> {
        if let Some(o) = &u.0.origin {
            return o.clone();
        }
        let mut entries = vec![];
        let mut s = Some(u.0.clone());
        let mut newest = None;
        while let Some(d) = s {
            if let Some(step) = &d.step {
                if newest.is_none() {
                    newest = Some(step.frame);
                }
                let env = Env::blank();
                entries.push(TraceEntry::Code { code: step.code.clone(), env, args: Args::empty(), pc: step.pc, lazy: false });
            }
            s = d.prev.clone();
        }
        entries.reverse();
        if let Some(id) = newest {
            if let Some(i) = self.stack.iter().position(|f| f.as_code().is_some_and(|c| c.id == id)) {
                for f in self.stack[..i].iter().rev().take(STACKTRACE_HEAD + STACKTRACE_TAIL) {
                    if let Frame::Code(c) = f {
                        entries.push(TraceEntry::Code {
                            code: c.code.clone(),
                            env: c.env.clone(),
                            args: c.args().clone(),
                            pc: c.pc,
                            lazy: c.lazy,
                        });
                    }
                }
            }
        }
        gc(StackTrace::new(entries, Value::Opaque(self.task.clone().into_opaque())))
    }

    // ---- running ----

    /// run frames until the stack is back to `base` frames; the result of the last one
    pub fn run_until(&mut self, base: usize, mut d: Delivery) -> Delivery {
        loop {
            if self.stack.len() <= base {
                return d;
            }
            let unwinding = d.is_err();
            // the frame that runs is not on the stack meanwhile
            d = match self.stack.pop().unwrap() {
                Frame::Code(mut f) => {
                    let step;
                    (f, step) = match d {
                        Ok(v) => self.exec(f, v, base),
                        Err(e) => {
                            let step = self.code_error(&mut f, e);
                            (f, step)
                        }
                    };
                    match step {
                        Step::Call(call) => {
                            self.stack.push(Frame::Code(f));
                            self.invoke(call)
                        }
                        Step::Done(v) => {
                            self.free_frame(f);
                            Ok(v)
                        }
                        step => self.after(Frame::Code(f), step, unwinding),
                    }
                }
                Frame::Native(mut f) => {
                    let step = match catch_native(|| match d {
                        Ok(v) => f.resume(self, v),
                        Err(e) => f.error(self, e),
                    }) {
                        Ok(step) => step,
                        Err(detail) => Step::Throw(self.native_panic_error(f.name(), detail)),
                    };
                    match step {
                        Step::Call(call) => {
                            self.stack.push(Frame::Native(f));
                            self.invoke(call)
                        }
                        step => self.after(Frame::Native(f), step, unwinding),
                    }
                }
            };
            if self.suspend {
                return d;
            }
        }
    }

    fn after(&mut self, frame: Frame, step: Step, unwinding: bool) -> Delivery {
        match step {
            Step::Done(v) => {
                self.drop_frame(frame);
                Ok(v)
            }
            Step::Pass(e) => {
                self.drop_frame(frame);
                Err(e)
            }
            Step::Throw(e) => {
                if !unwinding {
                    self.stack.push(frame);
                } else if let Frame::Code(mut f) = frame {
                    if let Some(v) = f.unlock.take() {
                        self.unlock(&v);
                    }
                }
                self.throw(e)
            }
            Step::Call(call) => {
                self.stack.push(frame);
                self.invoke(call)
            }
            Step::Push(next) => {
                self.stack.push(frame);
                self.stack.push(Frame::Native(next));
                Ok(Value::Null)
            }
            Step::TailCall(call) => {
                self.drop_frame(frame);
                self.invoke(call)
            }
            Step::Wait => {
                self.stack.push(frame);
                self.suspend = true;
                Ok(Value::Null)
            }
            Step::Goto(depth, call) => {
                self.stack.push(frame);
                match self.scope_frame(depth) {
                    Some(i) => {
                        self.unwind_to(i);
                        self.invoke(call)
                    }
                    None => self.throw(self.error("goto: no scope to go to")),
                }
            }
        }
    }

    /// call fn with args and run it to the end: for the main program and natives that must have
    /// a result now (this nests on the host stack)
    pub fn call(&mut self, call: Gc<Args>) -> Delivery {
        let base = self.stack.len();
        self.nested += 1;
        let d = self.invoke(call);
        let d = self.run_until(base, d);
        self.nested -= 1;
        d
    }

    pub fn call_fn(&mut self, f: Value, args: Vec<Value>) -> Delivery {
        self.call(gc(Args::new(f, args)))
    }

    /// run a module as the main task, until that is done
    pub fn run_module(&mut self, module: &Gc<Module>, args: Gc<Args>) -> Delivery {
        self.start_module(module, args);
        #[cfg(not(target_arch = "wasm32"))]
        return self.run_blocking();
        #[cfg(target_arch = "wasm32")]
        {
            self.run(f64::INFINITY);
            self.result().unwrap_or(Ok(Value::Null))
        }
    }

    /// start a module as the main task; a host then runs it (see host.rs)
    pub fn start_module(&mut self, module: &Gc<Module>, args: Gc<Args>) {
        let closure = gc(Closure { code: module.body.clone(), env: None });
        let mut a = (*args).clone();
        a.fn_ = Value::Closure(closure);
        let main = self.new_task();
        self.start_task(&main, crate::task::Start::Call(gc(a)));
        self.main = Some(main);
    }

    /// link the globals of a module
    pub fn link(&mut self, module: &Gc<Module>) {
        let mut linked = module.linked.borrow_mut();
        for (i, name) in module.links.iter().enumerate() {
            linked[i] = self.globals.get(name).cloned().unwrap_or(Value::Unknown);
        }
    }

    // ---- argument lists used again ----

    /// an empty Args for a call of size arguments, in an allocation used before when there is one
    #[inline(always)]
    fn take_args(&mut self, size: usize) -> Gc<Args> {
        match self.args_pool.pop() {
            Some(g) => g,
            None => gc(Args::new(Value::Null, Vec::with_capacity(size.max(4)))),
        }
    }

    /// the Args of a call of f with these arguments (as a native calls a block)
    #[inline]
    pub fn args_for<const N: usize>(&mut self, f: Value, args: [Value; N]) -> Gc<Args> {
        let mut g = self.take_args(N);
        let a = Gc::get_mut_acyclic(&mut g).expect("pooled Args is shared");
        a.fn_ = f;
        a.data.extend(args);
        g
    }

    /// a call is done: keep its Args and argument list for another call, unless anything else
    /// holds on to them (a native that kept its args, a Result, ...). The Args kept is as
    /// Args::new(null, []) gives it
    pub fn recycle(&mut self, call: Gc<Args>) {
        self.recycle_now(call)
    }

    #[inline(always)]
    fn recycle_now(&mut self, mut call: Gc<Args>) {
        if self.args_pool.len() >= POOL_MAX {
            return;
        }
        let Some(a) = Gc::get_mut_acyclic(&mut call) else { return };
        a.fn_ = Value::Null;
        if a.target.is_some() || a.method.is_some() {
            a.target = None;
            a.method = None;
        }
        a.setter = false;
        if a.names.is_some() {
            a.names = None;
            a.nnamed = 0;
        }
        if a.data.capacity() <= POOL_VEC_MAX {
            a.data.clear();
        } else {
            a.data = vec![];
        }
        self.args_pool.push(call);
    }

    /// a frame for code, one used before when there is one: its env is its own, empty
    #[inline(always)]
    fn take_frame(&mut self, code: &Gc<Code>) -> Box<CodeFrame> {
        match self.frame_pool.pop() {
            Some(mut f) => {
                // often the code it ran before, in a loop
                if !Gc::ptr_eq(&f.code, code) {
                    f.code = code.clone();
                }
                f
            }
            None => CodeFrame::new(code.clone()),
        }
    }

    /// a frame is done: keep it, its Env and Args for other calls, unless anything else holds on to
    /// those (a closure, a lazy argument or a stack trace keeps the Env, and so its values, as it is).
    /// What is kept holds no values
    fn free_frame(&mut self, f: Box<CodeFrame>) {
        self.free_frame_now(f)
    }

    #[inline(always)]
    fn free_frame_now(&mut self, mut f: Box<CodeFrame>) {
        self.clear_frame(&mut f);
        if self.frame_pool.len() < POOL_MAX && f.calls.capacity() <= POOL_VEC_MAX {
            self.frame_pool.push(f);
        }
    }

    /// let go of all that f, a frame that is done, holds: it is as one from the pool then
    #[inline(always)]
    fn clear_frame(&mut self, f: &mut CodeFrame) {
        if let Some(v) = f.unlock.take() {
            self.unlock(&v);
        }
        if !f.calls.is_empty() {
            f.calls.clear();
        }
        if f.handler.is_some() {
            f.handler = None;
        }
        if f.invoke.is_some() {
            f.invoke = None;
        }
        if f.lazy {
            // the env is that of the frame it is part of
            f.env = f.own_env.take().expect("a lazy frame without its env");
            f.lazy = false;
        } else if let Some(e) = Gc::get_mut_acyclic(&mut f.env) {
            let args = e.args.take();
            if let Some(p) = e.parent.take() {
                // the function in args holds it too, and is let go of below (a block without one: the
                // frame that runs it, and is let go of after it)
                Gc::drop_untrapped(p);
            }
            if e.link.get_mut().is_some() {
                *e.link.get_mut() = None;
            }
            if e.run.get_mut().is_some() {
                *e.run.get_mut() = None;
            }
            e.data.get_mut().clear();
            if let Some(a) = args {
                self.recycle_now(a);
            }
        } else {
            f.env = Env::blank();
        }
    }

    fn drop_frame(&mut self, frame: Frame) {
        if let Frame::Code(f) = frame {
            self.free_frame(f)
        }
    }

    /// remove the frames above len, as `return` and `goto` do, keeping what they leave for use again
    pub fn unwind_to(&mut self, len: usize) {
        while self.stack.len() > len {
            match self.stack.pop().unwrap() {
                Frame::Native(mut n) => {
                    let _ = catch_native(|| n.unwound(self));
                }
                Frame::Code(f) => self.free_frame(f),
            }
        }
    }

    fn new_frame_id(&mut self) -> u64 {
        let id = self.next_frame_id;
        self.next_frame_id += 1;
        id
    }

    fn depth(&self) -> usize {
        for f in self.stack.iter().rev() {
            if let Frame::Code(c) = f {
                return c.depth;
            }
        }
        0
    }

    /// run a frame of module code made before (see natives/frames.rs)
    pub fn push_frame_value(&mut self, f: &crate::natives::frames::FrameValue) -> Flow {
        let depth = match self.next_depth() {
            Ok(d) => d,
            Err(e) => return Flow::Throw(e),
        };
        let mut frame = self.take_frame(&f.closure.code);
        frame.env = f.env.clone();
        self.push_frame(frame, 0, false, depth);
        Flow::Pushed
    }

    /// the depth of a call made now
    #[inline]
    fn next_depth(&mut self) -> Result<usize, Value> {
        let depth = self.depth() + 1;
        if self.max_depth > 0 && depth > self.max_depth {
            return Err(self.throw(self.error("Out of recursion")).unwrap_err());
        }
        Ok(depth)
    }

    #[inline]
    fn push_frame(&mut self, mut f: Box<CodeFrame>, pc: usize, lazy: bool, depth: usize) {
        self.start_frame(&mut f, pc, lazy, depth);
        self.stack.push(Frame::Code(f));
    }

    #[inline(always)]
    fn start_frame(&mut self, f: &mut CodeFrame, pc: usize, lazy: bool, depth: usize) {
        f.id = self.new_frame_id();
        f.pc = pc;
        f.lazy = lazy;
        f.depth = depth;
        f.started = false;
        f.stopped = false;
        f.bcall = 0;
    }

    /// whether to is what runs instead of the function from in this task (Task.new(swap))
    pub fn is_swapped(&self, from: &Value, to: &Value) -> bool {
        let (Some(swap), Value::Closure(from), Value::Closure(to)) = (&self.swap, from, to) else { return false };
        matches!((&from.env, &to.env), (Some(a), Some(b)) if Gc::ptr_eq(a, b))
            && swap.iter().any(|(c, new)| Gc::ptr_eq(c, &from.code) && matches!(new, Value::Code(n) if Gc::ptr_eq(n, &to.code)))
    }

    /// what runs instead of the function of call in this task (Task.new(swap)): the call with that,
    /// or the end of the call
    #[cold]
    #[inline(never)]
    fn swapped(&mut self, call: Gc<Args>) -> Result<Gc<Args>, Delivery> {
        let (Some(swap), Value::Closure(closure)) = (&self.swap, &call.fn_) else { return Ok(call) };
        let Some((_, to)) = swap.iter().find(|(c, _)| Gc::ptr_eq(c, &closure.code)) else { return Ok(call) };
        match to {
            Value::Code(to) => {
                let mut a = (*call).clone();
                a.fn_ = Value::Closure(gc(Closure { code: to.clone(), env: closure.env.clone() }));
                Ok(gc(a))
            }
            Value::Str(_) => {
                let e = to.clone();
                Err(self.throw(e))
            }
            _ => Err(Ok(Value::undef())),
        }
    }

    /// push the frame of a call of a function of hotel
    #[inline]
    fn push_code_frame(&mut self, mut call: Gc<Args>) -> Delivery {
        if self.swap.is_some() {
            call = match self.swapped(call) {
                Ok(c) => c,
                Err(d) => return d,
            };
        }
        let depth = self.next_depth()?;
        let Value::Closure(closure) = &call.fn_ else { unreachable!("not a function of hotel") };
        let mut f = self.take_frame(&closure.code);
        self.enter(&mut f, call, depth);
        self.stack.push(Frame::Code(f));
        Ok(Value::Null)
    }

    /// may a call on target enter its function here: Some(whether it takes the lock of target), or
    /// None when invoke has to look at it
    #[inline(always)]
    fn enters(&self, target: Option<&Value>) -> Option<bool> {
        let Some(lock) = target.and_then(crate::task::lock_of) else { return Some(false) };
        if self.scheduler.is_some() {
            return None;
        }
        if lock.is_free() {
            return Some(true);
        }
        lock.owned_by(&self.task).then_some(false)
    }

    /// run call, of a function of hotel, on top of f: f is its frame then
    #[inline(always)]
    fn enter_call(&mut self, f: &mut Box<CodeFrame>, call: Gc<Args>, locks: bool) {
        let Value::Closure(c) = &call.fn_ else { unreachable!("not a function of hotel") };
        let mut callee = self.take_frame(&c.code);
        if locks {
            let target = call.target.clone().expect("a lock without a value");
            crate::task::lock_of(&target).unwrap().take(&self.task);
            callee.unlock = Some(target);
        }
        self.enter(&mut callee, call, f.depth + 1);
        self.stack.push(Frame::Code(std::mem::replace(f, callee)));
    }

    /// make f, that take_frame gave for its code, the frame of call
    #[inline(always)]
    fn enter(&mut self, f: &mut CodeFrame, call: Gc<Args>, depth: usize) {
        let Value::Closure(closure) = &call.fn_ else { unreachable!("not a function of hotel") };
        let parent = closure.env.clone();
        self.enter_in(f, parent, call, depth);
    }

    /// the same, with the scope it runs in
    #[inline(always)]
    fn enter_in(&mut self, f: &mut CodeFrame, parent: Option<Gc<Env>>, call: Gc<Args>, depth: usize) {
        let size = f.code.localnames.items.len();
        let e = Gc::get_mut_acyclic(&mut f.env).expect("the Env of a pooled frame is shared");
        e.parent = parent;
        if size > 0 {
            e.data.get_mut().resize(size, None);
        }
        e.epoch.set(crate::journal::epoch_now());
        e.args = Some(call);
        self.start_frame(f, 0, false, depth);
    }

    /// may a function of hotel run next to f without a look at what it is
    #[inline(always)]
    fn may_enter(&self, f: &CodeFrame) -> bool {
        self.swap.is_none() && (self.max_depth == 0 || f.depth < self.max_depth)
    }

    /// the value of the block i binds, when all it does is read that and nothing wants to see it run.
    /// (An undefined does: it notes where it came by)
    #[inline(always)]
    fn block_value(&self, f: &CodeFrame, i: &Instr) -> Option<Value> {
        if i.n == 0 || self.trace.is_some() {
            return None;
        }
        let returns = i.n & BLOCK_RETURNS != 0;
        let (n, d) = if returns { (i.n - BLOCK_RETURNS, i.d & 255) } else { (i.n, i.d) };
        let v = self.simple_value(f, &Instr { a: i.b, d, ..*i }, n);
        (!v.is_undef()).then_some(v)
    }

    /// run the block that is at in the data of the module, as a call without arguments: f is its
    /// frame then, on the stack above the one it was
    #[inline(always)]
    fn enter_block(&mut self, f: &mut Box<CodeFrame>, at: usize) {
        let code = match f.module().data.get(at) {
            Some(Value::Code(code)) => code.clone(),
            _ => unreachable!("a Bind without code"),
        };
        let mut callee = self.take_frame(&code);
        let call = self.args_for(Value::Code(code), []);
        self.enter_in(&mut callee, Some(f.env.clone()), call, f.depth + 1);
        self.stack.push(Frame::Code(std::mem::replace(f, callee)));
    }

    /// run the lazy argument of f that starts at pc: f is its frame then
    #[inline(always)]
    fn enter_lazy(&mut self, f: &mut Box<CodeFrame>, pc: usize) {
        let mut callee = self.take_frame(&f.code);
        callee.own_env = Some(std::mem::replace(&mut callee.env, f.env.clone()));
        self.start_frame(&mut callee, pc, true, f.depth);
        self.stack.push(Frame::Code(std::mem::replace(f, callee)));
    }

    fn push_lazy_frame(&mut self, lazy: &Gc<Lazy>) -> Delivery {
        let args = lazy.env.args.as_ref().expect("lazy without args");
        let Some(code) = args.code() else {
            return self.throw(self.error("lazy argument without its function"));
        };
        let depth = self.depth();
        let mut f = self.take_frame(code);
        f.own_env = Some(std::mem::replace(&mut f.env, lazy.env.clone()));
        self.push_frame(f, lazy.pc, true, depth);
        Ok(Value::Null)
    }

    /// a function, or what stands for one: not a List or String, whose call is an index
    pub fn is_runnable(&self, v: &Value) -> bool {
        match v {
            Value::Object(o) => o.get(&self.syms.call).is_some(),
            Value::Closure(_) | Value::Native(_) | Value::Lazy(_) | Value::LazyData(_) | Value::UClass(_) => true,
            _ => false,
        }
    }

    pub fn is_callable(&self, v: &Value) -> bool {
        match v {
            Value::Object(o) => o.get(&self.syms.call).is_some(),
            Value::Closure(_) | Value::Native(_) | Value::Lazy(_) | Value::LazyData(_) => true,
            Value::Opaque(_) => false,
            v => self.kind_of(v).is_some_and(|k| k.is_callable(&self.syms.call)),
        }
    }

    /// make a call; a function of hotel or a native frame is pushed (it then runs
    /// from the loop), a native runs now
    pub fn invoke(&mut self, call: Gc<Args>) -> Delivery {
        let mut call = call;
        loop {
            match self.tick() {
                crate::task::Tick::Go => {}
                crate::task::Tick::Yield => {
                    if self.nested == 0 {
                        self.yield_call(call);
                        return Ok(Value::Null);
                    }
                }
                crate::task::Tick::LimitPause(kind) => {
                    if self.nested == 0 {
                        self.park_call_on_limit(call, kind);
                        return Ok(Value::Null);
                    }
                    self.recycle(call);
                    let e = self.error(if kind == "time" { "Out of time" } else { "Out of quota" });
                    return self.throw(e);
                }
                crate::task::Tick::Throw(e) => {
                    self.recycle(call);
                    return self.throw(e);
                }
            }
            if call.names.is_some() && matches!(call.fn_, Value::Native(_)) {
                match crate::natives::params::place_named(self, &call) {
                    None => {}
                    Some(Ok(placed)) => call = placed,
                    Some(Err(Flow::Throw(e))) => return self.throw(e),
                    Some(Err(_)) => unreachable!("only throws"),
                }
            }
            match &call.fn_ {
                Value::Closure(_) if call.target.as_ref().is_none_or(|t| crate::task::lock_of(t).is_none()) => {
                    return self.push_code_frame(call);
                }
                Value::Lazy(l) if call.target.is_none() => {
                    let d = self.push_lazy_frame(l);
                    self.recycle(call);
                    return d;
                }
                Value::UClass(c) if call.target.is_none() => {
                    let c = c.clone();
                    call = crate::natives::classes::construct(&c, call);
                    continue;
                }
                // a change of an immutable value nothing else refers to: done in place
                Value::Native(n) => {
                    if let Some(inplace) = n.inplace.get() {
                        if let Some(a) = Gc::get_mut(&mut call) {
                            match catch_native(|| inplace(self, a)) {
                                Ok(Some(r)) => {
                                    self.recycle(call);
                                    return Ok(r);
                                }
                                Ok(None) => {}
                                Err(detail) => {
                                    let name = match &call.fn_ {
                                        Value::Native(n) => n.name.clone(),
                                        _ => Str::new("native"),
                                    };
                                    self.recycle(call);
                                    let e = self.native_panic_error(name.as_str(), detail);
                                    return self.throw(e);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            // a call on a mutable value is a message to it (see task.rs): while another task holds
            // its lock, this one waits its turn; a free lock is taken by a call that does not end
            // at once (a function of hotel, a native that goes on after it returns)
            let mut lock_free = false;
            if let Some(t) = &call.target {
                if let Some(l) = crate::task::lock_of(t) {
                    if self.scheduler.is_some()
                        && self.scheduler_should_pause_lock()
                        && !l.owned_by(&self.task)
                        && !self.task.peeks.get()
                    {
                        if !self.lock_pause_granted {
                            let t = t.clone();
                            return self.scheduler_pause_lock_call(call, t);
                        }
                        self.lock_pause_granted = false;
                    }
                    if l.is_free() {
                        lock_free = true;
                    } else if !l.owned_by(&self.task) && !self.task.peeks.get() {
                        let t = t.clone();
                        return self.lock_and_call(call, t);
                    }
                }
            }
            let mut native = false;
            let flow = match &call.fn_ {
                Value::Closure(_) => {
                    let locked = if lock_free { call.target.clone() } else { None };
                    let n = self.stack.len();
                    let d = self.push_code_frame(call);
                    if let Some(t) = locked {
                        if self.stack.len() > n {
                            self.lock_frame(t);
                        }
                    }
                    return d;
                }
                Value::Native(n) => {
                    native = true;
                    let f = n.f;
                    match catch_native(|| f(self, &call)) {
                        Ok(flow) => match crate::ops::take_unhashable() {
                            None => flow,
                            Some(u) => self.unhashable_error(&u, &flow),
                        },
                        Err(detail) => Flow::Throw(self.native_panic_error(n.name.as_str(), detail)),
                    }
                }
                Value::Lazy(l) => {
                    let l = l.clone();
                    return self.push_lazy_frame(&l);
                }
                Value::LazyData(d) => return Ok((**d).clone()),
                _ => match self.call_other(&call) {
                    Ok(flow) => flow,
                    Err(v) => return Ok(v),
                },
            };
            if lock_free {
                // a native that goes on after it returns holds the lock until it is done; one that
                // ends at once ran as one message without it
                let goes_on = match &flow {
                    Flow::Push(_) | Flow::Call(_) | Flow::Pushed => true,
                    Flow::Wait => self.nested == 0,
                    _ => false,
                };
                if goes_on {
                    self.lock_native(&call, matches!(flow, Flow::Pushed));
                }
            }
            let done = |vm: &mut Vm, call: Gc<Args>| {
                if native {
                    vm.recycle(call)
                }
            };
            match flow {
                Flow::Value(v) => {
                    done(self, call);
                    return Ok(v);
                }
                Flow::Throw(e) => {
                    done(self, call);
                    return self.throw(e);
                }
                Flow::Call(c) => done(self, std::mem::replace(&mut call, c)),
                Flow::Push(f) => {
                    done(self, call);
                    self.stack.push(Frame::Native(f));
                    return Ok(Value::Null);
                }
                Flow::Pushed => {
                    done(self, call);
                    return Ok(Value::Null);
                }
                Flow::Wait => {
                    done(self, call);
                    if self.nested > 0 {
                        // undo the wait: nothing can resume it here
                        let task = self.task.clone();
                        task.state.set(crate::task::TaskState::Run);
                        task.inner.borrow_mut().waiting = None;
                        self.run_q.retain(|t| !Gc::ptr_eq(t, &task));
                        return self.throw(self.error("a task cannot wait inside a native call"));
                    }
                    self.suspend = true;
                    return Ok(Value::Null);
                }
                Flow::Unwind(to, then) => {
                    self.unwind_to(to);
                    match then {
                        Then::Value(v) => {
                            done(self, call);
                            return Ok(v);
                        }
                        Then::Call(c) => done(self, std::mem::replace(&mut call, c)),
                    }
                }
            }
        }
    }

    /// what a call of anything but a function, native or lazy argument does: a class, an object with a
    /// `call`, ...; Err is the value of a call that is no call (a field that is not a function)
    #[inline(never)]
    fn call_other(&mut self, call: &Gc<Args>) -> Result<Flow, Value> {
        let fn_ = call.fn_.clone();
        // a field already resolved that is not callable: its value
        // (a class is called, `o.Inner(1)`, but `o.class` is the class)
        let is_class = call.method.as_ref() == Some(&self.syms.class);
        if call.target.is_some() && !self.is_callable(&fn_) && (is_class || !matches!(fn_, Value::Class(_))) {
            // a class in a field (an inner class) called with arguments makes an
            // object: `grid.Cell(1)`
            let construct = !is_class && matches!(fn_, Value::UClass(_)) && call.raw_size() > 0;
            if !construct {
                return Err(fn_);
            }
        }
        Ok(match &fn_ {
            Value::UClass(c) => Flow::Call(crate::natives::classes::construct(c, call.clone())),
            Value::UObject(o) => match crate::natives::classes::resolve(o, &self.syms.call) {
                Some(f) => Flow::Call(gc(Args::from(call, f, Some(self.syms.call.clone()), Some(fn_.clone())))),
                None => self.not_callable(call, &fn_),
            },
            Value::Object(o) => match o.get(&self.syms.call) {
                Some(field) => {
                    if !self.is_callable(&field) {
                        return Err(field);
                    }
                    let mut a = (**call).clone();
                    a.fn_ = field;
                    a.target = Some(fn_.clone());
                    if a.method.is_none() {
                        a.method = Some(self.syms.call.clone());
                    }
                    Flow::Call(gc(a))
                }
                None => self.fail(format!("{} is not a function, it cannot be called", self.preview(&fn_))),
            },
            Value::Class(c) => {
                let ctor = c.constructor.borrow().clone();
                match ctor {
                    Some(ctor) => Flow::Call(gc(Args::from(call, ctor, None, None))),
                    None => self.not_callable(call, &fn_),
                }
            }
            _ => self.not_callable(call, &fn_),
        })
    }

    /// the function of hotel just pushed is a call on v, whose lock is free: it holds the lock
    #[inline(never)]
    fn lock_frame(&mut self, v: Value) {
        let task = self.task.clone();
        if let Some(Frame::Code(f)) = self.stack.last_mut() {
            crate::task::lock_of(&v).unwrap().take(&task);
            f.unlock = Some(v);
        }
    }

    /// a native called on a value whose lock is free goes on after it returned: it holds the lock
    /// until it is done (an Unlock frame under what it pushed or calls)
    #[cold]
    #[inline(never)]
    fn lock_native(&mut self, call: &Gc<Args>, pushed: bool) {
        let t = call.target.clone().unwrap();
        crate::task::lock_of(&t).unwrap().take(&self.task);
        let at = if pushed { self.stack.len() - 1 } else { self.stack.len() };
        self.stack.insert(at, Frame::Native(Box::new(crate::task::Unlock(t))));
    }

    fn not_callable(&mut self, call: &Gc<Args>, fn_: &Value) -> Flow {
        // a native value whose class has a call method
        if let Some(cls) = self.class_for(fn_) {
            if let Some(m) = class_resolve(&cls, &self.syms.call) {
                return Flow::Call(gc(Args::from(call, m, Some(self.syms.call.clone()), Some(fn_.clone()))));
            }
        }
        self.fail(format!("{} is not a function, it cannot be called", self.preview(fn_)))
    }

    pub fn preview(&self, v: &Value) -> String {
        crate::preview::preview(v)
    }

    // ---- scopes: return and goto ----

    /// the index of the frame a return returns from: deep scopes up from the current code frame
    pub fn scope_frame(&self, deep: usize) -> Option<usize> {
        let top = self.stack.iter().rposition(|f| f.as_code().is_some())?;
        let cur = self.stack[top].as_code().unwrap();
        let target = cur.env.parent_at(deep);
        let mut scope = top;
        let mut scope_env = &cur.env;
        for i in (0..=top).rev() {
            if let Frame::Code(f) = &self.stack[i] {
                if f.lazy {
                    continue;
                }
                if let Some(t) = target {
                    if Gc::ptr_eq(&f.env, t) {
                        return Some(i);
                    }
                }
                // lexically related frames, for when the target is not on the stack (a kept block, or the
                // handler of a catch, which took the place of its function)
                if scope == top && Gc::ptr_eq(&f.env, scope_env) {
                    scope = i; // what a lazy argument is in: `return 1 if done`
                } else if let Some(p) = &scope_env.parent {
                    if Gc::ptr_eq(&f.env, p) {
                        scope = i;
                        scope_env = &f.env;
                    }
                }
            }
        }
        Some(scope)
    }

    /// return from f, that runs, to the function deep scopes up: f is its frame then, that is done.
    /// False when it is not so simple, and then nothing happened
    #[inline(always)]
    fn quick_return(&mut self, f: &mut Box<CodeFrame>, deep: usize, base: usize) -> bool {
        let Some(to) = self.returns_to(f, deep, base).filter(|_| self.tick_quick()) else { return false };
        while self.stack.len() > to {
            // (a native one is a loop, that has nothing to let go of)
            if let Some(Frame::Code(below)) = self.stack.pop() {
                self.free_frame(std::mem::replace(f, below));
            }
        }
        true
    }

    /// the length of the stack where a return from f, that runs, to the function deep scopes up goes
    /// on: only the frames from there up, and f, are to be let go of. None when it is not so simple: a
    /// native has frames in between, or it has returned already
    #[inline(always)]
    fn returns_to(&self, f: &CodeFrame, deep: usize, base: usize) -> Option<usize> {
        let target = f.env.parent_at(deep)?;
        if !f.lazy && Gc::ptr_eq(&f.env, target) {
            return Some(self.stack.len());
        }
        for i in (base..self.stack.len()).rev() {
            match &self.stack[i] {
                Frame::Code(c) if !c.lazy && Gc::ptr_eq(&c.env, target) => return Some(i),
                Frame::Native(n) if !n.is_loop() => return None,
                _ => {}
            }
        }
        None
    }

    /// `break` or `continue` in f, that runs: f is the frame that is done then, for the loop after a
    /// continue and for what waits for the loop after a break. False when it is not so simple (a
    /// handler or a native may want to know), and then nothing happened
    #[inline]
    fn quick_jump(&mut self, f: &mut Box<CodeFrame>, continues: bool, base: usize) -> bool {
        if self.trace.is_some() || f.handler.is_some() {
            return false;
        }
        let mut at = self.stack.len();
        loop {
            if at <= base {
                return false;
            }
            at -= 1;
            match &self.stack[at] {
                Frame::Code(c) if c.handler.is_none() => {}
                Frame::Native(n) if n.is_loop() => break,
                _ => return false,
            }
        }
        // (its argument is a call too)
        if !self.tick_quick_n(2) {
            return false;
        }
        while self.stack.len() > at + 1 {
            let Some(Frame::Code(below)) = self.stack.pop() else { unreachable!("only code above the loop") };
            self.free_frame(std::mem::replace(f, below));
        }
        if !continues {
            self.stack.pop();
        } else if let Some(Frame::Native(n)) = self.stack.last_mut() {
            if let Some(l) = n.as_loop() {
                l.incond = false; // as if its block ended
            }
        }
        self.rethrow_stack = None;
        true
    }

    /// make f, the frame of a block that is done, the frame of the next round of its loop, as
    /// free_frame and enter would. False when anything else holds on to its Env or Args
    #[inline(always)]
    fn again(&mut self, f: &mut CodeFrame) -> bool {
        if f.lazy || f.unlock.is_some() {
            return false;
        }
        let Some(e) = Gc::get_mut_acyclic(&mut f.env) else { return false };
        // (a goto or a handler may have called the function of the loop with arguments, in this frame)
        if !e.args.as_mut().is_some_and(|a| Gc::get_mut_acyclic(a).is_some_and(|a| a.is_bare())) {
            return false;
        }
        let data = e.data.get_mut();
        data.clear();
        data.resize(f.code.localnames.items.len(), None);
        if e.run.get_mut().is_some() {
            *e.run.get_mut() = None;
        }
        e.epoch.set(crate::journal::epoch_now());
        if f.handler.is_some() {
            f.handler = None;
        }
        f.calls.clear();
        f.invoke = None;
        let depth = f.depth;
        self.start_frame(f, 0, false, depth);
        true
    }

    /// what runs next when the loop on top of the stack goes on after its block or condition gave
    /// result: the frame for that, or when the loop is done, the one below it, that waits for a null.
    /// Round::Ask: the loop itself has to look (see LoopFrame). done is the frame that gave result
    #[inline]
    fn next_round(&mut self, done: Option<&mut CodeFrame>, result: &Value, base: usize) -> Round {
        if self.stack.len() < base + 2 || !matches!(self.stack.last(), Some(Frame::Native(n)) if n.is_loop()) {
            return Round::Ask;
        }
        let Some(Frame::Native(mut native)) = self.stack.pop() else { unreachable!() };
        let round = native.as_loop().map_or(Round::Ask, |l| self.round(l, done, result));
        if let Round::Over = round {
            let Some(Frame::Code(outer)) = self.stack.pop() else { unreachable!("round saw it") };
            return Round::Run(outer);
        }
        self.stack.push(Frame::Native(native));
        round
    }

    #[inline(always)]
    fn round(&mut self, l: &mut crate::natives::core::LoopFrame, done: Option<&mut CodeFrame>, result: &Value) -> Round {
        let Some(Frame::Code(outer)) = self.stack.last() else { return Round::Ask };
        // ticks: how many calls the condition is
        let (yes, ticks) = match &l.cond {
            None => (true, 1), // (a round counts, see LoopFrame)
            Some(_) if l.incond => (result.truthy(), 0),
            // the condition is read here when it is a value or an operator on Ints
            Some(Value::Lazy(lazy)) if Gc::ptr_eq(&lazy.env, &outer.env) => {
                let ins = outer.code.instrs();
                let i = &ins[lazy.pc];
                let v = match i.op {
                    Op::Oper if i.c == i.b => self.oper_value(outer, ins, lazy.pc),
                    op if op.is_simple() && i.c as usize == lazy.pc + 1 => Some(self.simple_value(outer, i, op as u8)),
                    _ => None,
                };
                match v {
                    Some(v) => (v.truthy(), 1 + if i.op == Op::Oper { i.d as i64 } else { 0 }),
                    None => {
                        let (code, depth) = (outer.code.clone(), outer.depth);
                        if !self.tick_quick() {
                            return Round::Ask;
                        }
                        l.incond = true;
                        let mut f = self.take_frame(&code);
                        f.own_env = Some(std::mem::replace(&mut f.env, lazy.env.clone()));
                        self.start_frame(&mut f, lazy.pc, true, depth);
                        return Round::Run(f);
                    }
                }
            }
            _ => return Round::Ask,
        };
        if !yes {
            return if ticks == 0 || self.tick_quick_n(ticks) { Round::Over } else { Round::Ask };
        }
        let Value::Closure(block) = &l.block else { return Round::Ask };
        let depth = outer.depth + 1;
        if !self.may_enter(outer) || !self.tick_quick_n(ticks + 1) {
            return Round::Ask;
        }
        l.incond = false;
        if let Some(f) = done {
            if Gc::ptr_eq(&f.code, &block.code) && f.args().fn_.same(&l.block) && self.again(f) {
                return Round::Again;
            }
        }
        let mut f = self.take_frame(&block.code);
        let call = self.args_for(l.block.clone(), []);
        self.enter(&mut f, call, depth);
        Round::Run(f)
    }

    /// result is for the native frame on top of the stack (`each`, `sort`, ...), from f that is done and
    /// cleared. None when f is the frame of the function it calls next; else what is left for
    /// run_until to do, with f of no use
    #[inline(never)]
    fn resume_native(&mut self, f: &mut CodeFrame, result: Value) -> Option<Step> {
        let Some(Frame::Native(mut native)) = self.stack.pop() else { unreachable!("not a native frame") };
        let step = match catch_native(|| native.resume(self, result)) {
            Ok(step) => step,
            Err(detail) => Step::Throw(self.native_panic_error(native.name(), detail)),
        };
        let d = match step {
            Step::Call(call) => {
                self.stack.push(Frame::Native(native));
                if let (Value::Closure(closure), None, None) = (&call.fn_, &call.target, &self.swap) {
                    let depth = self.depth() + 1;
                    if (self.max_depth == 0 || depth <= self.max_depth) && self.tick_quick() {
                        if !Gc::ptr_eq(&f.code, &closure.code) {
                            f.code = closure.code.clone();
                        }
                        self.enter(f, call, depth);
                        return None;
                    }
                }
                self.invoke(call)
            }
            step => self.after(Frame::Native(native), step, false),
        };
        // (Pass: the error was thrown already)
        Some(match d {
            Ok(v) => Step::Done(v),
            Err(e) => Step::Pass(e),
        })
    }

    // ---- methods ----

    /// resolve a method or field of a value (bmethodResolve)
    pub fn resolve(&self, target: &Value, name: &Sym) -> Option<Value> {
        match target {
            Value::Object(o) => object_resolve(o, name, &self.syms),
            Value::Class(c) => {
                if name.ptr_eq(&self.syms.class) {
                    return self.class_class.clone().map(Value::Class);
                }
                c.statics.borrow().get(name)
            }
            Value::UObject(o) => crate::natives::classes::resolve(o, name),
            Value::UClass(c) => {
                if name.ptr_eq(&self.syms.class) {
                    return self.class_class.clone().map(Value::Class);
                }
                c.classfields.get(name)
            }
            Value::Opaque(o) => {
                if let Some(r) = crate::natives::opaque_resolve(self, o, target, name) {
                    return Some(r);
                }
                self.resolve_kind(target, name)
            }
            _ => self.resolve_kind(target, name),
        }
    }

    fn resolve_kind(&self, target: &Value, name: &Sym) -> Option<Value> {
        let kind = self.kind_of(target)?;
        if let Some(cls) = kind.cls.borrow().as_ref() {
            return class_resolve(cls, name);
        }
        if let Some(klass) = kind.klass.borrow().as_ref() {
            return object_resolve(klass, name, &self.syms);
        }
        if let Some(cls) = kind.cls.borrow().as_ref() {
            return class_resolve(cls, name);
        }
        None
    }

    // ---- the interpreter ----

    /// is this not an error but a `break` or `continue` on its way to its loop
    pub fn is_jump(&self, error: &Value) -> bool {
        matches!(error, Value::Str(s) if s.ptr_eq(&self.syms.break_) || s.ptr_eq(&self.syms.continue_))
    }

    fn code_error(&mut self, f: &mut CodeFrame, error: Value) -> Step {
        if self.trace.is_some() {
            self.trace_unwind(f, &error);
            // a trap of the live editor (_trace_trap) unwinds all the way, the script cannot catch it
            if error.same(&self.tr.trapped_error)
                && self.tr.trapped_task.as_ref().is_some_and(|t| Gc::ptr_eq(t, &self.task))
            {
                return Step::Pass(error);
            }
        }
        let Some(handler) = f.handler.clone() else { return Step::Pass(error) };
        // break and continue go to their loop, past any catch
        if self.is_jump(&error) {
            return Step::Pass(error);
        }
        self.caught_handler = Some(handler.clone());
        match &handler {
            Value::Closure(_) | Value::Native(_) => Step::TailCall(gc(Args::new(handler, vec![error]))),
            h if self.is_callable(h) => Step::TailCall(gc(Args::new(handler, vec![error]))),
            h => Step::Done(h.clone()),
        }
    }

    /// is the next argument of the call being built passed lazily (its function takes some lazily)
    fn call_is_lazy(&self, call: &CallEntry) -> bool {
        let arg = call.at as usize - 2;
        if arg >= call.size as usize {
            return false;
        }
        let args = &call.args;
        match &args.fn_ {
            Value::Native(n) => {
                let mut arg = arg;
                if let Some(names) = &args.names {
                    if let Some(Value::Str(name)) = names.items.get(arg) {
                        let place = crate::natives::params::place_of(n, name.as_str());
                        return place.is_some_and(|at| at < 32 && n.lazy.get() & (1 << at) != 0);
                    }
                    arg = names.items[..arg.min(names.items.len())].iter().filter(|v| !v.is_str()).count();
                }
                arg < 32 && n.lazy.get() & (1 << arg) != 0
            }
            Value::Closure(c) => match arg_spec_for(&c.code, args.names.as_ref(), arg) {
                Some(i) => c.code.args[i].lazy,
                None => false,
            },
            _ => false,
        }
    }

    /// may the next argument of a call be undefined
    fn call_takes_undefined(&self, call: &CallEntry) -> bool {
        let arg = call.at as usize - 2;
        match &call.args.fn_ {
            Value::Native(n) => {
                let undef = n.undef.get();
                undef == !0u32 || (arg < 32 && undef & (1 << arg) != 0)
            }
            Value::Closure(c) => match arg_spec_for(&c.code, call.args.names.as_ref(), arg) {
                None => true,
                Some(i) => c.code.args[i].undef,
            },
            _ => false,
        }
    }

    fn call_name(call: &CallEntry) -> String {
        if let Some(m) = &call.args.method {
            return m.to_string();
        }
        match &call.args.fn_ {
            Value::Native(n) => n.name.to_string(),
            Value::Closure(c) => match c.code.name() {
                Some(n) if !n.is_empty() => n.to_string(),
                _ => "a function".into(),
            },
            _ => "a function".into(),
        }
    }

    /// the result of the call of a BCALL is there: an operator of a method of its left, else its
    /// right operand; the value, or the next call to make
    #[cold]
    #[inline(never)]
    fn bcall_result(&mut self, f: &mut CodeFrame, v: Value) -> Result<Value, Step> {
        let invoke = f.invoke.clone().unwrap();
        if f.bcall == 1 && v.is_undef() {
            f.bcall = 2;
            if let Some(c) = self.binop_call(&invoke, false) {
                return Err(Step::Call(c));
            }
        }
        if f.bcall == 2 && v.is_undef() {
            f.bcall = 0;
            let a = |i| crate::print::tl_str(&invoke.arg(i));
            return Err(Step::Throw(self.error(format!(
                "operator not defined for '{} {} {}'",
                a(0),
                crate::print::tl_str(&invoke.fn_),
                a(1)
            ))));
        }
        f.invoke = None;
        f.bcall = 0;
        Ok(v)
    }

    /// a statement of the source starts, in a task with a trace; v is the value of the one before
    #[cold]
    #[inline(never)]
    fn traced_stmt(&mut self, f: &mut CodeFrame, pc: usize, v: &Value) -> Option<Step> {
        let info = f.code.trace.borrow().clone()?;
        if !self.trace_stmt(f, &info, v) {
            return Some(Step::Throw(self.tr.trapped_error.clone()));
        }
        if self.tr.armed && self.break_at(f, &info, pc, v) {
            f.pc = pc;
            f.stopped = true;
            return Some(Step::Wait);
        }
        None
    }

    /// the end of code, in a task with a trace
    #[cold]
    #[inline(never)]
    fn traced_end(&mut self, f: &mut CodeFrame, v: &Value) -> Option<Step> {
        let info = f.code.trace.borrow().clone()?;
        if !self.trace_end(f, &info, v) {
            return Some(Step::Throw(self.tr.trapped_error.clone()));
        }
        if self.tr.armed && self.break_at_end(f, &info, v) {
            f.stopped = true;
            return Some(Step::Wait);
        }
        None
    }

    #[cold]
    #[inline(never)]
    fn unknown_global(&mut self, f: &CodeFrame, at: usize) -> Step {
        let name = f.module().links[at].clone();
        let hint = self.suggest_name(f, &name);
        Step::Throw(self.error(format!("'{}' is not known{}", name, hint)))
    }

    #[cold]
    #[inline(never)]
    fn no_member(&mut self, target: &Value, name: &Sym) -> Step {
        Step::Throw(self.no_member_error(target, name))
    }

    pub(crate) fn no_member_error(&mut self, target: &Value, name: &Sym) -> Value {
        if name.ptr_eq(&self.syms.set) {
            return self.error(format!(
                "cannot set a field of {}: it is not mutable (use Object.set(o, {{x=v}}), or a class with 'var x')",
                self.preview(target)
            ));
        }
        if target.is_undef() {
            return self.undefined_error(format!("undefined has no '{}'", name), target);
        }
        let hint = crate::preview::suggest_member(self, target, name);
        self.error(format!("{} has no '{}'{}", self.preview(target), name, hint))
    }

    /// a call whose arguments are values already, made as the interpreter does: an undefined one is an
    /// error unless the function takes it, one that it takes lazily is passed as a thunk
    pub(crate) fn call_evaluated(&mut self, args: Args) -> Flow {
        let size = args.data.len() as u32;
        let mut call = CallEntry { args: gc(args), at: 2, size, flags: 0 };
        for at in 0..size as usize {
            call.at = at as u32 + 2;
            let v = &call.args.data[at];
            if self.call_is_lazy(&call) {
                if !matches!(v, Value::Lazy(_) | Value::LazyData(_)) {
                    let v = Value::LazyData(gc(v.clone()));
                    call.args_mut().data[at] = v;
                }
            } else if v.is_undef() && !self.call_takes_undefined(&call) {
                let v = v.clone();
                let Step::Throw(e) = self.undefined_argument(&call, &v) else { unreachable!() };
                return Flow::Throw(e);
            }
        }
        Flow::Call(call.args)
    }

    #[cold]
    #[inline(never)]
    fn undefined_argument(&mut self, call: &CallEntry, v: &Value) -> Step {
        let name = Vm::call_name(call);
        Step::Throw(self.undefined_error(format!("cannot pass undefined to '{}'", name), v))
    }

    /// the step that makes a call; `goto f(x)` unwinds to the scope first, then makes the call there
    #[inline(always)]
    fn make_call(&mut self, f: &CodeFrame, call: Gc<Args>, under_goto: bool) -> Step {
        if !under_goto {
            return Step::Call(call);
        }
        let goto = &f.calls.last().unwrap().args;
        if goto.data.len() != 1 {
            return Step::Throw(self.error("goto requires a single argument"));
        }
        let depth = crate::number::to_i64(&goto.data[0]).max(0) as usize;
        Step::Goto(depth, call)
    }

    /// start the call of i: nothing of it is there yet
    #[inline(always)]
    fn start_call(&mut self, f: &CodeFrame, i: &Instr) -> CallEntry {
        let mut args = self.take_args(i.a as usize);
        if i.n & (CALL_NAMES | CALL_SETTER) != 0 {
            let args = Gc::get_mut_acyclic(&mut args).expect("new Args is shared");
            args.setter = i.n & CALL_SETTER != 0;
            if i.n & CALL_NAMES != 0 {
                if let Some(Value::List(names)) = f.module().data.get(i.b as usize) {
                    args.nnamed = i.d as usize;
                    if i.d == u16::MAX {
                        args.nnamed = names.items.iter().filter(|v| v.is_str()).count();
                    }
                    args.names = Some(names.clone());
                }
            }
        }
        let at = (i.n & CALL_METHOD == 0) as u32;
        CallEntry { args, at, size: i.a, flags: i.n }
    }

    /// may a call on target be done here, without Vm::invoke: no other task holds its lock
    #[inline(always)]
    pub(crate) fn may_call_now(&self, target: &Value) -> bool {
        match crate::task::lock_of(target) {
            None => true,
            Some(l) => (l.is_free() || l.owned_by(&self.task)) && self.scheduler.is_none(),
        }
    }

    /// is m, that the name of a call on target gave, just a value: the result of that call
    #[inline(always)]
    pub(crate) fn is_field(&self, target: &Value, m: &Value) -> bool {
        let plain = match m {
            // (their methods are the VM's own, without a `call`)
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Big(_) | Value::Dec(_) => true,
            Value::Str(_) | Value::List(_) | Value::Object(_) | Value::Map(_) | Value::Set(_) | Value::MList(_)
            | Value::MMap(_) | Value::MSet(_) | Value::UObject(_) => !self.is_callable(m),
            _ => false,
        };
        plain && self.may_call_now(target)
    }

    /// the element of `list[i]` (method m of target, i its simple argument), when there is one and
    /// get is the native one
    #[inline(always)]
    fn quick_index(&mut self, f: &CodeFrame, m: &Value, target: &Value, i: &Instr, next: &Instr) -> Option<Value> {
        let Value::Native(m) = m else { return None };
        let at = |v: Value, size: usize| match v {
            Value::Int(n) if n > 0 && n as u64 <= size as u64 => Some(n as usize - 1),
            Value::Int(n) if n < 0 && n.unsigned_abs() <= size as u64 => Some((size as i64 + n) as usize),
            _ => None,
        };
        let v = match (target, m.op.get()) {
            (Value::List(l), OP_IS_LIST_GET) => l.items[at(self.simple_value(f, i, i.op as u8), l.items.len())?].clone(),
            (Value::MList(l), OP_IS_MLIST_GET) if self.may_call_now(target) => {
                let items = l.items.borrow();
                items[at(self.simple_value(f, i, i.op as u8), items.len())?].clone()
            }
            _ => return None,
        };
        (!v.is_undef() && !self.under_goto(f, next) && self.tick_quick()).then_some(v)
    }

    /// an operand of a change (see mark_changes), and how many calls it is. Only reads
    #[inline(always)]
    fn operand_value(&self, f: &CodeFrame, ins: &[Instr], at: usize) -> Option<(Value, i64)> {
        let i = &ins[at];
        let (v, n) = match i.op {
            Op::Oper => (self.oper_value(f, ins, at)?, i.d as i64),
            op => (self.simple_value(f, i, op as u8), 0),
        };
        (!v.is_undef()).then_some((v, n))
    }

    /// the Whole at: its value, and where to go on. None leaves a call of _seal to the ops as they are.
    /// (Not inline, and the one place for all of these: each branch that exec gets slows down all it does)
    #[inline(never)]
    fn quick_whole(&mut self, f: &mut CodeFrame, ins: &[Instr], at: usize) -> Option<(Value, usize)> {
        let i = &ins[at];
        if i.d == WHOLE_CHANGE {
            // (where the target is, a simple op: of the method, or of _settable)
            let method = i.n == CALL_METHOD;
            let target = if method { at + 1 } else { at + 2 };
            f.pc = target;
            let v = self.simple_value(f, &ins[target], ins[target].op as u8);
            let mut calls = 1;
            if !method {
                if self.op_of(f, &ins[at + 1]) != OP_IS_SETTABLE || !matches!(v, Value::MList(_) | Value::MMap(_)) {
                    return None;
                }
                calls += 1;
            }
            let member = i.b as usize;
            if let Some(done) = self.quick_change(f, ins, member, &v, calls) {
                return Some(done);
            }
            // no: on with the target
            return (method || self.tick_quick()).then_some((v, member));
        }
        let next = i.b as usize;
        let this = f.args().target.clone()?;
        if self.op_of(f, &ins[at + 1]) != OP_IS_SEAL || self.under_goto(f, &ins[next]) || !self.tick_quick() {
            return None;
        }
        let cls = self.simple_value(f, &ins[next - 2], Op::Arg as u8);
        crate::natives::classes::end_constructor(&this, Some(&cls));
        Some((this, next))
    }

    /// `list[i] = v` for an element that is there, and `list.add(v)`, from the Member on (mark_changes
    /// found it): when list is a MutableList and its method the native one. Takes ticks for calls more
    /// than its operands are. Its value, and where to go on; None changed nothing
    #[inline(always)]
    fn quick_change(&mut self, f: &CodeFrame, ins: &[Instr], member: usize, list: &Value, mut calls: i64) -> Option<(Value, usize)> {
        let after = ins[member].c as usize;
        let Value::MList(l) = list else { return None };
        if !self.may_call_now(list) || self.under_goto(f, &ins[after]) {
            return None;
        }
        let m = f.module();
        let Some(Value::Str(name)) = m.data.get(ins[member].a as usize) else { return None };
        let Some(Value::Native(method)) = self.resolve(list, name) else { return None };
        drop(m);
        // (a statement that follows does not look at the value)
        let unused = ins[after].op == Op::Stmt && self.trace.is_none();
        let (first, n) = self.operand_value(f, ins, member + 1)?;
        calls += n;
        let r = match method.op.get() {
            OP_IS_MLIST_SET => {
                let (v, n) = self.operand_value(f, ins, past_operand(ins, member + 1)?)?;
                calls += n;
                let size = l.items.borrow().len();
                let slot = match first {
                    Value::Int(i) if i > 0 && i as u64 <= size as u64 => i as usize - 1,
                    Value::Int(i) if i < 0 && i.unsigned_abs() <= size as u64 => (size as i64 + i) as usize,
                    _ => return None,
                };
                if !self.tick_quick_n(calls) || self.change(l).is_some() {
                    return None;
                }
                let r = if unused { Value::Null } else { v.clone() };
                let old = std::mem::replace(&mut l.items.borrow_mut()[slot], v);
                drop(old);
                r
            }
            OP_IS_MLIST_ADD => {
                if !self.tick_quick_n(calls) || self.change(l).is_some() {
                    return None;
                }
                let mut items = l.items.borrow_mut();
                items.push(first);
                let size = Value::Int(items.len() as i64);
                if unused { Value::Null } else { Value::Result(gc(vec![list.clone(), size])) }
            }
            _ => return None,
        };
        Some((r, after))
    }

    /// call native n, a leaf, from the code frame that runs (it is not on the stack meanwhile). Its
    /// value, or when it did not give one what to do instead: the call as always, which gives the
    /// same again (an error then finds the frames of an undefined, and has its stack)
    fn call_leaf(&mut self, mut call: Gc<Args>) -> Result<Value, Step> {
        let Value::Native(n) = &call.fn_ else { return Err(Step::Call(call)) };
        let (native, inplace) = (n.f, n.inplace.get());
        // invoke puts arguments by name at their places
        if call.target.as_ref().is_some_and(|t| !self.may_call_now(t))
            || (call.names.is_some() && !crate::natives::params::only_block(&call))
            || !self.tick_quick()
        {
            return Err(Step::Call(call));
        }
        if let Some(inplace) = inplace {
            match catch_native(|| inplace(self, Gc::get_mut_acyclic(&mut call).expect("new Args is shared"))) {
                Ok(Some(v)) => {
                    self.recycle(call);
                    return Ok(v);
                }
                Ok(None) => {}
                Err(detail) => {
                    let name = match &call.fn_ {
                        Value::Native(n) => n.name.clone(),
                        _ => Str::new("native"),
                    };
                    self.recycle(call);
                    return Err(Step::Throw(self.native_panic_error(name.as_str(), detail)));
                }
            }
        }
        let flow = match catch_native(|| native(self, &call)) {
            Ok(flow) => flow,
            Err(detail) => {
                let name = match &call.fn_ {
                    Value::Native(n) => n.name.clone(),
                    _ => Str::new("native"),
                };
                self.recycle(call);
                return Err(Step::Throw(self.native_panic_error(name.as_str(), detail)));
            }
        };
        if let Some(u) = crate::ops::take_unhashable() {
            if let Flow::Throw(e) = self.unhashable_error(&u, &flow) {
                return Err(Step::Throw(e));
            }
        }
        match flow {
            Flow::Value(v) => {
                self.recycle(call);
                Ok(v)
            }
            _ => {
                self.untick();
                Err(Step::Call(call))
            }
        }
    }

    /// `x op= v` on a var (_opassign: env, slot, operator, v) with an operator on two Ints: read,
    /// operator and write here, without a call (nothing runs between); None leaves it to the native
    #[inline]
    fn quick_opassign(&mut self, args: &Args) -> Option<Result<Value, Value>> {
        let [Value::Env(env), Value::Int(at), Value::Native(opn), val] = &args.data[..] else { return None };
        let at = *at as usize;
        let r = {
            let data = env.data.borrow();
            match data.get(at)? {
                Some(old) => fast_op(opn.op.get(), old, val)?,
                None => return self.opassign_linked(env, at, opn.op.get(), val),
            }
        };
        if !env.lock.is_free() || !self.tick_quick() {
            return None;
        }
        if let Some(e) = self.record_env(env) {
            return Some(Err(e));
        }
        env.set(at, r.clone());
        Some(Ok(r))
    }

    /// the same for a var of a frame before this one (see Link)
    #[cold]
    #[inline(never)]
    fn opassign_linked(&mut self, env: &Gc<Env>, at: usize, op: u8, val: &Value) -> Option<Result<Value, Value>> {
        let (env, at) = env.var_target_link(at)?;
        let r = fast_op(op, env.data.borrow().get(at)?.as_ref()?, val)?;
        if !env.lock.is_free() || !self.tick_quick() {
            return None;
        }
        if let Some(e) = self.record_env(&env) {
            return Some(Err(e));
        }
        env.set(at, r.clone());
        Some(Ok(r))
    }

    /// the value of an op that only reads (op, of i; f.pc is at it): Op::is_simple
    #[inline(always)]
    fn simple_value(&self, f: &CodeFrame, i: &Instr, op: u8) -> Value {
        const NULL: u8 = Op::Null as u8;
        const TRUE: u8 = Op::True as u8;
        const FALSE: u8 = Op::False as u8;
        const INT: u8 = Op::Int as u8;
        const MODULE: u8 = Op::Module as u8;
        const LOCAL: u8 = Op::Local as u8;
        const ARG: u8 = Op::Arg as u8;
        const ENV: u8 = Op::Env as u8;
        const EVGET: u8 = Op::EVGet as u8;
        const ENVARG: u8 = Op::EnvArg as u8;
        let a = i.a as usize;
        let scope = |depth: u16| f.env.parent.as_deref().and_then(|e| e.parent_ref(depth as usize));
        // an undefined was made or read here
        let step = |v: Value, read: bool| match &v {
            Value::Undef(u) => Value::Undef(u.step(f.id, &f.code, f.pc, read)),
            _ => v,
        };
        match op {
            INT => Value::Int(i.a as i32 as i64),
            LOCAL => env_value(&f.env, a),
            ARG => match f.args().data.get(a) {
                Some(v) if (i.n & NOT_THIS != 0 || op != i.op as u8) && f.args().names.is_none() => step(v.clone(), false),
                _ => step(self.arg_value(f.args(), a), false),
            },
            ENV => match scope(i.d) {
                Some(e) => env_value(e, a),
                None => Value::Null,
            },
            EVGET => match scope(i.d) {
                Some(e) => step(env_value(e, a), true),
                None => Value::Null,
            },
            ENVARG => {
                let args = scope(i.d).and_then(|p| p.args.as_ref());
                step(args.map_or(Value::Null, |args| self.arg_value(args, a)), true)
            }
            MODULE => f.module().data.get(a).cloned().unwrap_or(Value::Null),
            NULL => Value::Null,
            TRUE => Value::Bool(true),
            FALSE => Value::Bool(false),
            _ => unreachable!("not a simple op"),
        }
    }

    /// the number of the operator (or OP_IS_) that the Global at i is, 0 for anything else
    #[inline(always)]
    fn op_of(&self, f: &CodeFrame, i: &Instr) -> u8 {
        match f.module().linked.borrow().get(i.a as usize) {
            Some(Value::Native(n)) => n.op.get(),
            _ => 0,
        }
    }

    /// the operand of an Oper at, when it is an Int. Only reads: a None leaves nothing to undo
    #[inline(always)]
    fn int_operand(&self, f: &CodeFrame, ins: &[Instr], at: usize) -> Option<i64> {
        let i = &ins[at];
        let scope = |depth: u16| f.env.parent.as_deref().and_then(|e| e.parent_ref(depth as usize));
        let slot = |env: &Env| match env.data.borrow().get(i.a as usize) {
            Some(Some(Value::Int(n))) => Some(*n),
            _ => None,
        };
        let int = |v: Option<&Value>| match v {
            Some(Value::Int(n)) => Some(*n),
            _ => None,
        };
        match i.op {
            Op::Int => Some(i.a as i32 as i64),
            Op::Local => slot(&f.env),
            Op::Arg => int(f.args().data.get(i.a as usize).filter(|_| i.n & NOT_THIS != 0 && f.args().names.is_none())),
            Op::Env | Op::EVGet => slot(scope(i.d)?),
            Op::EnvArg => int(quick_arg(scope(i.d)?.args.as_ref()?, i.a as usize)),
            Op::Oper => self.int_oper(f, ins, at),
            _ => None,
        }
    }

    /// an Oper in an Oper: this nests on the host stack, at most MAX_OPER deep
    fn int_oper(&self, f: &CodeFrame, ins: &[Instr], at: usize) -> Option<i64> {
        let op = self.op_of(f, &ins[at + 1]);
        let l = self.int_operand(f, ins, at + 2)?;
        int_arith(op, l, self.int_operand(f, ins, right_operand(ins, at + 2))?)
    }

    /// the result of the Oper at, when all it computes with are Ints (and it is not under a goto)
    #[inline(always)]
    fn quick_oper(&mut self, f: &CodeFrame, ins: &[Instr], at: usize) -> Option<Value> {
        let r = self.oper_value(f, ins, at)?;
        self.tick_quick_n(ins[at].d as i64).then_some(r)
    }

    /// the same, not counted yet as the calls it is
    #[inline(always)]
    fn oper_value(&self, f: &CodeFrame, ins: &[Instr], at: usize) -> Option<Value> {
        let op = self.op_of(f, &ins[at + 1]);
        let l = self.int_operand(f, ins, at + 2)?;
        int_op(op, l, self.int_operand(f, ins, right_operand(ins, at + 2))?)
    }

    /// the same for `x op= operand` (see quick_opassign)
    #[inline(always)]
    fn quick_opassign_int(&mut self, f: &CodeFrame, ins: &[Instr], at: usize) -> Option<Result<Value, Value>> {
        let val = self.int_operand(f, ins, at + 5)?;
        self.opassign_int(f, ins, at, val, ins[at].d as i64, ins[at].b as usize)
    }

    /// `x op= val`, of the call at that goes on at next, taking ticks for n calls
    #[inline(always)]
    fn opassign_int(&mut self, f: &CodeFrame, ins: &[Instr], at: usize, val: i64, n: i64, next: usize) -> Option<Result<Value, Value>> {
        if self.op_of(f, &ins[at + 1]) != OP_IS_OPASSIGN || self.under_goto(f, &ins[next]) {
            return None;
        }
        let env = match ins[at + 2].op {
            Op::VEnv => &f.env,
            _ => f.env.parent.as_ref()?.parent_at(ins[at + 2].d as usize)?,
        };
        let slot = ins[at + 3].a as usize;
        let old = match env.data.borrow().get(slot) {
            Some(Some(Value::Int(n))) => *n,
            _ => return None,
        };
        let r = int_op(self.op_of(f, &ins[at + 4]), old, val)?;
        // (a linked env of the repl may hold the var elsewhere)
        if env.link.borrow().is_some() || !env.lock.is_free() || !self.tick_quick_n(n) {
            return None;
        }
        if let Some(e) = self.record_env(env) {
            return Some(Err(e));
        }
        env.set(slot, r.clone());
        Some(Ok(r))
    }

    /// `x = x.add(...)`: the result goes into the slot that holds the target; the slot lets go of it
    /// for the call, so a target nothing else refers to can change in place (nothing but the native
    /// runs before the store). The result, or the call as it was for the native
    fn quick_inplace(&mut self, f: &CodeFrame, next: &Instr, inplace: InPlaceFn, mut call: Gc<Args>) -> Result<Value, Result<Gc<Args>, Value>> {
        if !self.tick_quick() {
            return Err(Ok(call));
        }
        let slot = store_slot(f, next, call.target.as_ref()).filter(|(env, _)| self.record_env(env).is_none());
        if let Some((env, at)) = slot {
            let old = env.data.borrow_mut()[at].take();
            drop(old);
            let a = Gc::get_mut_acyclic(&mut call).expect("new Args is shared");
            match catch_native(|| inplace(self, a)) {
                Ok(Some(r)) => {
                    self.recycle(call);
                    return Ok(r);
                }
                Ok(None) => {
                    // it cannot: the slot as it was, and the call as always
                    env.set(at, call.target.clone().unwrap_or(Value::Null));
                }
                Err(detail) => {
                    env.set(at, call.target.clone().unwrap_or(Value::Null));
                    let name = match &call.fn_ {
                        Value::Native(n) => n.name.clone(),
                        _ => Str::new("native"),
                    };
                    self.recycle(call);
                    return Err(Err(self.native_panic_error(name.as_str(), detail)));
                }
            }
        }
        self.untick();
        Err(Ok(call))
    }

    /// the bytecode interpreter: run frame f, which waited for `input`
    fn exec(&mut self, mut f: Box<CodeFrame>, mut input: Value, base: usize) -> (Box<CodeFrame>, Step) {
        macro_rules! stop {
            ($step:expr) => {{
                let step = $step;
                return (f, step);
            }};
        }
        let take = |v: &mut Value| std::mem::replace(v, Value::Null);
        // once for each frame it runs: a call of a function of hotel, and its return, stay in here
        // when nothing special is to be done for them
        'frame: loop {
            // SAFETY: f holds its code, and holds the same one until it is done; it is only given up
            // below, where this loop starts again with another f. (Counting it instead costs as much
            // as a tenth of a small call)
            let code: &Code = unsafe { &*(&*f.code as *const Code) };
            let module = code.module_ref();
            let ins: &[Instr] = code.instrs();
            let mut pc = f.pc;
            // the value of the statement so far, for the op that uses it next (Op::uses_value) or the
            // end; null while a call is built, so nothing is held longer than the calls need it
            let mut v: Value;
            // v is a value that a call gave, to go on with
            let mut ready = false;
            if !f.started {
                f.started = true;
                v = Value::Null;
            } else if f.stopped {
                // stopped at a statement or its end (see trace.rs): continue there with the value it had
                f.stopped = false;
                v = input;
            } else {
                v = input;
                if let Value::Undef(u) = &v {
                    v = Value::Undef(u.step(f.id, &f.code, pc, false));
                }
                if f.bcall != 0 {
                    v = match self.bcall_result(&mut f, v) {
                        Ok(v) => v,
                        Err(step) => return (f, step),
                    };
                }
                ready = !ins[pc].op.uses_value() && (f.lazy || !f.calls.is_empty());
            }

            let result = 'run: loop {
                let got = 'value: {
                    if ready {
                        ready = false;
                        break 'value take(&mut v);
                    }
                    let i = &ins[pc];
                    f.pc = pc;
                    pc += 1;
                    let (a, d) = (i.a as usize, i.d as usize);
                    // an op gives a value, or a call that has all its arguments, or goes on itself
                    let CallEntry { args: mut call, flags, .. } = 'invoke: {
                        let value = match i.op {
                            // ---- statements and the end ----
                            Op::Stmt => {
                                if self.trace.is_some() {
                                    if let Some(step) = self.traced_stmt(&mut f, pc, &v) {
                                        return (f, step);
                                    }
                                }
                                continue 'run;
                            }
                            Op::End => {
                                if self.trace.is_some() && !f.lazy {
                                    if let Some(step) = self.traced_end(&mut f, &v) {
                                        return (f, step);
                                    }
                                }
                                break 'run v;
                            }

                            // ---- calls: start one, its parts are the values that follow ----
                            Op::Oper
                                if !self.under_goto(&f, &ins[i.b as usize])
                                    && let Some(r) = self.quick_oper(&f, ins, pc - 1) =>
                            {
                                pc = i.b as usize;
                                r
                            }
                            // (its global was `break` or `continue` when this was decoded, and still is: the
                            // links of a module are filled in as it is loaded, before its code runs. Only
                            // _install_global changes them later, in init.tl, for what that installs. So
                            // the ones an IfThen finds in what it runs are not looked at again either)
                            Op::Jump if self.quick_jump(&mut f, i.n == JUMP_CONTINUE, base) => {
                                break 'run Value::Null;
                            }
                            Op::Whole if let Some((r, next)) = self.quick_whole(&mut f, ins, pc - 1) => {
                                pc = next;
                                r
                            }
                            Op::CallG | Op::Oper | Op::OpAssign | Op::Jump | Op::Whole => {
                                if i.op == Op::OpAssign {
                                    match self.quick_opassign_int(&f, ins, pc - 1) {
                                        Some(Ok(r)) => {
                                            pc = i.b as usize;
                                            break 'value r;
                                        }
                                        Some(Err(e)) => {
                                            f.pc = i.b as usize;
                                            return (f, Step::Throw(e));
                                        }
                                        None => {}
                                    }
                                }
                                v = Value::Null;
                                let mut call = self.start_call(&f, i);
                                // the next op is its function
                                let g = &ins[pc];
                                f.pc = pc;
                                pc += 1;
                                let fn_ = if g.op == Op::Global {
                                    module.linked.borrow()[g.a as usize].clone()
                                } else {
                                    self.simple_value(&f, g, g.op as u8)
                                };
                                if let Value::Unknown = fn_ {
                                    f.pc = pc;
                                    stop!(self.unknown_global(&f, g.a as usize));
                                }
                                call.set_fn(fn_);
                                pc = self.plain_args(&mut f, &mut call, ins, pc);
                                if ins[pc].op == Op::Invoke {
                                    pc += 1;
                                    break 'invoke call;
                                }
                                f.calls.push(call);
                                continue 'run;
                            }
                            Op::CCall if i.n == GUARD_BLOCK && v.truthy() => {
                                v = Value::Null;
                                let block = &ins[pc];
                                let next = ins[pc + 1].b as usize;
                                if !self.under_goto(&f, &ins[next]) && self.may_enter(&f) && self.tick_quick() {
                                    match self.block_value(&f, block) {
                                        Some(r) if block.n & BLOCK_RETURNS == 0 => {
                                            pc = next;
                                            break 'value r;
                                        }
                                        Some(r) if self.quick_return(&mut f, (block.d >> 8) as usize, base) => {
                                            break 'run r;
                                        }
                                        _ => {}
                                    }
                                    f.pc = next;
                                    self.enter_block(&mut f, block.a as usize);
                                    input = Value::Null;
                                    continue 'frame;
                                }
                                // (the block is made and called as it is)
                                let call = self.start_call(&f, i);
                                f.calls.push(call);
                                continue 'run;
                            }
                            Op::Call | Op::CCall => {
                                let taken = i.op == Op::Call || v.truthy();
                                v = Value::Null;
                                if taken {
                                    let call = self.start_call(&f, i);
                                    f.calls.push(call);
                                } else {
                                    pc = i.b as usize;
                                }
                                continue 'run;
                            }
                            Op::MethodCall => continue 'run,
                            // decoding saw that its function is one the interpreter knows: on with the operand
                            Op::OperCall => {
                                v = Value::Null;
                                pc += 1;
                                continue 'run;
                            }
                            Op::IfCall => {
                                v = Value::Null;
                                continue 'run;
                            }
                            Op::IfThen => {
                                let cond = take(&mut v).first();
                                let yes = cond.truthy();
                                let at = if yes { i.b } else { i.c } as usize;
                                let lazy = i.n & if yes { IF_THEN_LAZY } else { IF_ELSE_LAZY } != 0;
                                let invoke = &ins[a - 1];
                                let quick = i.n & IF_AS_CALL == 0
                                    && self.op_of(&f, invoke) as usize == d
                                    && !self.under_goto(&f, &ins[a]);
                                // (an undefined that is given notes where)
                                let itself = i.n & IF_ELSE_ITSELF != 0;
                                if quick && at == 0 && !(itself && cond.is_undef()) && self.tick_quick() {
                                    pc = a;
                                    break 'value if itself { cond } else { Value::Null };
                                }
                                if quick && at != 0 && lazy && self.tick_quick_n(2) {
                                    // `return x if y`
                                    let start = ins[at].b as usize;
                                    if ins[at].op == Op::ReturnCall && self.trace.is_none() {
                                        let val = match ins[start].op {
                                            Op::ReturnValue => Some((Value::Null, start)),
                                            op if op.is_simple() && ins[start + 1].op == Op::ReturnValue => {
                                                Some((self.simple_value(&f, &ins[start], op as u8), start + 1))
                                            }
                                            _ => None,
                                        };
                                        if let Some((val, end)) = val.filter(|(val, _)| !val.is_undef()) {
                                            if self.quick_return(&mut f, ins[end].d as usize, base) {
                                                break 'run val;
                                            }
                                        }
                                    }
                                    if ins[at].op == Op::Jump
                                        && self.quick_jump(&mut f, ins[at].n == JUMP_CONTINUE, base)
                                    {
                                        break 'run Value::Null;
                                    }
                                    if ins[at].op == Op::Oper && ins[at].c == ins[at].b {
                                        if let Some(r) = self.quick_oper(&f, ins, at) {
                                            pc = a;
                                            break 'value r;
                                        }
                                    } else if ins[at].op.is_simple() && ins[at].c as usize == at + 1 {
                                        let r = self.simple_value(&f, &ins[at], ins[at].op as u8);
                                        if !r.is_undef() {
                                            pc = a;
                                            break 'value r;
                                        }
                                    }
                                    f.pc = a;
                                    self.enter_lazy(&mut f, at);
                                    input = Value::Null;
                                    continue 'frame;
                                }
                                if quick && at != 0 && !lazy && self.may_enter(&f) && self.tick_quick_n(2) {
                                    match self.block_value(&f, &ins[at]) {
                                        Some(r) if ins[at].n & BLOCK_RETURNS == 0 => {
                                            pc = a;
                                            break 'value r;
                                        }
                                        Some(r) if self.quick_return(&mut f, (ins[at].d >> 8) as usize, base) => {
                                            break 'run r;
                                        }
                                        _ => {}
                                    }
                                    f.pc = a;
                                    self.enter_block(&mut f, ins[at].a as usize);
                                    input = Value::Null;
                                    continue 'frame;
                                }
                                // the call as it is
                                let mut call = self.start_call(&f, &ins[invoke.b as usize]);
                                call.set_fn(module.linked.borrow()[invoke.a as usize].clone());
                                call.add(cond);
                                if call.flags & ENTRY_LAZY != 0 {
                                    pc = add_lazy(self, &mut call, &f.env, ins, pc);
                                }
                                f.calls.push(call);
                                continue 'run;
                            }
                            Op::ReturnCall => {
                                v = Value::Null;
                                pc = i.b as usize;
                                continue 'run;
                            }
                            Op::ReturnValue => {
                                let val = take(&mut v).first();
                                let quick = self.op_of(&f, i) == OP_IS_RETURN
                                    && self.trace.is_none()
                                    && !self.under_goto(&f, &ins[pc]);
                                if quick && self.quick_return(&mut f, d, base) {
                                    break 'run val;
                                }
                                let start = &ins[i.b as usize];
                                let mut call = self.start_call(&f, start);
                                call.set_fn(module.linked.borrow()[a].clone());
                                call.add(Value::Int(d as i64));
                                if start.a == 2 {
                                    call.add(val);
                                }
                                break 'invoke call;
                            }
                            Op::SetFieldCall => {
                                v = Value::Null;
                                pc += 3;
                                continue 'run;
                            }
                            Op::SetFieldValue => {
                                let val = take(&mut v).first();
                                let start = i.b as usize;
                                if let (Some(Value::UObject(o)), Some(Value::Str(name))) =
                                    (&f.args().target, module.data.get(a))
                                {
                                    if self.op_of(&f, &ins[start + 1]) == OP_IS_SETFIELD
                                        && !self.under_goto(&f, &ins[pc])
                                        && self.tick_quick()
                                    {
                                        let journal = self.journal.is_some();
                                        if crate::natives::classes::set_new_field(o, name, &val, journal) {
                                            // (the next one does not look at it)
                                            break 'value if ins[pc].op == Op::SetFieldCall { Value::Null } else { val };
                                        }
                                        self.untick();
                                    }
                                }
                                let mut call = self.start_call(&f, &ins[start]);
                                call.set_fn(module.linked.borrow()[ins[start + 1].a as usize].clone());
                                let this = f.args().target.clone().unwrap_or_else(|| this_of(f.env.parent.as_deref()));
                                call.add(this);
                                call.add(module.data.get(a).cloned().unwrap_or(Value::Null));
                                if val.is_undef() && !self.call_takes_undefined(&call) {
                                    stop!(self.undefined_argument(&call, &val));
                                }
                                call.add(val);
                                break 'invoke call;
                            }
                            Op::OpAssignCall => {
                                v = Value::Null;
                                pc += 4;
                                continue 'run;
                            }
                            Op::OperRight => {
                                let left = take(&mut v).first();
                                let right = self.simple_value(&f, i, i.n);
                                let (at, next) = (i.b as usize, i.c as usize);
                                pc = next;
                                f.pc = pc;
                                let op = self.op_of(&f, &ins[at + 1]);
                                match fast_op(op, &left, &right) {
                                    Some(r) if !self.under_goto(&f, &ins[next]) && self.tick_quick() => r,
                                    _ => {
                                        let mut call = self.start_call(&f, &ins[at]);
                                        call.set_fn(module.linked.borrow()[ins[at + 1].a as usize].clone());
                                        call.add(left);
                                        call.add(right);
                                        break 'invoke call;
                                    }
                                }
                            }
                            Op::OpAssignValue => {
                                let val = take(&mut v).first();
                                let (at, next) = (i.b as usize, i.c as usize);
                                f.pc = next;
                                let done = match &val {
                                    Value::Int(val) => self.opassign_int(&f, ins, at, *val, 1, next),
                                    _ => None,
                                };
                                match done {
                                    Some(Ok(r)) => r,
                                    Some(Err(e)) => return (f, Step::Throw(e)),
                                    None => {
                                        let global = |i: &Instr| module.linked.borrow()[i.a as usize].clone();
                                        let env = match (ins[at + 2].op, ins[at + 2].d as usize) {
                                            (Op::VEnv, _) => Some(&f.env),
                                            (_, depth) => f.env.parent.as_ref().and_then(|e| e.parent_at(depth)),
                                        };
                                        let Some(env) = env else { stop!(Step::Throw(self.error("no scope to store into"))) };
                                        let mut call = self.start_call(&f, &ins[at]);
                                        call.set_fn(global(&ins[at + 1]));
                                        call.add(Value::Env(env.clone()));
                                        call.add(Value::Int(ins[at + 3].a as i64));
                                        call.add(global(&ins[at + 4]));
                                        call.add(val);
                                        break 'invoke call;
                                    }
                                }
                            }
                            Op::Member => {
                                let c = &ins[i.b as usize];
                                let Some(Value::Str(name)) = module.data.get(a) else {
                                    unreachable!("a Member without a name")
                                };
                                let target = take(&mut v).first();
                                match self.resolve(&target, name) {
                                    Some(m) => {
                                        let next = i.c as usize;
                                        if i.n == MEMBER_INDEX {
                                            if let Some(e) = self.quick_index(&f, &m, &target, &ins[pc], &ins[next]) {
                                                pc = next;
                                                break 'value e;
                                            }
                                        }
                                        if c.a == 0
                                            && !self.under_goto(&f, &ins[next])
                                            && self.is_field(&target, &m)
                                            && self.tick_quick()
                                        {
                                            pc = next;
                                            break 'value m;
                                        }
                                        let mut call = self.start_call(&f, c);
                                        let args = call.args_mut();
                                        args.target = Some(target);
                                        args.method = Some(name.clone());
                                        call.set_fn(m);
                                        pc = self.plain_args(&mut f, &mut call, ins, pc);
                                        if ins[pc].op == Op::Invoke {
                                            pc += 1;
                                            break 'invoke call;
                                        }
                                        f.calls.push(call);
                                        continue 'run;
                                    }
                                    None if c.n & CALL_SAFE != 0 => {
                                        pc = skip_missing(&mut f, ins, i.c as usize);
                                        Value::Null
                                    }
                                    None => {
                                        f.pc = pc;
                                        stop!(self.no_member(&target, name));
                                    }
                                }
                            }
                            Op::Invoke => break 'invoke f.calls.pop().expect("invoke without call"),
                            Op::InvokeC => {
                                pc = i.b as usize;
                                break 'invoke f.calls.pop().expect("invoke without call");
                            }
                            Op::Cerr => Value::Null,

                            // ---- values ----
                            Op::True => Value::Bool(true),
                            Op::False => Value::Bool(false),
                            Op::Null => Value::Null,
                            Op::Undef => Value::Undef(Undef::new(None).step(f.id, &f.code, f.pc, false)),
                            Op::Int => self.simple_value(&f, i, Op::Int as u8),
                            Op::Module => self.simple_value(&f, i, Op::Module as u8),
                            Op::Local => self.simple_value(&f, i, Op::Local as u8),
                            Op::Arg => self.simple_value(&f, i, Op::Arg as u8),
                            Op::Env => self.simple_value(&f, i, Op::Env as u8),
                            Op::EVGet => self.simple_value(&f, i, Op::EVGet as u8),
                            Op::EnvArg => self.simple_value(&f, i, Op::EnvArg as u8),
                            Op::Global => {
                                let g = module.linked.borrow()[a].clone();
                                if let Value::Unknown = g {
                                    f.pc = pc;
                                    stop!(self.unknown_global(&f, a));
                                }
                                g
                            }
                            Op::Args => Value::Args(f.args().clone()),
                            Op::EnvArgs => {
                                let env = f.env.parent.as_deref().and_then(|e| e.parent_ref(d));
                                env.and_then(|p| p.args.clone()).map_or(Value::Null, Value::Args)
                            }
                            Op::This => match &f.args().target {
                                Some(t) => t.clone(),
                                None => this_of(f.env.parent.as_deref()),
                            },
                            Op::EnvThis => this_of(f.env.parent.as_deref().and_then(|e| e.parent_ref(d))),
                            Op::System => Value::Object(crate::natives::core::env_local_object(self, &f.env)),
                            Op::Bind => match module.data.get(a) {
                                Some(Value::Code(c)) => {
                                    Value::Closure(gc(Closure { code: c.clone(), env: Some(f.env.clone()) }))
                                }
                                _ => stop!(Step::Throw(self.error("OP_BIND requires code"))),
                            },
                            // (_opassign finds the env that has the var)
                            Op::VEnv => Value::Env(f.env.clone()),
                            Op::EVEnv => {
                                let Some(parent) = f.env.parent.as_ref().and_then(|e| e.parent_at(d)) else {
                                    stop!(Step::Throw(self.error("no scope to store into")));
                                };
                                Value::Env(parent.clone())
                            }

                            // ---- stores: v stays the value, unless nothing reads it (LAST_USE) ----
                            Op::Store if i.n == LAST_USE && self.trace.is_none() => {
                                f.env.set(a, take(&mut v).first());
                                continue 'run;
                            }
                            Op::Store => {
                                f.env.set(a, v.clone().first());
                                take(&mut v)
                            }
                            Op::RStore => {
                                f.env.set(a, v.result(i.b as usize));
                                take(&mut v)
                            }
                            Op::VStore | Op::VRStore => {
                                let val = v.result(i.b as usize);
                                if let Some(target) = f.env.var_target_link(a) {
                                    f.pc = pc;
                                    match self.store_linked(target, val, take(&mut v)) {
                                        Ok(v) => break 'value v,
                                        Err(step) => stop!(step),
                                    }
                                }
                                let env = &f.env;
                                if self.locked_by_other(env) {
                                    f.pc = pc;
                                    stop!(self.store_waits(env, a, val, v));
                                }
                                if let Some(e) = self.record_env(env) {
                                    return (f, Step::Throw(e));
                                }
                                env.set(a, val);
                                take(&mut v)
                            }
                            Op::EVStore | Op::EVRStore => {
                                let val = v.result(i.b as usize);
                                let Some(parent) = f.env.parent.as_ref().and_then(|e| e.parent_at(d)) else {
                                    stop!(Step::Throw(self.error("no scope to store into")));
                                };
                                if val.is_undef() {
                                    if let Err(e) = self.undefined_to_outer_var(parent) {
                                        return (f, Step::Throw(e));
                                    }
                                }
                                if let Some(target) = parent.var_target_link(a) {
                                    f.pc = pc;
                                    match self.store_linked(target, val, take(&mut v)) {
                                        Ok(v) => break 'value v,
                                        Err(step) => stop!(step),
                                    }
                                }
                                let env = parent;
                                if self.locked_by_other(env) {
                                    f.pc = pc;
                                    stop!(self.store_waits(env, a, val, v));
                                }
                                if let Some(e) = self.record_env(env) {
                                    return (f, Step::Throw(e));
                                }
                                env.set(a, val);
                                take(&mut v)
                            }
                        };
                        break 'value value;
                    };

                    // ---- make the call ----
                    f.pc = pc;
                    let under_goto = self.under_goto(&f, &ins[pc]);
                    match &call.fn_ {
                        // (a goto makes the call after unwinding)
                        _ if under_goto => {}
                        // a function of hotel is the frame to run now, when invoke would only push it
                        Value::Closure(_) => {
                            let enters = self.enters(call.target.as_ref()).filter(|_| self.may_enter(&f) && self.tick_quick());
                            if let Some(locks) = enters {
                                self.enter_call(&mut f, call, locks);
                                input = Value::Null;
                                continue 'frame;
                            }
                        }
                        // the same for the constructor of a class (that nothing else holds the new object
                        // of), after the call of the class
                        Value::UClass(c)
                            if call.target.is_none()
                                && self.scheduler.is_none()
                                && matches!(c.constructor, Value::Closure(_))
                                && self.may_enter(&f)
                                && self.tick_quick_n(2) =>
                        {
                            let c = c.clone();
                            let call = crate::natives::classes::construct(&c, call);
                            self.enter_call(&mut f, call, c.mutable);
                            input = Value::Null;
                            continue 'frame;
                        }
                        // operators and natives done here, without a call
                        Value::Native(n) => {
                            let (op, leaf, inplace) = (n.op.get(), n.leaf.get(), n.inplace.get());
                            if op == OP_IS_LOOP && call.nnamed <= 1 && self.tick_quick() {
                                let native = n.f;
                                match catch_native(|| native(self, &call)) {
                                    Ok(Flow::Push(l)) => {
                                        self.recycle(call);
                                        self.stack.push(Frame::Code(f));
                                        self.stack.push(Frame::Native(l));
                                        if let Round::Run(next) = self.next_round(None, &Value::Null, base) {
                                            f = next;
                                            input = Value::Null;
                                            continue 'frame;
                                        }
                                        let Some(Frame::Native(l)) = self.stack.pop() else { unreachable!() };
                                        let Some(Frame::Code(f)) = self.stack.pop() else { unreachable!() };
                                        return (f, Step::Push(l));
                                    }
                                    Ok(_) => self.untick(),
                                    Err(detail) => {
                                        let name = n.name.clone();
                                        self.recycle(call);
                                        return (f, Step::Throw(self.native_panic_error(name.as_str(), detail)));
                                    }
                                }
                            } else if op == OP_IS_OPASSIGN {
                                match self.quick_opassign(&call) {
                                    Some(Ok(r)) => {
                                        // the frame still holds the env: no possible cycle root
                                        let data = &mut Gc::get_mut_acyclic(&mut call).expect("Args is shared").data;
                                        if let Value::Env(e) = take(&mut data[0]) {
                                            Gc::drop_untrapped(e);
                                        }
                                        self.recycle(call);
                                        break 'value r;
                                    }
                                    Some(Err(e)) => return (f, Step::Throw(e)),
                                    None => {}
                                }
                            } else if op != 0 && call.names.is_none() && call.data.len() == 2 {
                                if let Some(r) = fast_op(op, &call.data[0], &call.data[1]).filter(|_| self.tick_quick()) {
                                    self.recycle(call);
                                    break 'value r;
                                }
                            }
                            if let (Some(inplace), true) = (inplace, flags & CALL_METHOD != 0) {
                                match self.quick_inplace(&f, &ins[pc], inplace, call) {
                                    Ok(r) => break 'value r,
                                    Err(Ok(c)) => call = c,
                                    Err(Err(e)) => return (f, Step::Throw(e)),
                                }
                            }
                            if leaf {
                                break 'value match self.call_leaf(call) {
                                    Ok(Value::Undef(u)) => Value::Undef(u.step(f.id, &f.code, pc, false)),
                                    Ok(v) => v,
                                    Err(step) => return (f, step),
                                };
                            }
                        }
                        Value::Str(_) if flags & CALL_BCALL != 0 => {
                            f.bcall = 1;
                            f.invoke = Some(call.clone());
                            match self.binop_call(&call, true) {
                                Some(c) => return (f, Step::Call(c)),
                                None => match self.bcall_result(&mut f, Value::undef()) {
                                    Ok(v) => break 'value v,
                                    Err(step) => return (f, step),
                                },
                            }
                        }
                        _ => {}
                    }
                    stop!(self.make_call(&f, call, under_goto));
                };

                // ---- a value: a store or guard uses it first, only then is it an argument or the
                // result of a lazy argument ----
                if ins[pc].op.uses_value() {
                    v = got;
                    continue 'run;
                }
                let Some(call) = f.calls.last_mut() else {
                    if f.lazy {
                        f.pc = pc;
                        break 'run got;
                    }
                    v = got;
                    continue 'run;
                };
                let part = got.first();
                match call.at {
                    0 => {
                        call.args_mut().target = Some(part);
                        call.at = 1;
                        continue 'run;
                    }
                    1 => {
                        // the function, or the name of a method of the target
                        let method = match (&call.args.target, &part) {
                            (Some(target), Value::Str(name)) => {
                                let name = name.intern();
                                Some((self.resolve(target, &name), name))
                            }
                            _ => None,
                        };
                        match method {
                            None => call.set_fn(part),
                            Some((Some(m), name)) => {
                                call.args_mut().method = Some(name);
                                call.set_fn(m);
                            }
                            Some((None, name)) if call.flags & CALL_SAFE == 0 => {
                                f.pc = pc;
                                let target = call.args.target.clone().unwrap();
                                stop!(self.no_member(&target, &name));
                            }
                            Some((None, _)) => {
                                f.calls.pop();
                                pc = skip_invokes(ins, pc, 1);
                                pc = skip_missing(&mut f, ins, pc);
                                ready = true; // with v, that is null
                                continue 'run;
                            }
                        }
                    }
                    _ => {
                        // an undefined argument is an error unless the function takes it
                        if part.is_undef() && !self.call_takes_undefined(call) {
                            f.pc = pc;
                            stop!(self.undefined_argument(call, &part));
                        }
                        call.add(part);
                    }
                }
                if call.flags & ENTRY_LAZY != 0 {
                    pc = add_lazy(self, call, &f.env, ins, pc);
                }
            };

            // the frame is done: on with the one that called it, when that is code too, or a loop
            if self.stack.len() <= base {
                return (f, Step::Done(result));
            }
            if let Some(Frame::Native(_)) = self.stack.last() {
                match self.next_round(Some(&mut f), &result, base) {
                    Round::Run(next) => self.free_frame_now(std::mem::replace(&mut f, next)),
                    Round::Again => {}
                    Round::Ask => {
                        self.clear_frame(&mut f);
                        if let Some(step) = self.resume_native(&mut f, result) {
                            return (f, step);
                        }
                    }
                    Round::Over => unreachable!("next_round gives what runs then"),
                }
                input = Value::Null;
                continue 'frame;
            }
            let Some(Frame::Code(caller)) = self.stack.pop() else { unreachable!() };
            self.free_frame_now(std::mem::replace(&mut f, caller));
            input = result;
        }
    }

    /// add the arguments at pc that follow the function of call: those it takes lazily, or those that
    /// are only a value to read or an operator on Ints; the pc after them
    #[inline(always)]
    fn plain_args(&mut self, f: &mut CodeFrame, call: &mut CallEntry, ins: &[Instr], mut pc: usize) -> usize {
        if call.flags & ENTRY_LAZY != 0 {
            return add_lazy(self, call, &f.env, ins, pc);
        }
        while ins[pc].n & PLAIN_ARG != 0 {
            f.pc = pc;
            if ins[pc].op == Op::Oper {
                let Some(v) = self.quick_oper(f, ins, pc) else { break };
                call.add(v);
                pc = ins[pc].b as usize;
            } else {
                let v = self.simple_value(f, &ins[pc], ins[pc].op as u8);
                if v.is_undef() {
                    break; // it may be an error
                }
                call.add(v);
                pc += 1;
            }
        }
        pc
    }

    /// what the op before next gives is an argument of a goto (not the target of a method)
    #[inline]
    fn under_goto(&self, f: &CodeFrame, next: &Instr) -> bool {
        !next.op.takes_part() && f.calls.last().is_some_and(|c| c.flags & ENTRY_GOTO != 0)
    }

    /// the call of an operator method of a value, for the legacy BCALL
    fn binop_call(&self, call: &Gc<Args>, lhs: bool) -> Option<Gc<Args>> {
        let name = call.fn_.as_sym()?;
        let target = if lhs { call.arg(0) } else { call.arg(1) };
        let fn_ = self.resolve(&target, &name)?;
        let names = Value::list(vec![Value::Null, Value::Str(self.syms.lhs.clone()), Value::Str(self.syms.rhs.clone())]);
        let Value::List(names) = names else { unreachable!() };
        let mut a = Args::with_names(fn_, vec![call.arg(if lhs { 1 } else { 0 }), call.arg(0), call.arg(1)], Some(names));
        a.target = Some(target);
        a.method = Some(name);
        Some(gc(a))
    }

    /// another task holds the lock of env: it is in an op-assign on a var of env (natives/core.rs)
    #[inline(always)]
    fn locked_by_other(&self, env: &Gc<Env>) -> bool {
        !env.lock.is_free() && self.held_by_other(env)
    }
    #[cold]
    #[inline(never)]
    fn held_by_other(&self, env: &Gc<Env>) -> bool {
        !env.lock.owned_by(&self.task)
    }

    /// a store to a var of env that another task holds the lock of: _envstore waits for it, stores,
    /// and gives back v, the value the code frame goes on with after the store op
    #[cold]
    #[inline(never)]
    fn store_waits(&mut self, env: &Gc<Env>, at: usize, val: Value, v: Value) -> Step {
        let f = Value::Native(self.envstore_native.clone().expect("_envstore"));
        Step::Call(gc(Args::new(f, vec![Value::Env(env.clone()), Value::Int(at as i64), val, v])))
    }

    /// a store of val to a var of a frame before this one (see Link), v is what the store op gives
    #[cold]
    #[inline(never)]
    fn store_linked(&mut self, (env, at): (Gc<Env>, usize), val: Value, v: Value) -> Result<Value, Step> {
        if self.locked_by_other(&env) {
            return Err(self.store_waits(&env, at, val, v));
        }
        if let Some(e) = self.record_env(&env) {
            return Err(Step::Throw(e));
        }
        env.set(at, val);
        Ok(v)
    }

    /// store v in var at of env (that holds it: see Env::var_target), as OP_EVSTORE does
    pub fn store_var(&mut self, env: &Gc<Env>, at: usize, v: Value) -> Result<(), Value> {
        if v.is_undef() {
            self.undefined_to_outer_var(env)?;
        }
        if let Some(e) = self.record_env(env) {
            return Err(e);
        }
        env.set(at, v);
        Ok(())
    }

    /// a block may store an undefined in a var of the function it is part of, while it runs
    fn undefined_to_outer_var(&mut self, env: &Gc<Env>) -> Result<(), Value> {
        let running = self.stack.iter().any(|fr| fr.as_code().is_some_and(|c| !c.lazy && Gc::ptr_eq(&c.env, env)));
        if !running {
            return Err(self.undefined_error("cannot store undefined in a var of a function that is not running", &Value::undef()));
        }
        Ok(())
    }

    /// the value of parameter `at` of a call to code
    pub fn arg_value(&self, call: &Args, at: usize) -> Value {
        if let Some(v) = quick_arg(call, at) {
            return v.clone();
        }
        let Some(code) = call.code() else { return Value::Null };
        let Some(spec) = code.args.get(at) else { return Value::Null };
        if spec.this {
            return call.target.clone().unwrap_or_else(Value::undef);
        }
        let mut pos = at;
        if let Some(names) = &call.names {
            if let Some(name) = &spec.name {
                if let Some(v) = call.get_named(name) {
                    return v.clone();
                }
            }
            // how many unnamed parameters before this one
            let mut skipped = 0;
            for before in &code.args[..at] {
                let given = before.name.as_ref().is_some_and(|n| names.items.iter().any(|x| matches!(x, Value::Str(s) if s.ptr_eq(n))));
                if !given {
                    skipped += 1;
                }
            }
            pos = skipped;
        }
        if let Some(v) = call.get(pos) {
            return v.clone();
        }
        if spec.undef {
            return Value::undef();
        }
        if spec.lazy {
            return Value::LazyData(gc(spec.default.clone().unwrap_or(Value::Null)));
        }
        match &spec.default {
            Some(d) => d.clone(),
            None => Value::undef_cause(Cause::Argument(match &spec.name {
                Some(name) => Value::Str(name.clone()),
                None => Value::str("?"),
            })),
        }
    }

    fn suggest_name(&self, f: &CodeFrame, name: &Sym) -> String {
        // names hotel had before
        let now = match name.as_str() {
            "Array" => "a MutableList now, make one with List.mutable",
            "HashMap" => "a MutableMap now, make one with Map.mutable",
            "Bin" => "Bytes now",
            "isArray" => "isMutableList now",
            "isHashMap" => "isMutableMap now",
            "isBin" => "isBytes now",
            "sleep" | "wait" => "Task.sleep(seconds) now",
            _ => "",
        };
        if !now.is_empty() {
            return format!("; it is {}", now);
        }
        let mut s = crate::preview::Suggest::new(name.as_str());
        let mut env = Some(f.env.clone());
        while let Some(e) = env {
            for (n, _) in e.scope() {
                s.add_value(&n);
            }
            if let Some(a) = &e.args {
                if let Some(code) = a.code() {
                    for spec in code.args.iter() {
                        if let Some(n) = &spec.name {
                            s.add(n.as_str());
                        }
                    }
                }
            }
            env = e.parent.clone();
        }
        let m = f.module();
        let linked = m.linked.borrow();
        for (i, n) in m.links.iter().enumerate() {
            if !matches!(linked[i], Value::Unknown) {
                s.add(n.as_str());
            }
        }
        for k in self.globals.keys() {
            s.add(k.as_str());
        }
        s.text()
    }

    // ---- output ----

    pub fn write_out(&mut self, s: &str) {
        self.out.extend_from_slice(s.as_bytes());
        if self.out.len() > 4096 {
            self.flush();
        }
    }
    pub fn flush(&mut self) {
        // in the browser the host takes the output (take_output): there is no stdout
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = crate::native_host::write_stdout(&self.out);
            self.out.clear();
        }
    }
}

pub fn downcast_opaque<T: Opaque>(o: &AnyOpaque) -> Option<Gc<T>> {
    o.downcast()
}

/// the parameter (index into argspec) argument `arg` of a call with these names goes to
pub fn arg_spec_for(code: &Code, names: Option<&Gc<List>>, arg: usize) -> Option<usize> {
    let mut arg = arg;
    if let Some(names) = names {
        match names.items.get(arg) {
            Some(Value::Str(name)) => {
                return code.args.iter().position(|a| a.name.as_ref().is_some_and(|n| n.ptr_eq(name)));
            }
            _ => {
                let mut unnamed = names.items[..arg.min(names.items.len())].iter().filter(|v| !v.is_str()).count();
                let in_call = |i: usize| -> bool {
                    match code.args.get(i).and_then(|a| a.name.as_ref()) {
                        Some(n) => names.items.iter().any(|x| matches!(x, Value::Str(s) if s.ptr_eq(n))),
                        None => false,
                    }
                };
                let mut i = 0;
                loop {
                    if !in_call(i) {
                        if unnamed == 0 {
                            break;
                        }
                        unnamed -= 1;
                    }
                    i += 1;
                    if i > code.args.len() + names.items.len() + 1 {
                        return None;
                    }
                }
                arg = i;
            }
        }
    }
    if arg < code.args.len() {
        Some(arg)
    } else {
        None
    }
}

/// resolve a name in an object, then its class chain, then a `_get` getter (objectResolve)
pub fn object_resolve(object: &Gc<Object>, name: &Sym, syms: &Syms) -> Option<Value> {
    if let Some(v) = object.get(name) {
        return Some(v);
    }
    let class_of = |o: &Object| match o.get(&syms.class) {
        Some(Value::Object(c)) => Some(c),
        _ => None,
    };
    let mut cls = class_of(object);
    while let Some(c) = cls {
        if let Some(v) = c.get(name) {
            return Some(v);
        }
        cls = class_of(&c);
    }
    let mut cls = Some(object.clone());
    while let Some(c) = cls {
        if let Some(v) = c.get(&syms.get) {
            return Some(v);
        }
        cls = class_of(&c);
    }
    None
}

/// resolve a method in a class and its supers; mixins first (classResolve)
pub fn class_resolve(cls: &Gc<Class>, name: &Sym) -> Option<Value> {
    if name.as_str() == "class" {
        return Some(Value::Class(cls.clone()));
    }
    let mut c = Some(cls);
    while let Some(k) = c {
        for m in k.mixins.borrow().iter() {
            match m {
                Value::Class(mc) => {
                    if let Some(v) = class_resolve(mc, name) {
                        return Some(v);
                    }
                }
                Value::Object(o) => {
                    if let Some(v) = o.get(name) {
                        return Some(v);
                    }
                }
                _ => {}
            }
        }
        if let Some(v) = k.methods.borrow().get(name) {
            return Some(v);
        }
        c = k.superclass.as_ref();
    }
    None
}

/// the env and slot op i stores into, if it is a plain store and the slot holds target
fn store_slot(f: &CodeFrame, i: &Instr, target: Option<&Value>) -> Option<(Gc<Env>, usize)> {
    let target = target?;
    let at = i.a as usize;
    let (env, at) = match i.op {
        Op::Store => (f.env.clone(), at),
        Op::VStore => f.env.var_target(at),
        Op::EVStore => f.env.parent.as_ref()?.parent_at(i.d as usize)?.var_target(at),
        _ => return None,
    };
    let holds = matches!(env.data.borrow().get(at), Some(Some(v)) if v.same(target));
    if holds {
        Some((env, at))
    } else {
        None
    }
}

/// the value in slot at of env, null when it has none yet
#[inline(always)]
fn env_value(env: &Env, at: usize) -> Value {
    if let Some(Some(v)) = env.data.borrow().get(at) {
        return v.clone();
    }
    env.get_var(at).unwrap_or(Value::Null)
}

/// the right operand of an Oper, its left one is at left
#[inline(always)]
fn right_operand(ins: &[Instr], left: usize) -> usize {
    match ins[left].op {
        Op::Oper => ins[left].b as usize,
        _ => left + 1,
    }
}

/// parameter at of a call, when it is given and needs no looking up (see Vm::arg_value)
#[inline(always)]
fn quick_arg(args: &Args, at: usize) -> Option<&Value> {
    let Value::Closure(c) = &args.fn_ else { return None };
    match c.code.args.get(at) {
        Some(spec) if !spec.this && args.names.is_none() => args.data.get(at),
        _ => None,
    }
}

/// add the arguments at pc that the function of call takes lazily; the pc after them
#[inline(never)]
fn add_lazy(vm: &Vm, call: &mut CallEntry, env: &Gc<Env>, ins: &[Instr], mut pc: usize) -> usize {
    while vm.call_is_lazy(call) {
        call.add(Value::Lazy(gc(Lazy { env: env.clone(), pc })));
        pc = ins[pc].c as usize;
    }
    pc
}

/// the `this` of the nearest scope from env up that has one
fn this_of(mut env: Option<&Env>) -> Value {
    while let Some(e) = env {
        if let Some(t) = e.args.as_ref().and_then(|a| a.target.clone()) {
            return t;
        }
        env = e.parent.as_deref();
    }
    Value::Null
}

/// `o?name` that does not exist has no value: skip the calls it is the target of
#[cold]
#[inline(never)]
fn skip_missing(f: &mut CodeFrame, ins: &[Instr], mut pc: usize) -> usize {
    loop {
        if ins[pc].op == Op::Member {
            pc = ins[pc].c as usize;
        } else if f.calls.last().is_some_and(|c| c.at == 0) {
            f.calls.pop();
            pc = skip_invokes(ins, pc, 1);
        } else {
            return pc;
        }
    }
}

/// past the invoke that ends the `depth` innermost calls open at pc
fn skip_invokes(ins: &[Instr], mut pc: usize, mut depth: usize) -> usize {
    while depth > 0 {
        match ins[pc].op {
            op if op.is_invoke() => depth -= 1,
            op if op.is_call() => depth += 1,
            _ => {}
        }
        pc += 1;
    }
    pc
}

/// the StackTrace of frames, from the top code frame, skipping `skip` code frames
pub fn stack_trace_of(stack: &[Frame], skip: usize, task: Value) -> Gc<StackTrace> {
    let mut skip = skip;
    let mut start = None;
    for (i, f) in stack.iter().enumerate().rev() {
            if let Frame::Code(_) = f {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                start = Some(i);
                break;
            }
        }
        let mut entries = vec![];
        if let Some(start) = start {
            let frames: Vec<&Frame> =
                stack[..=start].iter().rev().filter(|f| !matches!(f, Frame::Native(n) if n.hidden())).collect();
            let size = frames.len();
            let omit = size > STACKTRACE_HEAD + STACKTRACE_TAIL + 1;
            for (n, f) in frames.iter().enumerate() {
                if omit && n >= STACKTRACE_HEAD && n < size - STACKTRACE_TAIL {
                    if n == STACKTRACE_HEAD {
                        entries.push(TraceEntry::Omitted(size - STACKTRACE_HEAD - STACKTRACE_TAIL));
                    }
                    continue;
                }
                entries.push(match f {
                    Frame::Code(c) => TraceEntry::Code {
                        code: c.code.clone(),
                        env: c.env.clone(),
                        args: c.args().clone(),
                        pc: c.pc,
                        lazy: c.lazy,
                    },
                    Frame::Native(n) => TraceEntry::Native(n.name().to_string()),
                });
            }
        }
        gc(StackTrace::new(entries, task))
}

// ---- what the collector sees (heap.rs) ----

/// the values a frame of a task that does not run holds
pub fn trace_frame(f: &Frame, t: &mut crate::heap::Tracer) {
    match f {
        Frame::Code(c) => {
            t.gc(&c.code);
            t.gc(&c.env);
            t.values(c.handler.iter());
            for e in &c.calls {
                t.gc(&e.args);
            }
            t.opt(&c.invoke);
            t.values(c.unlock.iter());
        }
        Frame::Native(n) => n.trace(t),
    }
}

/// natives, the built-in classes and kinds: the VM keeps them for good
impl crate::heap::Trace for Native {
    const MAY_CYCLE: bool = false;
}
impl crate::heap::Trace for Class {
    const MAY_CYCLE: bool = false;
}
impl crate::heap::Trace for Kind {
    const MAY_CYCLE: bool = false;
}

impl crate::heap::Trace for StackTrace {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        for e in &self.entries {
            if let TraceEntry::Code { code, env, args, .. } = e {
                t.gc(code);
                t.gc(env);
                t.gc(args);
            }
        }
        t.value(&self.task);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod panic_tests {
    use super::*;
    use crate::code::load_module;

    const INIT: &[u8] = include_bytes!("boot/init.tlb");
    const COMPILER: &[u8] = include_bytes!("boot/compiler.tlb");

    struct PanickingFrame;
    impl NativeFrame for PanickingFrame {
        fn name(&self) -> &str {
            "_test_frame_panic"
        }
        fn resume(&mut self, _vm: &mut Vm, _value: Value) -> Step {
            panic!("boom from native frame");
        }
        fn trace(&self, _t: &mut crate::heap::Tracer) {}
    }

    fn run_script_with_panicking_natives(script: &str) -> Result<bool, Value> {
        use std::sync::atomic::{AtomicBool, Ordering};
        static REACHED_END: AtomicBool = AtomicBool::new(false);
        REACHED_END.store(false, Ordering::SeqCst);

        let init = load_module(INIT, Str::new("<init>")).expect("load init");
        let mut vm = Vm::new();
        vm.host.env.insert("TL_MODULE_PATH".into(), concat!(env!("CARGO_MANIFEST_DIR"), "/modules").into());
        vm.global("system", crate::natives::io::system_object(None, ""));
        vm.init_module = Some(init.clone());
        vm.compiler = Some(COMPILER.to_vec().into());
        vm.native("_test_panic", |_, _| panic!("boom from native"));
        let leaf = Vm::native_fn("_test_leaf_panic", |_, _| panic!("boom from leaf native"));
        leaf.leaf.set(true);
        vm.global("_test_leaf_panic", Value::Native(leaf));
        vm.native("_test_frame_panic", |_, _| Flow::Push(Box::new(PanickingFrame)));
        vm.native("_test_done", |_, _| {
            REACHED_END.store(true, Ordering::SeqCst);
            Value::Null.into()
        });
        vm.link(&init);
        let tmp = std::env::temp_dir().join(format!("hotel_panic_test_{}.tl", std::process::id()));
        std::fs::write(&tmp, script).expect("write temp script");
        let args = gc(Args::new(Value::Null, vec![Value::string(tmp.to_string_lossy().into_owned())]));
        let res = vm.run_module(&init, args);
        let _ = std::fs::remove_file(&tmp);
        res?;
        if let Some(code) = vm.exit_code {
            if code != 0 {
                return Err(Value::string(format!("script exited with status {}", code)));
            }
        }
        Ok(REACHED_END.load(Ordering::SeqCst))
    }

    #[test]
    fn native_panics_become_catchable_hotel_errors_and_preserve_other_tasks_and_locks() {
        let res = run_script_with_panicking_natives(
            r#"
# 1. Catch panics from normal native, leaf native, and NativeFrame
m1 = (catch: e -> return e.msg
    _test_panic()
    "not-caught")
assert m1.find("internal error in _test_panic") and m1.find("boom from native"), m1

m2 = (catch: e -> return e.msg
    _test_leaf_panic()
    "not-caught")
assert m2.find("internal error in _test_leaf_panic") and m2.find("boom from leaf native"), m2

m3 = (catch: e -> return e.msg
    _test_frame_panic()
    "not-caught")
assert m3.find("internal error in _test_frame_panic") and m3.find("boom from native frame"), m3

# 2. Uncaught native panic in one Task fails only that task while sibling tasks survive
t_bad = !(_test_panic())
t_ok = !(Task.yield; 21 * 2)
assert t_ok.value == 42
task_err = (catch: e -> return e.msg
    t_bad.value
    "no-error")
assert task_err.find("internal error in _test_panic") and task_err.find("boom from native"), task_err

# 3. Native panic inside a locked mutable class method releases the lock cleanly
mutable class Box():
    var n = 0
    crash = ->
        n += 1
        _test_panic()
    read = -> n

b = Box()
assert try(b.crash(), "caught") == "caught"
t_after = !(b.read())
assert t_after.value == 1

_test_done()
"#,
        );
        assert_eq!(res.expect("script should succeed"), true, "script did not reach _test_done()");
    }

    #[test]
    fn uncaught_panic_report_contains_version_location_and_backtrace() {
        let report = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let report_clone = report.clone();
        let me = std::thread::current().id();
        let prev = std::sync::Arc::new(std::panic::take_hook());
        let prev_clone = prev.clone();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().id() == me {
                *report_clone.lock().unwrap() = format_panic_report("0.3.3-test", info);
            } else {
                prev_clone(info);
            }
        }));
        let _ = std::panic::catch_unwind(|| panic!("unhandled vm bug"));
        let prev_restore = prev.clone();
        std::panic::set_hook(Box::new(move |info| prev_restore(info)));
        let text = report.lock().unwrap().clone();
        assert!(text.contains("hotel internal error (please report this bug):"), "{}", text);
        assert!(text.contains("version: 0.3.3-test"), "{}", text);
        assert!(text.contains("message: unhandled vm bug"), "{}", text);
        assert!(text.contains("at:"), "{}", text);
        assert!(text.contains("backtrace:"), "{}", text);
    }
}
