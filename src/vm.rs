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

use crate::args::Args;
use crate::code::*;
use crate::collections::{List, Object};
use crate::env::Env;
use crate::heap::{gc, Gc};
use crate::number::NumCtx;
use crate::undefined::Undef;
use crate::value::{Str, Sym, Value};

// ---- natives, classes and other kinds of values ----

pub type NativeFn = fn(&mut Vm, &Gc<Args>) -> Flow;

pub struct Native {
    pub name: Sym,
    pub f: NativeFn,
    pub lazy: Cell<u32>,  // bit n: positional argument n is passed lazily
    pub undef: Cell<u32>, // bit n: positional argument n may be undefined
    pub op: Cell<u8>,     // an operator the interpreter does itself for two Ints (see fast_op)
    /// for a method of an immutable value: the same operation done on the target itself, when it
    /// is the only reference to it; None when it cannot, and then `f` makes a new value
    pub inplace: Cell<Option<InPlaceFn>>,
}

/// an operation on an immutable value that changes it in place when nothing else refers to it:
/// gets the Args of a call that nothing else refers to; gives the result, the target changed, or
/// None to leave it to the native (which then makes a new value, as it always may)
pub type InPlaceFn = fn(&mut Vm, &mut Args) -> Option<Value>;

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

/// the result of operator op for two Ints, exactly as its native gives it; None when the native
/// has to do it (an overflow to a bignum, a modulo by zero)
#[inline]
fn fast_op(op: u8, l: &Value, r: &Value) -> Option<Value> {
    let (Value::Int(a), Value::Int(b)) = (l, r) else { return None };
    let (a, b) = (*a, *b);
    Some(match op {
        FAST_ADD => Value::Int(a.checked_add(b)?),
        FAST_SUB => Value::Int(a.checked_sub(b)?),
        FAST_MUL => Value::Int(a.checked_mul(b)?),
        FAST_MOD => {
            if b == 0 {
                return None;
            }
            let m = a.checked_rem(b)?;
            Value::Int(if m != 0 && (m < 0) != (b < 0) { m + b } else { m })
        }
        FAST_EQ => Value::Bool(a == b),
        FAST_NEQ => Value::Bool(a != b),
        FAST_LT => Value::Bool(a < b),
        FAST_LTE => Value::Bool(a <= b),
        FAST_GT => Value::Bool(a > b),
        FAST_GTE => Value::Bool(a >= b),
        _ => return None,
    })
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
    fn as_any(&self) -> &dyn Any;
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

pub fn opaque<T: 'static>(v: &Value) -> Option<&T> {
    match v {
        Value::Opaque(o) => o.as_any().downcast_ref::<T>(),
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
    /// the values it holds, for the cycle collector (heap.rs): one left out only leaks
    fn trace(&self, _t: &mut crate::heap::Tracer) {}
    /// left out of stack traces (a frame the VM adds, not a call)
    fn hidden(&self) -> bool {
        false
    }
}

// ---- frames ----

pub struct CallEntry {
    pub fn_: Value,
    pub target: Option<Value>,
    pub method: Option<Sym>,
    pub names: Option<Gc<List>>,
    pub data: Vec<Value>,
    pub at: usize, // the next part: 0 target, 1 function, 2.. the arguments
    pub size: usize, // how many arguments
    pub maybe_lazy: bool, // the function may take lazy arguments
    pub is_method: bool,
    pub setter: bool,
    pub safe: bool,
    pub ccall: bool,
    pub bcall: bool,
}

impl CallEntry {
    fn set_fn(&mut self, f: Value) {
        self.maybe_lazy = match &f {
            Value::Native(n) => n.lazy.get() != 0,
            Value::Closure(c) => c.code.has_lazy,
            _ => false,
        };
        self.fn_ = f;
    }
    fn add(&mut self, v: Value) {
        match self.at {
            0 => self.target = Some(v),
            1 => self.set_fn(v),
            _ => self.data.push(v),
        }
        self.at += 1;
    }
    fn skip_target(&mut self) {
        self.at = 1;
    }
    fn build(self) -> Args {
        let nnamed = self.names.as_ref().map_or(0, |n| n.items.iter().filter(|v| v.is_str()).count());
        Args {
            fn_: self.fn_,
            target: if self.is_method { self.target } else { None },
            method: self.method,
            names: self.names,
            data: self.data,
            nnamed,
            setter: self.setter,
        }
    }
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
    #[inline]
    pub fn module(&self) -> &Gc<Module> {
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

impl Opaque for StackTrace {
    fn kind_name(&self) -> &'static str {
        "StackTrace"
    }
    fn as_any(&self) -> &dyn Any {
        self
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
    /// a traced run recorded the error being thrown (see trace.rs unwind)
    pub error_traced: bool,
    /// the epoch of the random state (see journal.rs)
    pub rng_epoch: i64,
    /// the task locals (Task.locals): an Object, with cwd its working directory; None until asked
    /// for, then {cwd=host.cwd}
    pub locals: Option<Gc<crate::collections::Object>>,
    /// what calls of code run instead in this task (Task.new(swap)): code, undefined or a String
    pub swap: Option<Gc<Vec<(Gc<Code>, Value)>>>,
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
    pub goto_native: Option<Gc<Native>>,
    /// `_opassign`, that the interpreter does itself for an operator on two Ints
    pub opassign_native: Option<Gc<Native>>,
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
    /// the modules loaded by _Module_new: their code refers to them weakly, and a function of a
    /// module may outlive any value holding it (a garbage collector would keep it); kept until
    /// the cycle collector can do this
    pub modules: Vec<Gc<Module>>,
    /// the compiled compiler (modules/compiler.tlb), for _vm_get_compiler
    pub compiler: Option<Gc<[u8]>>,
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
    args_pool: Vec<Gc<Args>>,   // Args of finished native calls, to use again
    vec_pool: Vec<Vec<Value>>,  // the argument lists of those
    frame_pool: Vec<Box<CodeFrame>>, // finished frames, each with an empty Env and call list
}

pub struct Syms {
    pub class: Sym,
    pub call: Sym,
    pub get: Sym,
    pub set: Sym,
    /// the methods `get` and `set` (x[k] and x[k] = v)
    pub get_m: Sym,
    pub set_m: Sym,
    pub this: Sym,
    pub block: Sym,
    pub lhs: Sym,
    pub rhs: Sym,
    pub msg: Sym,
    pub stack: Sym,
    pub origin: Sym,
    pub methods: Sym,
    pub break_: Sym,
    pub continue_: Sym,
    pub else_: Sym,
}

pub type Delivery = Result<Value, Value>;

const POOL_MAX: usize = 256; // how many Args (and argument lists) to keep for use again
const POOL_VEC_MAX: usize = 16; // the largest argument list to keep

impl Vm {
    pub fn new() -> Vm {
        let s = |n: &str| Str::sym(n);
        let syms = Syms {
            class: s("class"),
            call: s("call"),
            get: s("_get"),
            set: s("_set"),
            get_m: s("get"),
            set_m: s("set"),
            this: s("this"),
            block: s("block"),
            lhs: s("lhs"),
            rhs: s("rhs"),
            msg: s("msg"),
            stack: s("stack"),
            origin: s("origin"),
            methods: s("methods"),
            break_: s("break"),
            continue_: s("continue"),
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
            goto_native: None,
            opassign_native: None,
            envstore_native: None,
            exit_code: None,
            rng: 88172645463325252,
            text_fallback: None,
            print_fallback: None,
            init_module: None,
            main: None,
            modules: vec![],
            compiler: None,
            wall_clock: crate::task::wall_clock,
            entropy: crate::natives::crypto::entropy,
            host: Default::default(),
            out: Vec::with_capacity(8192),
            syms,
            args_pool: Vec::with_capacity(POOL_MAX),
            vec_pool: Vec::with_capacity(POOL_MAX),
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
        gc(Native { name: Str::sym(name), f, lazy: Cell::new(0), undef: Cell::new(0), op: Cell::new(0), inplace: Cell::new(None) })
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
            let o: Gc<dyn Opaque> = stack.into_opaque();
            let stack = Value::Opaque(o);
            let waits = if i == 0 { Some(on.clone()) } else { t.inner.borrow().waits_on.clone() };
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
            if let Some(why) = u.msg() {
                msg = format!("{} (undefined: {})", msg, why);
            }
        }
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
        let is_jump = matches!(&error, Value::Str(s) if s.ptr_eq(&self.syms.break_) || s.ptr_eq(&self.syms.continue_));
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
            Err(()) => Some(self.fail(crate::journal::REFUSED)),
        }
    }

    /// before a var slot of env changes: record env in the journal; Some(error) when refused
    #[inline]
    fn record_env(&mut self, env: &Gc<Env>) -> Option<Value> {
        let j = self.journal.as_ref()?;
        match crate::journal::record(j, env) {
            Ok(()) => None,
            Err(()) => Some(self.error(crate::journal::REFUSED)),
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
            if let Some(i) = self.stack.iter().position(|f| f.as_code().map_or(false, |c| c.id == id)) {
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
        gc(StackTrace { entries, task: Value::Opaque(self.task.clone().into_opaque()) })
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
                    let step = match d {
                        Ok(v) => self.exec(&mut f, v),
                        Err(e) => self.code_error(&mut f, e),
                    };
                    match step {
                        Step::Call(call) => {
                            self.stack.push(Frame::Code(f));
                            self.invoke(call)
                        }
                        Step::Done(v) => {
                            self.free_frame(f);
                            d = Ok(v);
                            continue;
                        }
                        step => self.after(Frame::Code(f), step, unwinding),
                    }
                }
                Frame::Native(mut f) => {
                    let step = match d {
                        Ok(v) => f.resume(self, v),
                        Err(e) => f.error(self, e),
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

    /// an empty argument list for a call of size arguments
    #[inline]
    fn take_vec(&mut self, size: usize) -> Vec<Value> {
        match self.vec_pool.pop() {
            Some(v) => v,
            None => Vec::with_capacity(size.max(4)),
        }
    }

    /// the Args of a call, in an allocation used before when there is one
    #[inline]
    pub fn make_args(&mut self, a: Args) -> Gc<Args> {
        match self.args_pool.pop() {
            Some(mut g) => {
                *Gc::get_mut_acyclic(&mut g).expect("pooled Args is shared") = a;
                g
            }
            None => gc(a),
        }
    }

    /// the Args of a call of f with these arguments (as a native calls a block)
    #[inline]
    pub fn args_for<const N: usize>(&mut self, f: Value, args: [Value; N]) -> Gc<Args> {
        let mut data = Vec::new();
        if N > 0 {
            data = self.take_vec(N);
            data.extend(args);
        }
        match self.args_pool.pop() {
            Some(mut g) => {
                // all but these are as in a new one (see recycle)
                let a = Gc::get_mut_acyclic(&mut g).expect("pooled Args is shared");
                a.fn_ = f;
                a.data = data;
                g
            }
            None => gc(Args::new(f, data)),
        }
    }

    /// a call is done: keep its Args and argument list for another call, unless anything else
    /// holds on to them (a native that kept its args, a Result, ...). The Args kept is as
    /// Args::new(null, []) gives it
    #[inline]
    pub fn recycle(&mut self, mut call: Gc<Args>) {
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
        if a.data.capacity() > 0 {
            let mut data = std::mem::take(&mut a.data);
            data.clear();
            if data.capacity() <= POOL_VEC_MAX && self.vec_pool.len() < POOL_MAX {
                self.vec_pool.push(data);
            }
        }
        self.args_pool.push(call);
    }

    /// a frame for code, one used before when there is one: its env is its own, empty
    #[inline]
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
    fn free_frame(&mut self, mut f: Box<CodeFrame>) {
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
        } else if let Some(e) = Gc::get_mut_acyclic(&mut f.env) {
            let args = e.args.take();
            if let Some(p) = e.parent.take() {
                Gc::drop_untrapped(p); // the function in args holds it too, and is let go of below
            }
            if e.link.get_mut().is_some() {
                *e.link.get_mut() = None;
            }
            if e.run.get_mut().is_some() {
                *e.run.get_mut() = None;
            }
            e.data.get_mut().clear();
            if let Some(a) = args {
                self.recycle(a);
            }
        } else if self.frame_pool.len() < POOL_MAX {
            f.env = Env::blank();
        }
        if self.frame_pool.len() < POOL_MAX && f.calls.capacity() <= POOL_VEC_MAX {
            self.frame_pool.push(f);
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
                Frame::Native(mut n) => n.unwound(self),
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
        f.id = self.new_frame_id();
        f.pc = pc;
        f.lazy = lazy;
        f.depth = depth;
        f.started = false;
        f.stopped = false;
        f.bcall = 0;
        self.stack.push(Frame::Code(f));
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
        let depth = match self.next_depth() {
            Ok(d) => d,
            Err(e) => return Err(e),
        };
        let Value::Closure(closure) = &call.fn_ else { unreachable!("not a function of hotel") };
        let mut f = self.take_frame(&closure.code);
        let e = Gc::get_mut_acyclic(&mut f.env).expect("the Env of a pooled frame is shared");
        e.parent = closure.env.clone();
        e.data.get_mut().resize(closure.code.localnames.items.len(), None);
        e.epoch.set(crate::journal::epoch_now());
        e.args = Some(call);
        self.push_frame(f, 0, false, depth);
        Ok(Value::Null)
    }

    fn push_lazy_frame(&mut self, lazy: &Gc<Lazy>) -> Delivery {
        let args = lazy.env.args.as_ref().expect("lazy without args");
        let Value::Closure(closure) = &args.fn_ else {
            return self.throw(self.error("lazy argument without its function"));
        };
        let depth = self.depth();
        let mut f = self.take_frame(&closure.code);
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
            v => self.kind_of(v).map_or(false, |k| {
                k.klass.borrow().as_ref().map_or(false, |m| m.get(&self.syms.call).is_some())
            }),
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
            match &call.fn_ {
                Value::Closure(_) if call.target.as_ref().map_or(true, |t| crate::task::lock_of(t).is_none()) => {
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
                            if let Some(r) = inplace(self, a) {
                                self.recycle(call);
                                return Ok(r);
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
                    let flow = f(self, &call);
                    match crate::ops::take_unhashable() {
                        None => flow,
                        Some(u) => self.unhashable_error(&u, &flow),
                    }
                }
                Value::Lazy(l) => {
                    let l = l.clone();
                    return self.push_lazy_frame(&l);
                }
                Value::LazyData(d) => return Ok((**d).clone()),
                fn_ => {
                    let fn_ = fn_.clone();
                    // a field already resolved that is not callable: its value
                    // (a class is called, `o.Inner(1)`, but `o.class` is the class)
                    let is_class = call.method.as_ref() == Some(&self.syms.class);
                    if call.target.is_some() && !self.is_callable(&fn_) && (is_class || !matches!(fn_, Value::Class(_))) {
                        // a class in a field (an inner class) called with arguments makes an
                        // object: `grid.Cell(1)`
                        let construct = !is_class && matches!(fn_, Value::UClass(_)) && call.raw_size() > 0;
                        if !construct {
                            return Ok(fn_);
                        }
                    }
                    match &fn_ {
                        Value::UClass(c) => Flow::Call(crate::natives::classes::construct(c, call.clone())),
                        Value::UObject(o) => match crate::natives::classes::resolve(o, &self.syms.call) {
                            Some(f) => Flow::Call(gc(Args::from(&call, f, Some(self.syms.call.clone()), Some(fn_.clone())))),
                            None => self.not_callable(&call, &fn_),
                        },
                        Value::Object(o) => match o.get(&self.syms.call) {
                            Some(field) => {
                                if !self.is_callable(&field) {
                                    return Ok(field);
                                }
                                let mut a = (*call).clone();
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
                                Some(ctor) => Flow::Call(gc(Args::from(&call, ctor, None, None))),
                                None => self.not_callable(&call, &fn_),
                            }
                        }
                        _ => self.not_callable(&call, &fn_),
                    }
                }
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
                        task.inner.borrow_mut().wait_for = None;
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
                // lexically related frames, for when the target is not on the stack (a kept block)
                if let Some(p) = &scope_env.parent {
                    if Gc::ptr_eq(&f.env, p) {
                        scope = i;
                        scope_env = &f.env;
                    }
                }
            }
        }
        Some(scope)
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
        self.caught_handler = Some(handler.clone());
        match &handler {
            Value::Closure(_) | Value::Native(_) => Step::TailCall(gc(Args::new(handler, vec![error]))),
            h if self.is_callable(h) => Step::TailCall(gc(Args::new(handler, vec![error]))),
            h => Step::Done(h.clone()),
        }
    }

    /// is argument `at` (2..) of the call being built passed lazily
    fn call_is_lazy(&self, call: &CallEntry) -> bool {
        if call.at < 2 {
            return false;
        }
        let arg = call.at - 2;
        if arg >= call.size {
            return false;
        }
        match &call.fn_ {
            Value::Native(n) => {
                let lazy = n.lazy.get();
                if lazy == 0 {
                    return false;
                }
                let mut arg = arg;
                if let Some(names) = &call.names {
                    if names.items.get(arg).map_or(false, |v| v.is_str()) {
                        return false;
                    }
                    arg = names.items[..arg.min(names.items.len())].iter().filter(|v| !v.is_str()).count();
                }
                arg < 32 && lazy & (1 << arg) != 0
            }
            Value::Closure(c) => {
                if !c.code.has_lazy {
                    return false;
                }
                match arg_spec_for(&c.code, call.names.as_ref(), arg) {
                    Some(i) => c.code.args[i].lazy,
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// may argument `arg` (0 based) of a call be undefined
    fn call_takes_undefined(&self, call: &CallEntry, arg: usize) -> bool {
        match &call.fn_ {
            Value::Native(n) => {
                let undef = n.undef.get();
                undef == !0u32 || (arg < 32 && undef & (1 << arg) != 0)
            }
            Value::Closure(c) => match arg_spec_for(&c.code, call.names.as_ref(), arg) {
                None => true,
                Some(i) => c.code.args[i].undef,
            },
            _ => false,
        }
    }

    fn call_name(call: &CallEntry) -> String {
        if let Some(m) = &call.method {
            return m.to_string();
        }
        match &call.fn_ {
            Value::Native(n) => n.name.to_string(),
            Value::Closure(c) => match c.code.name() {
                Some(n) if !n.is_empty() => n.to_string(),
                _ => "a function".into(),
            },
            _ => "a function".into(),
        }
    }

    /// the bytecode interpreter: run frame f, which waited for `input`
    fn exec(&mut self, f: &mut CodeFrame, input: Value) -> Step {
        let code = f.code.clone();
        let ops: &[u8] = &code.ops;
        let len = ops.len();
        let mut pc = f.pc;
        let mut v: Value;
        let mut resuming;
        if !f.started {
            f.started = true;
            v = Value::Null;
            resuming = false;
        } else if f.stopped {
            // stopped at a statement or its end (see trace.rs): continue there with the value it had
            f.stopped = false;
            v = input;
            resuming = false;
        } else {
            v = input;
            if let Value::Undef(u) = &v {
                v = Value::Undef(u.step(f.id, &code, f.pc, false));
            }
            resuming = true;
        }

        loop {
            if !resuming {
                // again:
                if let Some(call) = f.calls.last() {
                    if call.maybe_lazy && self.call_is_lazy(call) {
                        let start = pc;
                        pc = skip_lazy(ops, len, pc);
                        let lazy = Value::Lazy(gc(Lazy { env: f.env.clone(), pc: start }));
                        f.calls.last_mut().unwrap().add(lazy);
                        continue;
                    }
                }
                f.pc = pc;
                let mut op = ops[pc];
                pc += 1;
                if op == OP_STMT {
                    // a statement of the source starts; v is the value of the one before it
                    if self.trace.is_some() {
                        let info = code.trace.borrow().clone();
                        if let Some(info) = info {
                            if !self.trace_stmt(f, &info, &v) {
                                return Step::Throw(self.tr.trapped_error.clone());
                            }
                            if self.tr.armed && self.break_at(f, &info, pc, &v) {
                                f.pc = pc;
                                f.stopped = true;
                                return Step::Wait;
                            }
                        }
                    }
                    f.pc = pc;
                    op = ops[pc];
                    pc += 1;
                }
                if op == OP_END {
                    f.pc = pc - 1;
                    if self.trace.is_some() && !f.lazy {
                        let info = code.trace.borrow().clone();
                        if let Some(info) = info {
                            if !self.trace_end(f, &info, &v) {
                                return Step::Throw(self.tr.trapped_error.clone());
                            }
                            if self.tr.armed && self.break_at_end(f, &info, &v) {
                                f.stopped = true;
                                return Step::Wait;
                            }
                        }
                    }
                    return Step::Done(v);
                }

                if is_call_op(op) {
                    let size = read_size(ops, &mut pc);
                    if op == OP_CCALL && !v.truthy() {
                        pc = skip_ccall(ops, len, pc);
                        continue;
                    }
                    let has_names = op & 0x10 != 0;
                    let is_method = (op & 0x7) == 0 || op == OP_SCALL;
                    let mut entry = CallEntry {
                        fn_: Value::Null,
                        target: None,
                        method: None,
                        names: None,
                        data: self.take_vec(size),
                        at: 0,
                        size,
                        maybe_lazy: false,
                        is_method,
                        setter: op == OP_SCALL,
                        safe: op & 0x08 != 0,
                        ccall: op == OP_CCALL,
                        bcall: op == OP_BCALL,
                    };
                    if has_names {
                        let at = read_size(ops, &mut pc);
                        if let Some(Value::List(names)) = f.module().data.get(at) {
                            entry.names = Some(names.clone());
                        }
                    }
                    if op & 0x07 != 0 && op != OP_SCALL {
                        entry.skip_target();
                    }
                    f.calls.push(entry);
                    continue;
                }

                match op {
                    OP_INVOKE => {
                        let mut entry = f.calls.pop().expect("invoke without call");
                        if entry.ccall {
                            pc = skip_pcalls(ops, len, pc);
                        }
                        f.pc = pc;
                        // `x op= v` on a var (_opassign: env, slot, operator, v) with an operator on two
                        // Ints: read, operator and write here, without a call (nothing runs between)
                        if let (Value::Native(n), Some(oa)) = (&entry.fn_, &self.opassign_native) {
                            if Gc::ptr_eq(n, oa) && entry.names.is_none() && entry.data.len() == 4 && !self.under_goto(f) {
                                if let (Value::Env(env), Value::Int(at), Value::Native(opn)) =
                                    (&entry.data[0], &entry.data[1], &entry.data[2])
                                {
                                    let (op, at) = (opn.op.get(), *at as usize);
                                    if op != 0 {
                                        if let Some(r) = env.get(at).and_then(|old| fast_op(op, &old, &entry.data[3])).filter(|_| env.lock.is_free()) {
                                            if self.tick_quick() {
                                                if let Some(e) = self.record_env(env) {
                                                    return Step::Throw(e);
                                                }
                                                env.set(at, r.clone());
                                                // the frame still holds the env: no possible cycle root
                                                if let Value::Env(e) = std::mem::replace(&mut entry.data[0], Value::Null) {
                                                    Gc::drop_untrapped(e);
                                                }
                                                v = r;
                                                resuming = true;
                                                continue;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // an operator on two Ints: its result as its native gives it, without a call
                        // (not under a goto, which makes the call after unwinding)
                        if let Value::Native(n) = &entry.fn_ {
                            let op = n.op.get();
                            if op != 0 && entry.names.is_none() && entry.data.len() == 2 && !self.under_goto(f) {
                                if let Some(r) = fast_op(op, &entry.data[0], &entry.data[1]) {
                                    if self.tick_quick() {
                                        v = r;
                                        resuming = true;
                                        continue;
                                    }
                                }
                            }
                        }
                        // `x = x.add(...)`: the result goes into the slot that holds the target; the
                        // slot lets go of it for the call, so a target nothing else refers to can
                        // change in place (nothing but the native runs before the store)
                        if let Value::Native(n) = &entry.fn_ {
                            if let Some(inplace) = n.inplace.get() {
                                if entry.is_method && !self.under_goto(f) && self.tick_quick() {
                                    if let Some((env, at)) = store_slot(f, ops, pc, entry.target.as_ref())
                                        .filter(|(env, _)| self.record_env(env).is_none())
                                    {
                                        let old = env.data.borrow_mut()[at].take();
                                        let mut call = self.make_args(entry.build());
                                        drop(old);
                                        let a = Gc::get_mut(&mut call).expect("new Args is shared");
                                        if let Some(r) = inplace(self, a) {
                                            self.recycle(call);
                                            v = r;
                                            resuming = true;
                                            continue;
                                        }
                                        // it cannot: the slot as it was, and the call as always
                                        env.set(at, call.target.clone().unwrap_or(Value::Null));
                                        self.untick();
                                        return Step::Call(call);
                                    }
                                    self.untick();
                                }
                            }
                        }
                        let bcall = entry.bcall;
                        let invoke = self.make_args(entry.build());
                        // `goto f(x)`: unwind to the scope, then make the call there
                        if let Some(top) = f.calls.last() {
                            if let (Value::Native(n), Some(g)) = (&top.fn_, &self.goto_native) {
                                if Gc::ptr_eq(n, g) {
                                    if top.data.len() != 1 {
                                        return Step::Throw(self.error("goto requires a single argument"));
                                    }
                                    let depth = crate::number::to_i64(&top.data[0]).max(0) as usize;
                                    return Step::Goto(depth, invoke);
                                }
                            }
                        }
                        if bcall && invoke.fn_.is_str() {
                            f.bcall = 1;
                            f.invoke = Some(invoke.clone());
                            match self.binop_call(&invoke, true) {
                                Some(c) => return Step::Call(c),
                                None => {
                                    v = Value::undef();
                                    resuming = true;
                                    continue;
                                }
                            }
                        }
                        return Step::Call(invoke);
                    }
                    OP_CERR => v = Value::Null,
                    OP_SYSTEM => {
                        read_size(ops, &mut pc);
                        v = Value::Object(crate::natives::core::env_local_object(self, &f.env));
                    }
                    OP_MODULE => {
                        let at = read_size(ops, &mut pc);
                        v = f.module().data.get(at).cloned().unwrap_or(Value::Null);
                    }
                    OP_GLOBAL => {
                        let at = read_size(ops, &mut pc);
                        v = f.module().linked.borrow()[at].clone();
                        if let Value::Unknown = v {
                            f.pc = pc;
                            let name = f.module().links[at].clone();
                            let hint = self.suggest_name(f, &name);
                            return Step::Throw(self.error(format!("'{}' is not known{}", name, hint)));
                        }
                    }
                    OP_ENVARG => {
                        let depth = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        let parent = f.env.parent.as_ref().and_then(|e| e.parent_ref(depth));
                        v = match parent {
                            Some(p) => match &p.args {
                                Some(a) => self.arg_value(a, at),
                                None => Value::Null,
                            },
                            None => Value::Null,
                        };
                        if let Value::Undef(u) = &v {
                            v = Value::Undef(u.step(f.id, &code, f.pc, true));
                        }
                    }
                    OP_ENV => {
                        let depth = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        let env = f.env.parent.as_ref().and_then(|e| e.parent_ref(depth));
                        v = match env {
                            Some(e) => match e.get(at) {
                                Some(x) => x,
                                None => f.env.parent.as_ref().and_then(|e| e.parent_at(depth)).and_then(|p| p.get_var(at)).unwrap_or(Value::Null),
                            },
                            None => Value::Null,
                        };
                    }
                    OP_ARG => {
                        let at = read_size(ops, &mut pc);
                        v = self.arg_value(f.args(), at);
                        if let Value::Undef(u) = &v {
                            v = Value::Undef(u.step(f.id, &code, f.pc, false));
                        }
                    }
                    OP_LOCAL | OP_VGET => {
                        let at = read_size(ops, &mut pc);
                        v = f.env.get_var(at).unwrap_or(Value::Null);
                    }
                    OP_ARGS => v = Value::Args(f.args().clone()),
                    OP_ENVARGS => {
                        let depth = read_size(ops, &mut pc);
                        v = f.env.parent.as_ref().and_then(|e| e.parent_at(depth)).and_then(|p| p.args.clone()).map(Value::Args).unwrap_or(Value::Null);
                    }
                    OP_THIS => {
                        let mut t = f.args().target.clone();
                        let mut env = Some(&f.env);
                        while t.is_none() {
                            env = env.and_then(|e| e.parent.as_ref());
                            match &env {
                                Some(e) => t = e.args.as_ref().and_then(|a| a.target.clone()),
                                None => break,
                            }
                        }
                        v = t.unwrap_or(Value::Null);
                    }
                    OP_ENVTHIS => {
                        let depth = read_size(ops, &mut pc);
                        let mut env = f.env.parent.as_ref().and_then(|e| e.parent_at(depth));
                        let mut t = env.and_then(|e| e.args.as_ref()).and_then(|a| a.target.clone());
                        while t.is_none() {
                            env = env.and_then(|e| e.parent.as_ref());
                            match &env {
                                Some(e) => t = e.args.as_ref().and_then(|a| a.target.clone()),
                                None => break,
                            }
                        }
                        v = t.unwrap_or(Value::Null);
                    }
                    OP_BIND => {
                        let at = read_size(ops, &mut pc);
                        match f.module().data.get(at) {
                            Some(Value::Code(c)) => {
                                v = Value::Closure(gc(Closure { code: c.clone(), env: Some(f.env.clone()) }))
                            }
                            _ => return Step::Throw(self.error("OP_BIND requires code")),
                        }
                    }
                    OP_STORE => {
                        let at = read_size(ops, &mut pc);
                        f.env.set(at, v.clone().first());
                    }
                    OP_RSTORE => {
                        let rat = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        f.env.set(at, v.result(rat));
                    }
                    OP_VSTORE => {
                        let at = read_size(ops, &mut pc);
                        let linked = f.env.var_target_link(at);
                        let env = linked.as_ref().unwrap_or(&f.env);
                        if self.locked_by_other(env) {
                            f.pc = pc;
                            return self.store_waits(env, at, v.clone().first(), v);
                        }
                        if let Some(e) = self.record_env(env) {
                            return Step::Throw(e);
                        }
                        env.set(at, v.clone().first());
                    }
                    OP_VRSTORE => {
                        let rat = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        let linked = f.env.var_target_link(at);
                        let env = linked.as_ref().unwrap_or(&f.env);
                        if self.locked_by_other(env) {
                            f.pc = pc;
                            return self.store_waits(env, at, v.result(rat), v);
                        }
                        if let Some(e) = self.record_env(env) {
                            return Step::Throw(e);
                        }
                        env.set(at, v.result(rat));
                    }
                    OP_VENV => {
                        let at = read_size(ops, &mut pc);
                        v = Value::Env(f.env.var_target(at));
                    }
                    OP_EVENV => {
                        let depth = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        let Some(parent) = f.env.parent.as_ref().and_then(|e| e.parent_at(depth)) else {
                            return Step::Throw(self.error("no scope to store into"));
                        };
                        v = Value::Env(parent.var_target(at));
                    }
                    OP_EVGET => {
                        let depth = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        v = f.env.parent.as_ref().and_then(|e| e.parent_at(depth)).and_then(|p| p.get_var(at)).unwrap_or(Value::Null);
                        if let Value::Undef(u) = &v {
                            v = Value::Undef(u.step(f.id, &code, f.pc, true));
                        }
                    }
                    OP_EVSTORE => {
                        let depth = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        let Some(parent) = f.env.parent.as_ref().and_then(|e| e.parent_at(depth)) else {
                            return Step::Throw(self.error("no scope to store into"));
                        };
                        let val = v.clone().first();
                        if val.is_undef() {
                            if let Err(e) = self.undefined_to_outer_var(&parent) {
                                return Step::Throw(e);
                            }
                        }
                        let linked = parent.var_target_link(at);
                        let env = linked.as_ref().unwrap_or(parent);
                        if self.locked_by_other(env) {
                            f.pc = pc;
                            return self.store_waits(env, at, val, v);
                        }
                        if let Some(e) = self.record_env(env) {
                            return Step::Throw(e);
                        }
                        env.set(at, val);
                    }
                    OP_EVRSTORE => {
                        let rat = read_size(ops, &mut pc);
                        let depth = read_size(ops, &mut pc);
                        let at = read_size(ops, &mut pc);
                        let res = v.result(rat);
                        let Some(parent) = f.env.parent.as_ref().and_then(|e| e.parent_at(depth)) else {
                            return Step::Throw(self.error("no scope to store into"));
                        };
                        if res.is_undef() {
                            if let Err(e) = self.undefined_to_outer_var(&parent) {
                                return Step::Throw(e);
                            }
                        }
                        if self.locked_by_other(parent) {
                            f.pc = pc;
                            return self.store_waits(parent, at, res, v);
                        }
                        if let Some(e) = self.record_env(&parent) {
                            return Step::Throw(e);
                        }
                        parent.set(at, res);
                    }
                    OP_TRUE => v = Value::Bool(true),
                    OP_FALSE => v = Value::Bool(false),
                    OP_NULL => v = Value::Null,
                    OP_UNDEF => {
                        let u = Undef::new(None);
                        v = Value::Undef(u.step(f.id, &code, f.pc, false));
                    }
                    OP_INT => v = Value::Int(read_size(ops, &mut pc) as i64),
                    _ => return Step::Throw(self.error(format!("unknown op: {} ({})", op, op_name(op)))),
                }
            }
            resuming = false;

            // resume: a value is ready
            if f.bcall != 0 {
                let invoke = f.invoke.clone().unwrap();
                if f.bcall == 1 && v.is_undef() {
                    f.bcall = 2;
                    if let Some(c) = self.binop_call(&invoke, false) {
                        return Step::Call(c);
                    }
                }
                if f.bcall == 2 && v.is_undef() {
                    f.bcall = 0;
                    let a = |i| crate::print::tl_str(&invoke.arg(i));
                    return Step::Throw(self.error(format!(
                        "operator not defined for '{} {} {}'",
                        a(0),
                        crate::print::tl_str(&invoke.fn_),
                        a(1)
                    )));
                }
                f.invoke = None;
                f.bcall = 0;
            }

            // a store or guard clause consumes v first, only then is v an argument or the lazy result
            if pc < len && (is_store_op(ops[pc]) || ops[pc] == OP_CCALL) {
                continue;
            }

            let Some(call) = f.calls.last_mut() else {
                if f.lazy {
                    f.pc = pc;
                    return Step::Done(v);
                }
                continue;
            };

            // add v to the call; an undefined argument is an error unless the function takes it
            // v is not read again until an op sets it: move it into the call
            let first = std::mem::replace(&mut v, Value::Null).first();
            if first.is_undef() && call.at >= 2 {
                let arg = call.at - 2;
                let takes = {
                    let call = f.calls.last().unwrap();
                    self.call_takes_undefined(call, arg)
                };
                if !takes {
                    let name = Vm::call_name(f.calls.last().unwrap());
                    f.pc = pc;
                    let e = self.undefined_error(format!("cannot pass undefined to '{}'", name), &first);
                    return Step::Throw(e);
                }
            }
            let call = f.calls.last_mut().unwrap();
            call.add(first);

            // resolve the method of the target
            if call.at == 2 && call.target.is_some() && call.fn_.is_str() {
                let mname = call.fn_.as_sym().unwrap();
                let target = call.target.clone().unwrap();
                let safe = call.safe;
                let method = self.resolve(&target, &mname);
                match method {
                    Some(m) => {
                        let call = f.calls.last_mut().unwrap();
                        call.method = Some(mname);
                        call.set_fn(m);
                    }
                    None if !safe => {
                        f.pc = pc;
                        if mname.ptr_eq(&self.syms.set) {
                            return Step::Throw(self.error(format!(
                                "cannot set a field of {}: it is not mutable (use Object.set(o, {{x=v}}), or a class with 'var x')",
                                self.preview(&target)
                            )));
                        }
                        if target.is_undef() {
                            let e = self.undefined_error(format!("undefined has no '{}'", mname), &target);
                            return Step::Throw(e);
                        }
                        let hint = crate::preview::suggest_member(self, &target, &mname);
                        return Step::Throw(self.error(format!("{} has no '{}'{}", self.preview(&target), mname, hint)));
                    }
                    None => {
                        // object?method that does not exist: skip the calls it is the target of
                        let mut skip = 1;
                        f.calls.pop();
                        while let Some(c) = f.calls.last() {
                            if c.at > 0 {
                                break;
                            }
                            f.calls.pop();
                            skip += 1;
                        }
                        pc = skip_safe_invokes(ops, len, pc, skip);
                        v = Value::Null;
                        match f.calls.last_mut() {
                            Some(c) => c.add(Value::Null),
                            None => {
                                if f.lazy {
                                    f.pc = pc;
                                    return Step::Done(v);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// the call being built around the current one is a goto
    #[inline]
    fn under_goto(&self, f: &CodeFrame) -> bool {
        match (f.calls.last(), &self.goto_native) {
            (Some(CallEntry { fn_: Value::Native(n), .. }), Some(g)) => Gc::ptr_eq(n, g),
            _ => false,
        }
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
        let running = self.stack.iter().any(|fr| fr.as_code().map_or(false, |c| !c.lazy && Gc::ptr_eq(&c.env, env)));
        if !running {
            return Err(self.undefined_error("cannot store undefined in a var of a function that is not running", &Value::undef()));
        }
        Ok(())
    }

    /// the value of parameter `at` of a call to code
    pub fn arg_value(&self, call: &Args, at: usize) -> Value {
        let Value::Closure(c) = &call.fn_ else { return Value::Null };
        let code = &c.code;
        let Some(spec) = code.args.get(at) else { return Value::Null };
        if let Some(name) = &spec.name {
            if name.ptr_eq(&self.syms.this) {
                return call.target.clone().unwrap_or_else(Value::undef);
            }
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
            for i in 0..at {
                let n = &code.args[i].name;
                let given = n.as_ref().map_or(false, |n| names.items.iter().any(|x| matches!(x, Value::Str(s) if s.ptr_eq(n))));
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
            None => Value::undef_msg(&format!(
                "missing argument '{}'",
                spec.name.as_ref().map(|s| s.as_str()).unwrap_or("?")
            )),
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
            for n in e.names() {
                s.add_value(n);
            }
            if let Some(a) = &e.args {
                if let Value::Closure(c) = &a.fn_ {
                    for spec in c.code.args.iter() {
                        if let Some(n) = &spec.name {
                            s.add(n.as_str());
                        }
                    }
                }
            }
            env = e.parent.clone().or_else(|| e.link.borrow().clone());
        }
        let linked = f.module().linked.borrow();
        for (i, n) in f.module().links.iter().enumerate() {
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
        if cfg!(target_arch = "wasm32") {
            return;
        }
        use std::io::Write;
        let mut o = std::io::stdout();
        let _ = o.write_all(&self.out);
        let _ = o.flush();
        self.out.clear();
    }
}

pub fn downcast_opaque<T: 'static>(o: &Gc<dyn Opaque>) -> Option<Gc<T>> {
    if o.as_any().downcast_ref::<T>().is_none() {
        return None;
    }
    // the same allocation: the Opaque is a T
    Some(unsafe { o.cast::<T>() })
}

/// the parameter (index into argspec) argument `arg` of a call with these names goes to
pub fn arg_spec_for(code: &Code, names: Option<&Gc<List>>, arg: usize) -> Option<usize> {
    let mut arg = arg;
    if let Some(names) = names {
        match names.items.get(arg) {
            Some(Value::Str(name)) => {
                return code.args.iter().position(|a| a.name.as_ref().map_or(false, |n| n.ptr_eq(name)));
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
    let mut cls = Some(object.clone());
    while let Some(c) = cls {
        if let Some(v) = c.get(name) {
            return Some(v);
        }
        cls = match c.get(&syms.class) {
            Some(Value::Object(o)) => Some(o),
            _ => None,
        };
    }
    let mut cls = Some(object.clone());
    while let Some(c) = cls {
        if let Some(v) = c.get(&syms.get) {
            return Some(v);
        }
        cls = match c.get(&syms.class) {
            Some(Value::Object(o)) => Some(o),
            _ => None,
        };
    }
    None
}

/// resolve a method in a class and its supers; mixins first (classResolve)
pub fn class_resolve(cls: &Gc<Class>, name: &Sym) -> Option<Value> {
    if name.as_str() == "class" {
        return Some(Value::Class(cls.clone()));
    }
    let mut c = Some(cls.clone());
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
        c = k.superclass.clone();
    }
    None
}

/// the env and slot the op at pc stores into, if it is a plain store and the slot holds target
fn store_slot(f: &CodeFrame, ops: &[u8], pc: usize, target: Option<&Value>) -> Option<(Gc<Env>, usize)> {
    let target = target?;
    let mut p = pc + 1;
    let (env, at) = match *ops.get(pc)? {
        OP_STORE => (f.env.clone(), read_size(ops, &mut p)),
        OP_VSTORE => {
            let at = read_size(ops, &mut p);
            (f.env.var_target(at), at)
        }
        OP_EVSTORE => {
            let depth = read_size(ops, &mut p);
            let at = read_size(ops, &mut p);
            (f.env.parent.as_ref()?.parent_at(depth)?.var_target(at), at)
        }
        _ => return None,
    };
    let holds = matches!(env.data.borrow().get(at), Some(Some(v)) if v.same(target));
    if holds {
        Some((env, at))
    } else {
        None
    }
}

// ---- skipping over code ----

fn skip_operands(ops: &[u8], len: usize, mut pc: usize) -> usize {
    while pc < len && (ops[pc] & 0xC0) != 0xC0 {
        pc += 1;
    }
    pc
}

// a value can be followed by stores (`f(n += 1)`) or guard clauses (`[{ c }: 1]`) that consume it
fn skip_value_consumers(ops: &[u8], len: usize, mut pc: usize) -> usize {
    while pc < len {
        if is_store_op(ops[pc]) {
            pc = skip_operands(ops, len, pc + 1);
        } else if ops[pc] == OP_CCALL {
            pc = skip_pcalls(ops, len, pc);
        } else {
            break;
        }
    }
    pc
}

/// the end of the lazy argument starting at pc (create_lazy)
fn skip_lazy(ops: &[u8], len: usize, pc: usize) -> usize {
    let mut pc = pc;
    if !is_call_op(ops[pc]) {
        pc = skip_operands(ops, len, pc + 1);
        return skip_value_consumers(ops, len, pc);
    }
    let mut depth = 0;
    while pc < len {
        let op = ops[pc];
        pc += 1;
        if op == OP_INVOKE {
            depth -= 1;
            if depth == 0 {
                return skip_value_consumers(ops, len, pc);
            }
        } else if is_call_op(op) {
            depth += 1;
        }
    }
    panic!("bytecode invalid");
}

fn skip_safe_invokes(ops: &[u8], len: usize, mut pc: usize, skip: usize) -> usize {
    let mut depth = skip as i64;
    while pc < len {
        let op = ops[pc];
        pc += 1;
        if op == OP_INVOKE {
            depth -= 1;
            if depth == 0 {
                return pc;
            }
        } else if is_call_op(op) {
            depth += 1;
        }
    }
    panic!("bytecode invalid");
}

fn skip_ccall(ops: &[u8], len: usize, mut pc: usize) -> usize {
    while pc < len {
        let op = ops[pc];
        pc += 1;
        if op == OP_INVOKE {
            return pc;
        }
    }
    panic!("bytecode invalid");
}

fn skip_pcalls(ops: &[u8], len: usize, mut pc: usize) -> usize {
    while pc < len {
        let op = ops[pc];
        pc += 1;
        if op == OP_CERR {
            return pc;
        }
    }
    panic!("bytecode invalid");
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
        gc(StackTrace { entries, task })
}

// ---- what the collector sees (heap.rs) ----

/// the values a frame of a task that does not run holds
pub fn trace_frame(f: &Frame, t: &mut crate::heap::Tracer) {
    match f {
        Frame::Code(c) => {
            t.gc(&c.env);
            t.values(c.handler.iter());
            for e in &c.calls {
                t.value(&e.fn_);
                t.values(e.target.iter());
                t.opt(&e.names);
                t.values(&e.data);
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
            if let TraceEntry::Code { env, args, .. } = e {
                t.gc(env);
                t.gc(args);
            }
        }
        t.value(&self.task);
    }
}
