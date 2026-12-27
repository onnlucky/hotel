// The core globals: control flow, operators, literals, errors and output.

use std::cmp::Ordering;

use crate::args::Args;
use crate::collections::{List, Map, Object, Set, Table};
use crate::env::Env;
use crate::heap::{gc, Gc};
use crate::number;
use crate::ops::{value_cmp, value_eq};
use crate::print::{self, tl_str};
use crate::value::{Str, Value};
use crate::vm::{Flow, NativeFrame, Step, Then, Vm};

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("out", out),
        ("bool", bool_),
        ("not", not),
        ("xor", xor),
        ("throw", throw),
        ("catch", catch),
        ("break", break_),
        ("continue", continue_),
        ("loop", loop_),
        ("multi", multi),
        ("return", return_),
        ("__list", list_literal),
        ("__map", map_literal),
        ("__set", set_literal),
        ("__object", object_literal),
        ("eq", eq),
        ("neq", neq),
        ("compare", compare),
        ("lt", lt),
        ("lte", lte),
        ("gt", gt),
        ("gte", gte),
        ("add", add),
        ("sub", sub),
        ("mul", mul),
        ("div", div),
        ("idiv", idiv),
        ("fdiv", fdiv),
        ("mod", mod_),
        ("pow", pow),
        ("neg", neg),
        ("bnot", bnot),
        ("band", band),
        ("bor", bor),
        ("bxor", bxor),
        ("lsh", lsh),
        ("rsh", rsh),
        ("rrsh", rrsh),
        ("sqrt", sqrt),
        ("repr", repr),
        ("str", str_),
        ("_to_repr", to_repr),
        ("_from_repr", from_repr),
        ("_base64encode", base64encode),
        ("_base64decode", base64decode),
        ("_urlencode", urlencode),
        ("_urldecode", urldecode),
        ("isUndefined", is_undefined),
        ("isDefined", is_defined),
        ("_String_text", string_text),
        ("_String_cat", string_cat),
        ("_join_text", super::strings::join_text),
        ("_with_lock", with_lock),
        ("_locked_by_other", locked_by_other),
        ("_peek_locks", peek_locks),
        ("_setindexop", setindexop),
        ("_has_lock", has_lock),
        ("identity", identity),
        ("_identity", identity),
        ("_undefined", undefined),
        ("_undefined_cause", undefined_cause),
        ("assert", assert),
        ("_check", check),
        ("_check_value", check_value),
        ("_check_isa", check_isa),
    ]);
    vm.native("goto", goto).op.set(crate::vm::OP_IS_GOTO);
    vm.native("_opassign", opassign).op.set(crate::vm::OP_IS_OPASSIGN);
    let envstore = vm.native("_envstore", envstore);
    vm.envstore_native = Some(envstore);

    let lazy = |vm: &mut Vm, name: &str, f, mask| {
        let n = vm.native(name, f);
        n.lazy.set(mask);
    };
    lazy(vm, "if", if_ as _, 0x6);
    lazy(vm, "and", and as _, 0x2);
    lazy(vm, "or", or as _, 0x2);
    lazy(vm, "while", while_ as _, 0x1);
    lazy(vm, "_assert", assert_check as _, 0x4);
    lazy(vm, "_check_and", check_and as _, 0x2);
    lazy(vm, "_check_or", check_or as _, 0x2);

    // what the interpreter knows, and does itself when it can
    use crate::vm::*;
    for (name, op) in [
        ("if", OP_IS_IF),
        ("and", OP_IS_AND),
        ("or", OP_IS_OR),
        ("return", OP_IS_RETURN),
        ("while", OP_IS_LOOP),
        ("loop", OP_IS_LOOP),
        ("break", OP_IS_BREAK),
        ("continue", OP_IS_CONTINUE),
        ("__list", OP_IS_LIST),
    ] {
        if let Some(Value::Native(n)) = vm.get_global(name) {
            n.op.set(op);
        }
    }
    // the operators, for two Ints
    for (i, name) in FAST_OPS.iter().enumerate() {
        let op = i as u8 + FAST_ADD;
        if let Some(Value::Native(n)) = vm.get_global(name) {
            n.op.set(op);
        }
    }

}

/// the natives that take an undefined; assert throws its own error
pub fn allow_undefineds(vm: &mut Vm) {
    for name in [
        "add", "sub", "mul", "div", "idiv", "fdiv", "mod", "pow", "neg", "bnot", "band", "bor", "bxor", "lsh",
        "rsh", "rrsh", "eq", "neq", "lt", "lte", "gt", "gte", "isUndefined", "isDefined", "repr", "type",
        "_type_name", "_String_text", "return", "goto", "_same", "isBignum", "isBool",
        "isBuffer", "isBytes", "isDecimal", "isFloat", "isFrame", "isFunction", "isInt", "isList",
        "isMap", "isMutableBytes", "isMutableList", "isMutableMap", "isMutableSet", "isNull", "isNumber",
        "isObject", "isRegex", "isSet", "isString", "isVar", "isMutableObject", "_is_user_object",
        "_String_cat", "_names_of", "_fields_of", "_values_of", "_undefined_cause", "out", "isUserClass", "not", "xor", "assert", "print", "show",
        "_assert", "_check", "_check_value", "_check_isa", "_check_and", "_check_or",
    ] {
        allow_undefined(vm, name, !0);
    }
    allow_undefined(vm, "if", 0x1);
    allow_undefined(vm, "_envstore", !0);
    allow_undefined(vm, "_opassign", 0x8); // the value of `x op= value`, as the operator would take it
    allow_undefined(vm, "bool", 0x7);
    allow_undefined(vm, "and", 0x1);
    allow_undefined(vm, "or", 0x1);
}

pub fn allow_undefined(vm: &mut Vm, name: &str, mask: u32) {
    if let Some(Value::Native(n)) = vm.get_global(name) {
        n.undef.set(mask);
    }
}

// ---- helpers ----

/// call a block: lazy arguments and functions are called, any other value is itself
#[inline]
pub fn call_block(vm: &mut Vm, v: Value) -> Flow {
    match &v {
        Value::Lazy(_) | Value::LazyData(_) | Value::Closure(_) | Value::Native(_) => Flow::Call(vm.args_for(v, [])),
        _ if vm.is_callable(&v) => Flow::Call(vm.args_for(v, [])),
        _ => Flow::Value(v),
    }
}

/// the value of a lazy argument
#[inline]
pub fn force(vm: &mut Vm, v: Value) -> Flow {
    match &v {
        Value::Lazy(_) => Flow::Call(vm.args_for(v, [])),
        Value::LazyData(d) => Flow::Value((**d).clone()),
        _ => Flow::Value(v),
    }
}

fn arg(args: &Args, at: usize) -> Value {
    args.arg(at)
}

// ---- output ----

//. out(*values): write the values without spaces or a new line, as the VM writes them; use `print` instead
fn out(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    for i in 0..args.size() {
        let s = print::text_of(&args.arg(i));
        vm.write_out(s.as_str());
    }
    vm.flush();
    Value::Null.into()
}

//. repr(value): the value as the VM writes it, for debugging: `"a"` with its quotes, `<Point@0x..>`; see `toString`
fn repr(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(print::repr(&arg(args, 0))).into()
}
//. str(value): the value as text without calling its `toString`; use `String` or `toString` instead
fn str_(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Str(print::text_of(&arg(args, 0))).into()
}

// ---- control flow ----

//. bool(value, yes=true, no=false): `no` if the value is null, false or undefined, else `yes`
//. everything else counts as true, also `0`, `""` and `[]`
fn bool_(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if arg(args, 0).truthy() {
        args.named("yes").or_else(|| args.get(1)).cloned().unwrap_or(Value::Bool(true)).into()
    } else {
        args.named("no").or_else(|| args.get(if args.named("yes").is_some() { 1 } else { 2 })).cloned().unwrap_or(Value::Bool(false)).into()
    }
}
//. not(value): `not value` as a function: true if the value is false, null or undefined
fn not(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(!arg(args, 0).truthy()).into()
}
//. xor: `left xor right`: true if exactly one of them is true; always evaluates both
fn xor(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(arg(args, 0).truthy() != arg(args, 1).truthy()).into()
}
//. if(condition, then, else): `then` or the block if the condition is true, else `else` or the `else` block
//. only the chosen one is evaluated; null and undefined count as false
//. > size = if(n > 100, "big", "small")
//. > print "big" if n > 100
fn if_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if args.get(0).is_some_and(|v| v.truthy()) {
        let then = args.get_named(&vm.syms.block).or_else(|| args.get(1)).cloned().unwrap_or(Value::Null);
        return call_block(vm, then);
    }
    let els = args.get_named(&vm.syms.else_).or_else(|| args.get(2)).cloned().unwrap_or(Value::Null);
    call_block(vm, els)
}
//. and: `left and right`: `left` if that is false, else `right`, which is only evaluated then
fn and(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let left = arg(args, 0);
    if !left.truthy() {
        return left.into();
    }
    force(vm, arg(args, 1))
}
//. or: `left or right`: `left` if that is true, else `right`, which is only evaluated then
//. > name = args.get("name", null) or "nobody"
fn or(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let left = arg(args, 0);
    if left.truthy() {
        return left.into();
    }
    force(vm, arg(args, 1))
}
//. multi(*values): the values as multiple results, like `return a, b` gives, but as an expression
//. > a, b = multi(1, 2)
fn multi(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Result(gc(args.positional())).into()
}
//. identity(value): the value itself
fn identity(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    arg(args, 0).into()
}
fn undefined(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.get(0) {
        Some(Value::Str(s)) => Value::undef_msg(s.as_str()).into(),
        _ => Value::undef().into(),
    }
}
/// _undefined_cause(x): why x is undefined, `no index 0, a list starts at 1`, and the StackTrace of where
/// it came from, as two results; null when it has a value, or was made undefined on purpose
fn undefined_cause(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(Value::Undef(u)) = args.get(0) {
        if let Some(cause) = u.cause() {
            let origin = vm.undefined_origin(u);
            return Value::Result(gc(vec![Value::string(cause.text()), Value::Opaque(origin.into_opaque())])).into();
        }
    }
    Value::Null.into()
}

//. break(): stop the `loop`, `while` or `each` this is in
fn break_(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Flow::Throw(Value::Str(vm.syms.break_.clone()))
}
//. continue(): go on with the next round of the `loop`, `while` or `each` this is in
fn continue_(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Flow::Throw(Value::Str(vm.syms.continue_.clone()))
}

pub(crate) fn is_jump(vm: &Vm, e: &Value, which: &Str) -> bool {
    let _ = vm;
    matches!(e, Value::Str(s) if s.ptr_eq(which))
}

/// a `loop` or `while` that runs. The interpreter does its rounds itself when it can (see
/// Vm::next_round), from the same state
pub struct LoopFrame {
    /// of a `while`
    pub cond: Option<Value>,
    pub block: Value,
    /// it waits for the condition, not for the block
    pub incond: bool,
}
impl LoopFrame {
    fn round(&mut self, vm: &mut Vm) -> Step {
        let v = match &self.cond {
            Some(cond) if self.incond => cond,
            Some(_) => &self.block,
            // the body of a loop can make no calls: the loop counts against the quota itself
            None => match vm.tick_loop() {
                crate::task::LimitCheck::Go => return Step::Call(vm.args_for(self.block.clone(), [])),
                crate::task::LimitCheck::Pause(kind) => {
                    if vm.nested == 0 {
                        vm.park_frame_on_limit(kind);
                        return Step::Wait;
                    }
                    return Step::Throw(vm.error(if kind == "time" { "Out of time" } else { "Out of quota" }));
                }
                crate::task::LimitCheck::Throw(e) => return Step::Throw(e),
            },
        };
        let f = match v {
            Value::Lazy(_) | Value::LazyData(_) | Value::Closure(_) | Value::Native(_) | Value::Object(_) => v.clone(),
            v => Value::LazyData(gc(v.clone())),
        };
        Step::Call(vm.args_for(f, []))
    }
}
impl NativeFrame for LoopFrame {
    fn name(&self) -> &str {
        if self.cond.is_some() { "while" } else { "loop" }
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if self.incond && !value.truthy() {
            return Step::Done(Value::Null);
        }
        self.incond = self.cond.is_some() && !self.incond;
        self.round(vm)
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        if is_jump(vm, &error, &vm.syms.continue_) {
            self.incond = self.cond.is_some();
            return self.round(vm);
        }
        if is_jump(vm, &error, &vm.syms.break_) {
            return Step::Done(Value::Null);
        }
        Step::Pass(error)
    }
    fn as_loop(&mut self) -> Option<&mut LoopFrame> {
        Some(self)
    }
    fn is_loop(&self) -> bool {
        true
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.values(self.cond.iter());
        t.value(&self.block);
    }
}
//. loop(block): run the block again and again, until a `break` or `return`
//. > loop: if done: break
fn loop_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(block) = args.block().cloned().or_else(|| args.get(0).cloned()) else { return vm.fail("loop requires a block") };
    Flow::Push(Box::new(LoopFrame { cond: None, block, incond: false }))
}
//. while(condition): run the block as long as the condition is true, checked before each round
//. > while n < 10: n += 1
fn while_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(block) = args.block().cloned().or_else(|| args.get(1).cloned()) else { return vm.fail("while expects a block") };
    Flow::Push(Box::new(LoopFrame { cond: Some(arg(args, 0)), block, incond: false }))
}

// ---- errors, return, goto ----

//. throw(value): stop, and give the value to the nearest `catch` above, in this function or one that called it
//. [value] often a string; `Error("message").throw` also keeps where it was thrown
fn throw(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Flow::Throw(arg(args, 0))
}

//. catch(block): handle errors in the rest of this function or block: the block gets what was thrown
//. what the block gives becomes the result of the function or block; see `try` for a simple default
//. > catch: e -> print "failed: $e"
fn catch(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let handler = args.block().cloned().or_else(|| args.get(0).cloned()).unwrap_or(Value::Null);
    for f in vm.stack.iter_mut().rev() {
        if let crate::vm::Frame::Code(c) = f {
            c.handler = Some(handler);
            break;
        }
    }
    Value::Null.into()
}

//. return(*values): end the function this is in, with the values as its results; also from inside a block
//. > return 1, 2
fn return_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let deep = match args.get(0) {
        Some(Value::Int(n)) => (*n).max(0) as usize,
        n => number::to_i64(n.unwrap_or(&Value::Null)).max(0) as usize,
    };
    let res = match args.size() {
        0 | 1 => Value::Null,
        2 => arg(args, 1),
        _ => Value::Result(gc(args.positional()[1..].to_vec())),
    };
    let Some(to) = vm.scope_frame(deep) else { return vm.fail("return: no scope to return from") };
    if vm.trace.is_some() {
        if vm.tr.return_resumed {
            // a return that stopped (below), done again now the task continues
            vm.tr.return_resumed = false;
        } else if let Some(from) = vm.stack.iter().rposition(|f| f.as_code().is_some()) {
            vm.trace_return(from, to, &res);
            if vm.tr.armed && vm.break_at_return(from, to, &res) {
                vm.stack.push(crate::vm::Frame::Native(Box::new(ReturnFrame { args: Some(args.clone()) })));
                return Flow::Wait;
            }
        }
    }
    Flow::Unwind(to, Then::Value(res))
}

/// a return stopped at (stepping, see trace.rs): when the task continues, it returns
struct ReturnFrame {
    args: Option<Gc<Args>>,
}
impl crate::vm::NativeFrame for ReturnFrame {
    fn name(&self) -> &str {
        "return"
    }
    fn resume(&mut self, vm: &mut Vm, _value: Value) -> crate::vm::Step {
        vm.tr.return_resumed = true;
        crate::vm::Step::TailCall(self.args.take().unwrap())
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.opt(&self.args);
    }
}

//. goto(call): end this function with the result of `call`, without using up the stack: a tail call
//. > goto count(n - 1)
// if goto is called itself, there was no invoke
fn goto(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if args.raw_size() != 2 {
        return vm.fail("goto requires a single argument");
    }
    let deep = number::to_i64(&arg(args, 0)).max(0) as usize;
    match vm.scope_frame(deep) {
        Some(i) => Flow::Unwind(i, Then::Value(arg(args, 1))),
        None => vm.fail("goto: no scope"),
    }
}

// _peek_locks(on): while on, this task calls values (reads fields, runs methods) that another
// task holds the lock of without waiting for it, and without taking it; for the live editor, to
// show values as they are while the tasks holding them are paused (at a breakpoint); returns
// whether it was on
/// _with_lock(values...): block: run the block holding the locks of values, taken in
/// order, waiting while another task holds one; so several steps on a mutable value are one
/// message. A value without a lock is only marked as held, for _has_lock and Task.holdsLock
/// _peek_locks(on): while on, this task calls values (reads fields, runs methods) that another task
/// holds the lock of without waiting for it, and without taking it; for the live editor, to show
/// values as they are while the tasks holding them are paused (at a breakpoint); whether it was on
fn peek_locks(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let was = vm.task.peeks.replace(args.get(0).is_some_and(|v| v.truthy()));
    Value::Bool(was).into()
}

// _locked_by_other(v): true when another task holds the lock of v (it is in a call on v, which
// this task would wait for), so the live editor shows v without calling it
fn locked_by_other(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let held = match args.get(0).and_then(crate::task::lock_of) {
        Some(l) => !l.is_free() && !l.owned_by(&vm.task),
        None => false,
    };
    Value::Bool(held).into()
}

fn with_lock(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(block) = args.block().cloned() else { return vm.fail("with expects a block") };
    Flow::Push(Box::new(WithLockFrame { block: Some(block), values: args.positional(), next: 0, locked: vec![], marked: 0, paused: false }))
}

struct WithLockFrame {
    block: Option<Value>,
    values: Vec<Value>,
    /// the next value to lock
    next: usize,
    /// the values whose lock it took (or waits for, the last one)
    locked: Vec<Value>,
    /// how many values without a lock it marked as held
    marked: usize,
    paused: bool,
}
impl WithLockFrame {
    fn release(&mut self, vm: &mut Vm) {
        for v in std::mem::take(&mut self.locked).iter().rev() {
            vm.unlock(v);
        }
        let mut i = vm.task.inner.borrow_mut();
        let keep = i.locks.len().saturating_sub(self.marked);
        i.locks.truncate(keep);
        self.marked = 0;
    }
}
impl NativeFrame for WithLockFrame {
    fn name(&self) -> &str {
        "with"
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if self.block.is_none() {
            self.release(vm);
            return Step::Done(value);
        }
        while self.next < self.values.len() {
            let v = self.values[self.next].clone();
            self.next += 1;
            if vm.holds_lock(&v) {
                continue;
            }
            if crate::task::lock_of(&v).is_none() {
                vm.task.inner.borrow_mut().locks.push(v);
                self.marked += 1;
                continue;
            }
            if vm.scheduler_should_pause_lock() && !self.paused {
                self.next -= 1;
                self.paused = true;
                vm.scheduler_pause_with_lock(v);
                return Step::Wait;
            }
            self.paused = false;
            if vm.aborted
                || (vm.limit == 1
                    && (vm.own_limit || vm.journal_limit_pause_root().is_none()))
            {
                self.release(vm);
                return Step::Throw(vm.error("Out of quota"));
            }
            if vm.try_lock(&v) {
                self.locked.push(v);
                continue;
            }
            // another task holds it: wait; this task holds it when it runs again
            if let Err(e) = vm.wait_lock(&v) {
                self.release(vm);
                return Step::Throw(e);
            }
            self.locked.push(v);
            return Step::Wait;
        }
        let block = self.block.take().unwrap();
        Step::Call(gc(Args::new(block, vec![])))
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        self.release(vm);
        Step::Pass(error)
    }
    fn unwound(&mut self, vm: &mut Vm) {
        self.release(vm);
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.values(self.block.iter().chain(self.values.iter()).chain(self.locked.iter()));
    }
}

/// _opassign(env, at, op, value): `x op= value` on the var x in slot at of env (the compiler gets the
/// env with OP_VENV or OP_EVENV): reads x, applies the operator and writes the result as one
/// message to the env; value was evaluated before. An operator that ends at once needs nothing more
/// (other tasks cannot run before the write); one that runs hotel code runs holding the lock of the
/// env, so another task's op-assign or store on it waits until the write is done
fn opassign(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Env(env)) = args.get(0) else { return vm.fail("_opassign: expected an env") };
    let (env, at) = env.var_target(number::to_i64(&arg(args, 1)).max(0) as usize);
    let op = arg(args, 2);
    let value = arg(args, 3);
    if !env.lock.is_free() && !env.lock.owned_by(&vm.task) {
        // another task is in the middle of an op-assign on this env: wait for it
        return Flow::Push(Box::new(EnvFrame::new(env, at, Some(op), value, Value::Null)));
    }
    let took = env.lock.is_free();
    if took {
        env.lock.take(&vm.task);
    }
    let old = env.get_var(at).unwrap_or(Value::Null);
    let call = vm.args_for(op.clone(), [old, value.clone()]);
    let base = vm.stack.len();
    let flow = match &op {
        Value::Native(n) => {
            let flow = (n.f)(vm, &call);
            vm.recycle(call);
            flow
        }
        _ => Flow::Call(call),
    };
    let unlock = |vm: &mut Vm, env: &Gc<crate::env::Env>| {
        if took {
            vm.unlock(&Value::Env(env.clone()));
        }
    };
    match flow {
        Flow::Value(v) => {
            let v = v.first();
            let stored = vm.store_var(&env, at, v.clone());
            unlock(vm, &env);
            match stored {
                Ok(()) => Flow::Value(v),
                Err(e) => Flow::Throw(e),
            }
        }
        Flow::Throw(e) => {
            unlock(vm, &env);
            Flow::Throw(e)
        }
        flow => {
            // the operator goes on: the write (and letting go of the lock) waits for its result
            let mut frame = EnvFrame::new(env, at, Some(op), value, Value::Null);
            frame.step = EnvStep::Called;
            frame.took = took;
            vm.stack.insert(base, crate::vm::Frame::Native(Box::new(frame)));
            flow
        }
    }
}

/// _envstore(env, at, value, result): a store to var at of env while another task holds the lock of
/// env (see OP_VSTORE): waits for it, stores value, and gives result (what the store op had)
fn envstore(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Env(env)) = args.get(0).cloned() else { return vm.fail("_envstore: expected an env") };
    let at = number::to_i64(&arg(args, 1)).max(0) as usize;
    let _ = vm;
    Flow::Push(Box::new(EnvFrame::new(env, at, None, arg(args, 2), arg(args, 3))))
}

/// _setindexop(target, key, op, value): `x[k] op= v` (the version in init.tl, _setindexop_locked,
/// holds the lock of x). A MutableList or MutableMap whose lock is free or held by this task, with
/// get, op and set natives that end at once, is done here: one call, so one message. Anything else
/// goes to the version in hotel, before anything changed
fn setindexop(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let target = arg(args, 0);
    let fallback = |vm: &mut Vm| match vm.get_global("_setindexop_locked") {
        Some(f) => Flow::Call(gc(Args::new(f, args.positional()))),
        None => vm.fail("_setindexop: no _setindexop_locked"),
    };
    if !matches!(target, Value::MList(_) | Value::MMap(_)) {
        return fallback(vm);
    }
    if let Some(l) = crate::task::lock_of(&target) {
        if !l.is_free() && !l.owned_by(&vm.task) {
            return fallback(vm);
        }
    }
    if let Some(f) = add_to_slot(vm, args) {
        return f;
    }
    let (key, op, value) = (arg(args, 1), arg(args, 2), arg(args, 3));
    // call a native, as invoke does: its Args is used again
    let native = |vm: &mut Vm, n: &Gc<crate::vm::Native>, mut call: Gc<Args>, method: Option<&crate::value::Sym>| {
        if let (Some(name), Some(a)) = (method, Gc::get_mut_acyclic(&mut call)) {
            a.target = Some(target.clone());
            a.method = Some(name.clone());
        }
        let flow = (n.f)(vm, &call);
        vm.recycle(call);
        flow
    };
    let get = vm.syms.get_m.clone();
    let Some(Value::Native(n)) = vm.resolve(&target, &get) else { return fallback(vm) };
    let call = vm.args_for(Value::Native(n.clone()), [key.clone()]);
    let old = match native(vm, &n, call, Some(&get)) {
        Flow::Value(v) => v.first(),
        Flow::Throw(e) => return Flow::Throw(e),
        _ => return fallback(vm),
    };
    let old = if old.is_undef() { Value::Null } else { old };
    let Value::Native(opn) = &op else { return fallback(vm) };
    let call = vm.args_for(op.clone(), [old, value]);
    let new = match native(vm, opn, call, None) {
        Flow::Value(v) => v.first(),
        Flow::Throw(e) => return Flow::Throw(e),
        _ => return fallback(vm),
    };
    let set = vm.syms.set_m.clone();
    let Some(Value::Native(n)) = vm.resolve(&target, &set) else { return vm.fail("_setindexop: set did not end at once") };
    let call = vm.args_for(Value::Native(n.clone()), [key, new.clone()]);
    match native(vm, &n, call, Some(&set)) {
        Flow::Value(_) => Flow::Value(new),
        Flow::Throw(e) => Flow::Throw(e),
        _ => vm.fail("_setindexop: set did not end at once"),
    }
}

/// `m[k] += n` and `m[k] -= n` for Ints, in a slot that is there or has a default; None for anything else
fn add_to_slot(vm: &mut Vm, args: &Gc<Args>) -> Option<Flow> {
    let (key, Value::Native(op), Value::Int(n)) = (args.get(1)?, args.get(2)?, args.get(3)?) else { return None };
    let sum = |old: &Value| match (old, op.op.get()) {
        (Value::Int(old), crate::vm::FAST_ADD) => old.checked_add(*n),
        (Value::Int(old), crate::vm::FAST_SUB) => old.checked_sub(*n),
        _ => None,
    };
    let new = match args.get(0)? {
        Value::MMap(m) => {
            let new = Value::Int(sum(m.table.borrow().get(key).or(m.default.as_ref())?)?);
            if let Some(f) = vm.change(m) {
                return Some(f);
            }
            m.table.borrow_mut().set(key.clone(), new.clone());
            new
        }
        Value::MList(l) => {
            let Value::Int(at) = key else { return None };
            let at = usize::try_from(*at).ok()?.checked_sub(1)?;
            let new = Value::Int(sum(l.items.borrow().get(at)?)?);
            if let Some(f) = vm.change(l) {
                return Some(f);
            }
            l.items.borrow_mut()[at] = new.clone();
            new
        }
        _ => return None,
    };
    Some(new.into())
}

#[derive(PartialEq)]
enum EnvStep {
    Lock,
    Waiting,
    Called,
}

/// an op-assign (op) or a store (no op) to var at of env that holds the lock of env: it takes it
/// (waiting its turn), calls the operator, writes, and lets go of it
struct EnvFrame {
    env: Gc<crate::env::Env>,
    at: usize,
    op: Option<Value>,
    value: Value,
    result: Value,
    step: EnvStep,
    took: bool,
}
impl EnvFrame {
    fn new(env: Gc<crate::env::Env>, at: usize, op: Option<Value>, value: Value, result: Value) -> EnvFrame {
        EnvFrame { env, at, op, value, result, step: EnvStep::Lock, took: false }
    }
    fn release(&mut self, vm: &mut Vm) {
        if self.took {
            self.took = false;
            vm.unlock(&Value::Env(self.env.clone()));
        }
    }
    fn write(&mut self, vm: &mut Vm, v: Value) -> Step {
        let stored = vm.store_var(&self.env, self.at, v.clone());
        self.release(vm);
        match stored {
            Ok(()) if self.op.is_some() => Step::Done(v),
            Ok(()) => Step::Done(std::mem::replace(&mut self.result, Value::Null)),
            Err(e) => Step::Throw(e),
        }
    }
}
impl NativeFrame for EnvFrame {
    fn name(&self) -> &str {
        "opassign"
    }
    fn hidden(&self) -> bool {
        true
    }
    fn resume(&mut self, vm: &mut Vm, result: Value) -> Step {
        match self.step {
            EnvStep::Called => return self.write(vm, result.first()),
            EnvStep::Lock => {
                if self.env.lock.is_free() {
                    self.env.lock.take(&vm.task);
                    self.took = true;
                } else if !self.env.lock.owned_by(&vm.task) {
                    if let Err(e) = vm.wait_lock(&Value::Env(self.env.clone())) {
                        return Step::Throw(e);
                    }
                    self.took = true; // handed over before this task runs again
                    self.step = EnvStep::Waiting;
                    return Step::Wait;
                }
            }
            EnvStep::Waiting => (),
        }
        let Some(op) = self.op.clone() else {
            let v = self.value.clone();
            return self.write(vm, v);
        };
        let old = self.env.get_var(self.at).unwrap_or(Value::Null);
        self.step = EnvStep::Called;
        Step::Call(vm.args_for(op, [old, self.value.clone()]))
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        self.release(vm);
        Step::Pass(error)
    }
    fn unwound(&mut self, vm: &mut Vm) {
        self.release(vm);
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.env);
        t.values([&self.value, &self.result]);
        if let Some(op) = &self.op {
            t.value(op);
        }
    }
}

/// whether the current task holds the lock of v
pub fn holds_lock(vm: &Vm, v: &Value) -> bool {
    vm.holds_lock(v)
}

/// _has_lock(values...): whether the current task holds the locks of all values
fn has_lock(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(args.positional().iter().all(|v| holds_lock(vm, v))).into()
}


// ---- literals ----

fn list_literal(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::list(args.positional()).into()
}

fn object_literal(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(base)) = args.get(0) else { return vm.fail("__object expects an Object") };
    let mut pairs = base.pairs();
    let mut i = 1;
    while i < args.size() {
        let Some(k) = arg(args, i).as_sym() else { return vm.fail("object key must be a String") };
        let v = arg(args, i + 1);
        match pairs.iter_mut().find(|(pk, _)| pk.ptr_eq(&k)) {
            Some(p) => p.1 = v,
            None => pairs.push((k, v)),
        }
        i += 2;
    }
    Value::Object(Object::from_pairs(pairs)).into()
}

fn map_literal(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let size = args.size();
    let first = if size % 2 == 1 && matches!(args.get(0), Some(Value::Object(_))) { 1 } else { 0 };
    let mut table = Table::new();
    let mut i = first;
    while i + 1 < size + 1 && i < size {
        table.set(arg(args, i), arg(args, i + 1));
        i += 2;
    }
    Value::Map(gc(Map { table })).into()
}

fn set_literal(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut table = Table::new();
    for v in args.positional() {
        table.set(v, Value::Null);
    }
    Value::Set(gc(Set { table })).into()
}

/// the locals of a running function as an object
pub fn env_local_object(vm: &Vm, env: &Gc<Env>) -> Gc<Object> {
    let mut pairs: Vec<(crate::value::Sym, Value)> = vec![];
    let mut put = |k: crate::value::Sym, v: Value| match pairs.iter_mut().find(|(pk, _)| pk.ptr_eq(&k)) {
        Some(p) => p.1 = v,
        None => pairs.push((k, v)),
    };
    for (name, v) in env.scope() {
        let Some(name) = name.as_sym() else { continue };
        if let Some(v) = v {
            put(name, v);
        }
    }
    if let Some(args) = &env.args {
        if let Some(code) = args.code() {
            for (i, spec) in code.args.iter().enumerate() {
                let Some(name) = &spec.name else { continue };
                put(name.clone(), vm.arg_value(args, i));
            }
        }
        if let Some(Value::Object(t)) = &args.target {
            if let Some(m) = t.get(&vm.syms.methods) {
                put(vm.syms.class.clone(), m);
            }
        }
    }
    Object::from_pairs(pairs)
}

// ---- comparing ----

//. eq(a, b): `a == b` as a function; values of any two kinds can be compared
//. neq(a, b): `a != b` as a function
//. lt(a, b): `a < b` as a function; throws when the two cannot be ordered, like `1 < "a"`
//. lte(a, b): `a <= b` as a function
//. gt(a, b): `a > b` as a function
//. gte(a, b): `a >= b` as a function
fn eq(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(value_eq(&arg(args, 0), &arg(args, 1))).into()
}
fn neq(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(!value_eq(&arg(args, 0), &arg(args, 1))).into()
}

fn compare_or_throw(vm: &mut Vm, args: &Gc<Args>, op: &str) -> Result<Ordering, Flow> {
    let l = arg(args, 0);
    let r = arg(args, 1);
    for v in [&l, &r] {
        if v.is_undef() {
            let e = vm.undefined_error(format!("cannot compare {} {} {}", vm.preview(&l), op, vm.preview(&r)), v);
            return Err(Flow::Throw(e));
        }
    }
    match value_cmp(&l, &r) {
        Some(o) => Ok(o),
        None => Err(vm.fail(format!("cannot compare {} {} {}", vm.preview(&l), op, vm.preview(&r)))),
    }
}

//. compare(a, b): -1 if `a` comes before `b`, 1 if it comes after, 0 if they are equal
//. unlike `<` it orders any two values, also of different kinds; that order can differ between runs
//. > compare(1, 2) == -1
fn compare(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(crate::ops::total_cmp(&arg(args, 0), &arg(args, 1))).into()
}

macro_rules! cmp_native {
    ($name:ident, $op:expr, $test:expr) => {
        fn $name(vm: &mut Vm, args: &Gc<Args>) -> Flow {
            match compare_or_throw(vm, args, $op) {
                Ok(o) => Value::Bool($test(o)).into(),
                Err(f) => f,
            }
        }
    };
}
cmp_native!(lt, "<", |o| o == Ordering::Less);
cmp_native!(lte, "<=", |o| o != Ordering::Greater);
cmp_native!(gt, ">", |o| o == Ordering::Greater);
cmp_native!(gte, ">=", |o| o != Ordering::Less);

// ---- arithmetic ----

fn not_op(vm: &Vm, op: &str, l: &Value, r: &Value) -> Flow {
    vm.fail(format!("'{}' is not an operator for: {} and {}", op, vm.preview(l), vm.preview(r)))
}

/// operators pass an undefined on (UNDEF_PASS); null throws
macro_rules! undef_pass {
    ($l:expr, $r:expr) => {
        if $l.is_undef() {
            return $l.clone().into();
        }
        if $r.is_undef() {
            return $r.clone().into();
        }
    };
}

//. add(a, b): `a + b` as a function
//. sub(a, b): `a - b` as a function
//. mul(a, b): `a * b` as a function
//. idiv(a, b): `a // b` as a function: the quotient rounded down, and the remainder as a second result
//. fdiv(a, b): `a /. b` as a function: divide as floats
//. mod(a, b): `a % b` as a function: the remainder, with the sign of `b`
//. pow(a, b): `a ** b` as a function: `a` to the power `b`
//. neg(a): `-a` as a function
fn add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    if let (Value::Str(a), Value::Str(b)) = (&l, &r) {
        return Value::string(format!("{}{}", a, b)).into();
    }
    if l.is_str() || r.is_str() {
        if let Some(v) = super::buffers::add(vm, &l, &r) {
            return v;
        }
        return string_text(vm, args);
    }
    undef_pass!(l, r);
    if let (Value::Int(a), Value::Int(b)) = (&l, &r) {
        if let Some(s) = a.checked_add(*b) {
            return Value::Int(s).into();
        }
    }
    if l.is_number() && r.is_number() {
        return match number::add(&l, &r, false) {
            Ok(v) => v.into(),
            Err(e) => vm.fail(e),
        };
    }
    let ll = match &l {
        Value::List(x) => Some(x.items.clone()),
        Value::Args(a) => Some(a.positional()),
        _ => None,
    };
    let rl = match &r {
        Value::List(x) => Some(x.items.clone()),
        Value::Args(a) => Some(a.positional()),
        _ => None,
    };
    if let (Some(mut a), Some(b)) = (ll, rl) {
        a.extend(b);
        return Value::list(a).into();
    }
    if let Some(v) = super::buffers::add(vm, &l, &r) {
        return v;
    }
    not_op(vm, "+", &l, &r)
}

fn sub(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    undef_pass!(l, r);
    if let (Value::Int(a), Value::Int(b)) = (&l, &r) {
        if let Some(s) = a.checked_sub(*b) {
            return Value::Int(s).into();
        }
    }
    if l.is_number() && r.is_number() {
        return match number::add(&l, &r, true) {
            Ok(v) => v.into(),
            Err(e) => vm.fail(e),
        };
    }
    if let Some(v) = super::sets::binop('-', &l, &r) {
        return v.into();
    }
    not_op(vm, "-", &l, &r)
}

fn mul(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    undef_pass!(l, r);
    if l.is_number() && r.is_number() {
        return match number::mul(&l, &r, vm.num) {
            Ok(v) => v.into(),
            Err(e) => vm.fail(e),
        };
    }
    not_op(vm, "*", &l, &r)
}

//. div(a, b): `a / b` as a function: the quotient, and what is left over, `a - quotient * b`, as a second result
//. the quotient is exact up to 6 digits after the point, then rounded; see `Decimal.precision`
//. > 1 / 4 == 0.25 and 1 / 3 == 0.333333
//. > quotient, rest = 10.00 / 3
fn div(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    undef_pass!(l, r);
    if l.is_number() && r.is_number() {
        return match number::div(&l, &r, vm.num) {
            Some(v) => v.into(),
            None => vm.fail("divide by zero"),
        };
    }
    not_op(vm, "/", &l, &r)
}

fn idiv(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    undef_pass!(l, r);
    if !(l.is_number() && r.is_number()) {
        return not_op(vm, "//", &l, &r);
    }
    if number::to_f64(&r) == 0.0 {
        return vm.fail("divide by zero");
    }
    match number::floor_divmod(&l, &r) {
        Some((q, m)) => Value::Result(gc(vec![q, m])).into(),
        None => vm.fail("divide by zero"),
    }
}

fn fdiv(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    undef_pass!(l, r);
    if l.is_number() && r.is_number() {
        return Value::Float(number::to_f64(&l) / number::to_f64(&r)).into();
    }
    not_op(vm, "/.", &l, &r)
}

fn mod_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    undef_pass!(l, r);
    if !(l.is_number() && r.is_number()) {
        return not_op(vm, "%", &l, &r);
    }
    if number::to_f64(&r) == 0.0 {
        return vm.fail("modulo by zero");
    }
    match number::floor_divmod(&l, &r) {
        Some((_, m)) => m.into(),
        None => vm.fail("modulo by zero"),
    }
}

fn pow(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = arg(args, 0);
    let r = arg(args, 1);
    undef_pass!(l, r);
    if l.is_number() && r.is_number() {
        return match number::pow(&l, &r, vm.num) {
            Ok(v) => v.into(),
            Err(e) => {
                let (a, b) = (print::tl_str(&l), print::tl_str(&r));
                vm.fail(match e {
                    number::PowError::Range => format!("'**' out of range: {} ** {}", a, b),
                    number::PowError::DivZero => format!("divide by zero: {} ** {}", a, b),
                    number::PowError::NoResult => format!("'**' has no number result: {} ** {}", a, b),
                })
            }
        };
    }
    not_op(vm, "**", &l, &r)
}

fn neg(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = arg(args, 0);
    if v.is_undef() {
        return v.into();
    }
    if v.is_number() {
        return number::neg(&v).into();
    }
    vm.fail(format!("'-' is not an operator for: {}", vm.preview(&v)))
}

//. sqrt(x): the square root of `x`; throws if `x` is negative
//. > sqrt(16) == 4
fn sqrt(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = arg(args, 0);
    if v.is_number() {
        return match number::sqrt(&v, vm.num) {
            Some(r) => r.into(),
            None => vm.fail(format!("sqrt of a negative number: {}", print::tl_str(&v))),
        };
    }
    vm.fail(format!("sqrt needs a number, not: {}", vm.preview(&v)))
}

//. bnot(a): `~a` as a function: all bits flipped, of the lowest 32
//. band(a, b): `a & b` as a function: the bits set in both, of the lowest 32; for sets the elements in both
//. bor(a, b): `a | b` as a function: the bits set in either, of the lowest 32; for sets the elements in either
//. bxor(a, b): `a ^ b` as a function: the bits set in exactly one, of the lowest 32
//. lsh(a, n): `a << n` as a function: the bits moved `n` places left, so `a * 2 ** n`
//. rsh(a, n): `a >> n` as a function: the bits moved `n` places right, keeping the sign
//. rrsh(a, n): `a >>> n` as a function: the lowest 32 bits moved `n` places right, filled with zeros
fn bnot(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = arg(args, 0);
    if v.is_undef() {
        return v.into();
    }
    if v.is_number() {
        let x = number::to_i64(&v) as u32;
        return Value::Int((!x) as i64).into();
    }
    vm.fail(format!("'~' is not an operator for: {}", vm.preview(&v)))
}

macro_rules! bit_native {
    ($name:ident, $op:expr, $f:expr) => {
        fn $name(vm: &mut Vm, args: &Gc<Args>) -> Flow {
            let l = arg(args, 0);
            let r = arg(args, 1);
            undef_pass!(l, r);
            if l.is_number() && r.is_number() {
                return Value::Int($f(number::to_i64(&l), number::to_i64(&r))).into();
            }
            if let Some(v) = super::sets::binop($op.chars().next().unwrap(), &l, &r) {
                return v.into();
            }
            not_op(vm, $op, &l, &r)
        }
    };
}
bit_native!(band, "&", |a: i64, b: i64| ((a as u32) & (b as u32)) as i64);
bit_native!(bor, "|", |a: i64, b: i64| ((a as u32) | (b as u32)) as i64);
bit_native!(bxor, "^", |a: i64, b: i64| ((a as u32) ^ (b as u32)) as i64);
bit_native!(lsh, "<<", |a: i64, b: i64| {
    if b <= -64 || b >= 64 {
        0
    } else if b >= 0 {
        ((a as u64) << b) as i64
    } else {
        a >> -b
    }
});
bit_native!(rsh, ">>", |a: i64, b: i64| {
    if b <= -64 || b >= 64 {
        0
    } else if b >= 0 {
        a >> b
    } else {
        ((a as u64) << -b) as i64
    }
});
bit_native!(rrsh, ">>>", |a: i64, b: i64| {
    if !(-64..=64).contains(&b) {
        0
    } else if b >= 0 {
        (a as u32).checked_shr(b as u32).unwrap_or(0) as i64
    } else {
        (a as u32).checked_shl(-b as u32).unwrap_or(0) as i64
    }
});

// ---- strings ----

pub fn string_text(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(f) = vm.text_fallback.clone() {
        if !(0..args.size()).all(|i| args.get(i).is_none_or(crate::natives::boot::is_plain)) {
            return crate::natives::boot::fallback_call(&f, args);
        }
    }
    let parts = || (0..args.size()).filter_map(|i| args.get(i));
    // room for all of it: numbers are short
    let mut s = String::with_capacity(parts().map(|v| v.as_str().map_or(8, |s| s.byte_len())).sum());
    for v in parts() {
        match v {
            Value::Str(part) => s.push_str(part.as_str()),
            v => s.push_str(&print::tl_str(v)),
        }
    }
    Value::string(s).into()
}
fn string_cat(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    string_text(vm, args)
}

//. isUndefined(value): true if there is no value: a missing argument, map key or list index
fn is_undefined(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(args.get(0).is_none_or(|v| v.is_undef())).into()
}
//. isDefined(value): true if there is a value, also when it is null
fn is_defined(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(args.get(0).is_some_and(|v| !v.is_undef())).into()
}

// ---- serializing ----

fn to_repr(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Opaque(crate::heap::gc_opaque(crate::natives::kinds::Buffer::from_bytes(print::to_repr(&arg(args, 0)).into_bytes()))).into()
}

fn from_repr(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    // a Buffer gives up only what the value took (it reads as it parses), the rest stays
    let (bytes, buffer) = match &arg(args, 0) {
        Value::Opaque(o) => match crate::vm::downcast_opaque::<crate::natives::kinds::Buffer>(o) {
            Some(b) => (b.bytes(), Some(b)),
            None => return vm.fail("from_repr requires a Buffer"),
        },
        Value::Str(s) => (s.as_str().as_bytes().to_vec(), None),
        _ => return vm.fail("from_repr requires a Buffer"),
    };
    let mut p = ReprParser { s: &bytes, at: 0 };
    let res = p.parse(0);
    if let Some(b) = buffer {
        *b.read.borrow_mut() += p.at.min(bytes.len());
    }
    match res {
        Some(v) => v.into(),
        None => vm.fail("from_repr input malformed"),
    }
}

const MAX_REPR_DEPTH: usize = 500;

struct ReprParser<'a> {
    s: &'a [u8],
    at: usize,
}
impl<'a> ReprParser<'a> {
    fn peek(&self) -> u8 {
        *self.s.get(self.at).unwrap_or(&0)
    }
    fn ws(&mut self) {
        while self.peek() != 0 && self.peek() <= 32 {
            self.at += 1;
        }
    }
    fn string(&mut self, quote: u8) -> Option<String> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let c = self.peek();
            if c == 0 {
                return None;
            }
            self.at += 1;
            if c == quote {
                break;
            }
            if c == b'\\' {
                let e = self.peek();
                self.at += 1;
                out.push(match e {
                    b'0' => 0,
                    b't' => b'\t',
                    b'n' => b'\n',
                    b'r' => b'\r',
                    c => c,
                });
            } else {
                out.push(c);
            }
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }
    fn key(&mut self) -> Option<Str> {
        self.ws();
        let c = self.peek();
        if c == 0 {
            return None;
        }
        if c == b'"' || c == b'\'' {
            return self.string(c).map(|s| Str::sym(&s));
        }
        let start = self.at;
        while !matches!(self.peek(), 0..=32 | b'=' | b',' | b']' | b'}') {
            self.at += 1;
        }
        Some(Str::sym(std::str::from_utf8(&self.s[start..self.at]).ok()?))
    }
    fn number(&mut self) -> Option<Value> {
        let start = self.at;
        let mut dot = false;
        let mut isfloat = false;
        loop {
            let c = self.peek();
            if c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'e' | b'E') {
                self.at += 1;
                continue;
            }
            if c == b'.' && !dot {
                dot = true;
                self.at += 1;
                continue;
            }
            if c == b'f' && self.at > start {
                isfloat = true;
            }
            break;
        }
        let text = std::str::from_utf8(&self.s[start..self.at]).ok()?;
        if isfloat {
            self.at += 1;
            return Some(Value::Float(text.parse().ok()?));
        }
        if dot {
            return number::parse_decimal(text);
        }
        Some(Value::Int(text.parse::<i64>().ok()? as i32 as i64))
    }
    fn parse(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_REPR_DEPTH {
            return None;
        }
        self.ws();
        match self.peek() {
            b'{' => {
                self.at += 1;
                let mut pairs: Vec<(Str, Value)> = vec![];
                loop {
                    let Some(k) = self.key() else { break };
                    self.ws();
                    if self.peek() != b'=' {
                        return None;
                    }
                    self.at += 1;
                    let v = self.parse(depth + 1)?;
                    match pairs.iter_mut().find(|(pk, _)| pk.ptr_eq(&k)) {
                        Some(p) => p.1 = v,
                        None => pairs.push((k, v)),
                    }
                    self.ws();
                    if self.peek() != b',' {
                        break;
                    }
                    self.at += 1;
                }
                self.ws();
                if self.peek() != b'}' {
                    return None;
                }
                self.at += 1;
                Some(Value::Object(Object::from_pairs(pairs)))
            }
            b'[' => {
                self.at += 1;
                let mut items = vec![];
                loop {
                    self.ws();
                    if self.peek() == b']' {
                        break;
                    }
                    let v = self.parse(depth + 1)?;
                    items.push(v);
                    self.ws();
                    if self.peek() != b',' {
                        break;
                    }
                    self.at += 1;
                }
                self.ws();
                if self.peek() != b']' {
                    return None;
                }
                self.at += 1;
                Some(Value::List(gc(List::new(items))))
            }
            q @ (b'"' | b'\'') => self.string(q).map(Value::string),
            b'n' => {
                self.at += 4;
                Some(Value::Null)
            }
            b'f' => {
                self.at += 5;
                Some(Value::Bool(false))
            }
            b't' => {
                self.at += 4;
                Some(Value::Bool(true))
            }
            b'0'..=b'9' | b'-' | b'+' | b'.' => self.number(),
            _ => None,
        }
    }
}

// ---- base64 ----

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn bytes_of(v: &Value) -> Option<Vec<u8>> {
    match v {
        Value::Str(s) => Some(s.as_str().as_bytes().to_vec()),
        Value::Opaque(o) => crate::vm::downcast_opaque::<crate::natives::kinds::Buffer>(o).map(|b| b.bytes()),
        _ => None,
    }
}

fn base64encode(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    // a String, Bytes or MutableBytes; a Buffer too
    let v = arg(args, 0);
    let Some(data) = bytes_of(&v).or_else(|| super::buffers::bytes_data(&v)) else {
        return vm.fail("expected a String or Bytes");
    };
    Value::string(base64(&data)).into()
}

/// data in base64, with padding
pub fn base64(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// the value of a base64 character: 64 for none, 128 for the padding (`=` or `.`)
fn b64_value(c: u8) -> u8 {
    match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        b'=' | b'.' => 128,
        _ => 64,
    }
}

/// _base64decode(text): groups of 4, padding only at the end
fn base64decode(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(data) = bytes_of(&arg(args, 0)) else { return vm.fail("expect a String") };
    let len = data.len();
    if len == 0 {
        return Value::str("").into();
    }
    if len % 4 != 0 {
        return vm.fail("invalid base64");
    }
    let padding = (b64_value(data[len - 1]) == 128) as usize + (b64_value(data[len - 2]) == 128) as usize;
    if padding == 2 && data[len - 1] != data[len - 2] {
        return vm.fail("invalid base64");
    }
    let outlen = len * 3 / 4 - padding;
    let mut out = Vec::with_capacity(outlen + 3);
    for (k, group) in data.chunks(4).enumerate() {
        let d: Vec<u8> = group.iter().map(|c| b64_value(*c)).collect();
        let or = d[0] | d[1] | d[2] | d[3];
        // the last group may have the padding
        let bad = if (k + 1) * 4 < len { or & 0xC0 != 0 } else { or & 0x40 != 0 };
        if bad {
            return vm.fail("invalid base64");
        }
        out.push(d[0] << 2 | d[1] >> 4);
        out.push(d[1] << 4 | d[2] >> 2);
        out.push(d[2] << 6 | d[3]);
    }
    out.truncate(outlen);
    Value::string(String::from_utf8_lossy(&out).into_owned()).into()
}

fn url_unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~')
}

/// _urlencode(text): all but letters, digits and `-_.~` as %XX
fn urlencode(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::Str(s) = arg(args, 0) else { return vm.fail("expect a String") };
    let mut out = String::new();
    for &c in s.as_str().as_bytes() {
        if url_unreserved(c) {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{:02X}", c));
        }
    }
    Value::string(out).into()
}

/// _urldecode(text): %XX as the character, leaving out control characters and non ascii ones
fn urldecode(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::Str(s) = arg(args, 0) else { return vm.fail("expect a String") };
    let d = s.as_str().as_bytes();
    if !d.contains(&b'%') {
        return Value::Str(s).into();
    }
    let hex = |c: u8| (c as char).to_digit(16).map(|v| v as u8);
    let mut out = vec![];
    let mut i = 0;
    while i < d.len() {
        if d[i] != b'%' {
            out.push(d[i]);
            i += 1;
            continue;
        }
        if i + 2 >= d.len() {
            break;
        }
        let (Some(h), Some(l)) = (hex(d[i + 1]), hex(d[i + 2])) else {
            // the % is dropped, what follows is read as is
            i += 1;
            continue;
        };
        i += 3;
        let c = h * 16 + l;
        if (c < 32 && c != b'\n' && c != b'\r' && c != b'\t') || c > 127 {
            continue;
        }
        out.push(c);
    }
    Value::string(String::from_utf8_lossy(&out).into_owned()).into()
}

pub fn tl_text(v: &Value) -> String {
    tl_str(v)
}

//. assert(condition, *message): throw an error if the condition is false, null or undefined
//. the error shows its code and the values compared, then the message as `print` writes it, evaluated only then
//. it checks one condition: join more with `and`; a call with a block needs parentheses: `assert(f(x): ...)`
//. > assert x > 0, "x must be positive, not", x
//
// The compiler makes `_assert(code, check, &message)` of it (assertCall in modules/compiler.tl), so
// this only runs when assert is used as a value, or for what is wrong with a call of it.
fn assert(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if args.block().is_some() {
        return vm.fail("assert was given a block, so it checks nothing: the block goes to assert, not to the call before the ':'; write assert(call: block)");
    }
    let Some(v) = args.get(0) else { return vm.fail("assert needs a condition") };
    if v.truthy() {
        return Value::Null.into();
    }
    let text = match args.named("string") {
        Some(Value::Str(s)) => s.to_string(),
        _ => crate::preview::preview(v),
    };
    let message: Vec<String> = args.positional()[1..].iter().map(|v| print::text_of(v).to_string()).collect();
    let undef = Some(v.clone()).filter(|v| v.is_undef());
    let failed = AssertFrame { code: condition_code(&text, !message.is_empty()), shown: String::new(), undef, message: None };
    Flow::Throw(failed.failure(vm, &message.join(" ")))
}

/// the code of the condition in the code of all arguments of an assert, on one line
fn condition_code(text: &str, has_message: bool) -> String {
    let mut end = text.len();
    if has_message {
        let (mut depth, mut quote, mut escaped) = (0, None, false);
        for (i, c) in text.char_indices() {
            match quote {
                Some(_) if escaped => escaped = false,
                Some(_) if c == '\\' => escaped = true,
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None => match c {
                    '"' | '\'' => quote = Some(c),
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    ',' if depth == 0 => {
                        end = i;
                        break;
                    }
                    _ => {}
                },
            }
        }
    }
    let line = text[..end].lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(ASSERT_PREVIEW) {
        Some((at, _)) => format!("{}...", &line[..at]),
        None => line,
    }
}

/// how much of the code and of each value a failing assert shows
const ASSERT_PREVIEW: usize = 200;

/// a failed assert: evaluates its message, then throws
struct AssertFrame {
    code: String,
    shown: String,
    undef: Option<Value>,
    message: Option<Value>,
}
impl AssertFrame {
    fn failure(&self, vm: &mut Vm, message: &str) -> Value {
        let mut msg = format!("Assertion Failed: {}", self.code);
        if let Some(Value::Undef(u)) = &self.undef {
            match u.cause() {
                Some(why) => msg.push_str(&format!(" (undefined: {})", why.text())),
                None => msg.push_str(" (undefined)"),
            }
        }
        for line in self.shown.lines().chain(message.lines()) {
            msg.push_str("\n  ");
            msg.push_str(line);
        }
        match &self.undef {
            Some(u) => vm.undefined_error_as(msg, u),
            None => vm.error(msg),
        }
    }
}
impl NativeFrame for AssertFrame {
    fn name(&self) -> &str {
        "assert"
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        match self.message.take() {
            Some(m) => Step::Call(gc(Args::new(m, vec![]))),
            None => Step::Throw(self.failure(vm, print::text_of(&value).as_str())),
        }
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.values(self.undef.iter().chain(self.message.iter()));
    }
    fn hidden(&self) -> bool {
        true
    }
}

/// _assert(code, check, &message): throw when check, what one of the _check natives gave, is not null
fn assert_check(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let check = arg(args, 1);
    if check.is_null() {
        return Value::Null.into();
    }
    let message = args.get(2).cloned();
    let code = condition_code(print::text_of(&arg(args, 0)).as_str(), message.is_some());
    let shown = if check.is_undef() { String::new() } else { print::text_of(&check).to_string() };
    let mut failed = AssertFrame { code, shown, undef: Some(check).filter(|v| v.is_undef()), message };
    match &failed.message {
        Some(Value::Lazy(_)) => Flow::Push(Box::new(failed)),
        m => {
            let text = m.as_ref().map_or(String::new(), |m| match m {
                Value::LazyData(d) => print::text_of(d).to_string(),
                m => print::text_of(m).to_string(),
            });
            failed.message = None;
            Flow::Throw(failed.failure(vm, &text))
        }
    }
}

// What a condition comes to, for _assert: null when it holds, undefined when it is that, else a String
// that shows its values.

fn shown(v: &Value) -> String {
    crate::preview::preview_upto(v, ASSERT_PREVIEW)
}

/// _check(op, left, right, negate): `left op right`, or `not (left op right)`
fn check(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let op = print::text_of(&arg(args, 0));
    let native = match op.as_str() {
        "==" => eq,
        "!=" => neq,
        "<" => lt,
        "<=" => lte,
        ">" => gt,
        ">=" => gte,
        _ => return vm.fail("_check: unknown operator"),
    };
    let (l, r) = (arg(args, 1), arg(args, 2));
    match native(vm, &gc(Args::new(Value::Null, vec![l.clone(), r.clone()]))) {
        Flow::Value(v) if v.truthy() != arg(args, 3).truthy() => Value::Null.into(),
        Flow::Value(_) => Value::string(format!("{} {} {}", shown(&l), op, shown(&r))).into(),
        thrown => thrown,
    }
}

/// _check_value(value, name, negate, only): any other condition; name is its code when short, or null;
/// only: it is all there is to the assert, then true or false says nothing new
fn check_value(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = arg(args, 0);
    let negate = arg(args, 2).truthy();
    if v.truthy() != negate {
        return Value::Null.into();
    }
    if v.is_undef() {
        return v.into();
    }
    Value::string(match args.get(1) {
        _ if matches!(v, Value::Bool(_)) && arg(args, 3).truthy() => String::new(),
        Some(Value::Str(name)) => format!("{} is {}", name, shown(&v)),
        _ => format!("it is {}", shown(&v)),
    })
    .into()
}

/// _check_isa(value, class, code, negate, isa): `value isa class`, code that of the class; isa is hotel code
fn check_isa(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Flow::Push(Box::new(CheckIsaFrame { args: args.clone(), called: false }))
}
struct CheckIsaFrame {
    args: Gc<Args>,
    called: bool,
}
impl NativeFrame for CheckIsaFrame {
    fn name(&self) -> &str {
        "isa"
    }
    fn resume(&mut self, _vm: &mut Vm, value: Value) -> Step {
        let v = arg(&self.args, 0);
        if !self.called {
            self.called = true;
            return Step::Call(gc(Args::new(arg(&self.args, 4), vec![v, arg(&self.args, 1)])));
        }
        if value.truthy() != arg(&self.args, 3).truthy() {
            return Step::Done(Value::Null);
        }
        let class = match arg(&self.args, 2) {
            Value::Str(s) => s.to_string(),
            _ => shown(&arg(&self.args, 1)),
        };
        Step::Done(Value::string(format!("{} isa {}", shown(&v), class)))
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.args);
    }
}

/// _check_and(check, &check): the first that does not hold
fn check_and(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match arg(args, 0) {
        Value::Null => force(vm, arg(args, 1)),
        failed => failed.into(),
    }
}

/// _check_or(check, &check): all of them when none holds
fn check_or(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match arg(args, 0) {
        Value::Null => Value::Null.into(),
        left => Flow::Push(Box::new(CheckOrFrame { left, right: Some(arg(args, 1)) })),
    }
}
struct CheckOrFrame {
    left: Value,
    right: Option<Value>,
}
impl NativeFrame for CheckOrFrame {
    fn name(&self) -> &str {
        "or"
    }
    fn resume(&mut self, _vm: &mut Vm, value: Value) -> Step {
        if let Some(right) = self.right.take() {
            return Step::Call(gc(Args::new(right, vec![])));
        }
        if value.is_null() || value.is_undef() {
            return Step::Done(value);
        }
        let parts = [if self.left.is_undef() { "undefined".into() } else { print::text_of(&self.left).to_string() }, print::text_of(&value).to_string()];
        Step::Done(Value::string(parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(", ")))
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.values(self.right.iter().chain([&self.left]));
    }
}
