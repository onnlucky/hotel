// Frames of module code as values: `compiler.load(...).frame` gives a frame
// that has not run yet; it runs once (here, or in a task), and its locals can be read after. A frame
// can continue from an earlier one (`link`), taking its values: the REPL and eval(frame=...).
// Also the natives that list and swap the code of a module, for the live editor.

use std::cell::Cell;

use crate::args::Args;
use crate::code::{Closure, Code, Module};
use crate::collections::Object;
use crate::env::Env;
use crate::heap::{gc, Gc};
use crate::value::Value;
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

pub struct FrameValue {
    pub closure: Gc<Closure>,
    pub args: Gc<Args>,
    pub env: Gc<Env>,
    pub ran: Cell<bool>,
}

impl FrameValue {
    /// whether the local at is a var
    pub fn is_var(&self, at: usize) -> bool {
        self.closure.code.localvars.as_ref().is_some_and(|l| l.items.get(at).is_some_and(|v| v.truthy()))
    }
}

impl Opaque for FrameValue {
    fn kind_name(&self) -> &'static str {
        "Frame"
    }
    fn to_text(&self, v: &Value) -> String {
        format!("<Frame@{}>", crate::print::addr_text(v))
    }
}

pub fn frame_of(v: Option<&Value>) -> Option<Gc<FrameValue>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<FrameValue>(o),
        _ => None,
    }
}

fn module_of(v: Option<&Value>) -> Option<Gc<Module>> {
    match v? {
        Value::Module(m) => Some(m.clone()),
        _ => None,
    }
}

fn code_of(v: Option<&Value>) -> Option<Gc<Code>> {
    match v? {
        Value::Code(c) => Some(c.clone()),
        _ => None,
    }
}

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_module_frame", module_frame),
        ("_frame_find", frame_find),
        ("_module_codes", module_codes),
        ("_module_code_at", module_code_at),
        ("_closure_with_code", closure_with_code),
    ]);
}

/// _frame_find(frame, name): where the last local called name is in frame, its type ("var" or null) and
/// value; null when it has none
fn frame_find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = frame_of(args.get(0)) else { return vm.fail("expected a frame") };
    let Some(Value::Str(name)) = args.get(1) else { return vm.fail("expected a name") };
    let names = f.env.names();
    let Some(at) = names.iter().rposition(|n| matches!(n, Value::Str(s) if s.ptr_eq(name) || s.as_str() == name.as_str()))
    else {
        return Value::Null.into();
    };
    let ty = if f.is_var(at) { Value::sym("var") } else { Value::Null };
    let value = f.env.get_var(at).unwrap_or(Value::Null);
    Value::Result(gc(vec![Value::Int(at as i64 + 1), ty, value])).into()
}

/// _module_frame(module, args, link): a frame that runs the body of module, continuing from frame
/// link (taking its values) when given
fn module_frame(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = module_of(args.get(0)) else { return vm.fail("run requires a module") };
    let mut call = match args.get(1) {
        None | Some(Value::Null) => Args::new(Value::Null, vec![]),
        Some(Value::Args(a)) => (**a).clone(),
        _ => return vm.fail("frame requires Args as args[2]"),
    };
    let closure = gc(Closure { code: m.body.clone(), env: None });
    call.fn_ = Value::Closure(closure.clone());
    call.target = None;
    call.method = None;
    let call = gc(call);
    let env = Env::new(m.body.localnames.items.len(), None, Some(call.clone()));
    if let Some(link) = frame_of(args.get(2)) {
        env.link_to(&link.env, m.body.localvars.as_ref());
    }
    let f = FrameValue { closure, args: call, env, ran: Cell::new(false) };
    Value::Opaque(crate::heap::gc_opaque(f)).into()
}

//. Frame.run: run the code of this frame and return its result; possible only once
/// run(task): run the frame, here or in task (once)
pub fn frame_run(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = frame_of(args.target.as_ref()) else { return vm.fail("run requires a frame") };
    if f.ran.replace(true) {
        return vm.fail("cannot reuse frames");
    }
    match args.get(0) {
        None | Some(Value::Null) => vm.push_frame_value(&f),
        Some(Value::Opaque(o)) => {
            let Some(task) = downcast_opaque::<crate::task::Task>(o) else { return vm.fail("expected a Task") };
            if task.state.get() != crate::task::TaskState::Init {
                return vm.fail("cannot reuse a task");
            }
            vm.start_task(&task, crate::task::Start::Frame(f));
            Value::Null.into()
        }
        Some(_) => vm.fail("expected a Task"),
    }
}

//. Frame.locals: the names assigned in this frame with their values, as an object
//. > f = "x = 10".eval(frame=true); f.run; f.locals.x == 10
pub fn frame_locals(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = frame_of(args.target.as_ref()) else { return vm.fail("expected a frame") };
    let mut pairs = vec![];
    for (i, name) in f.env.names().iter().enumerate() {
        let Some(n) = name.as_str().filter(|s| s.is_sym()) else { continue };
        if let Some(v) = f.env.get_var(i) {
            if !pairs.iter().any(|(k, _): &(crate::value::Sym, Value)| k.ptr_eq(n)) {
                pairs.push((n.clone(), v));
            }
        }
    }
    Value::Object(Object::from_pairs(pairs)).into()
}

//. Frame.size: how many values the frame holds
pub fn frame_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = frame_of(args.target.as_ref()) else { return vm.fail("expected a frame") };
    Value::Int(f.env.size() as i64).into()
}

//. Frame.get(index): the value at `index`, and as further results its name, type and position
pub fn frame_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = frame_of(args.target.as_ref()) else { return vm.fail("expected a frame") };
    let Some(at) = super::kinds::at_offset(args.get(0), f.env.size()) else { return Value::undef().into() };
    let value = f.env.get_var(at).unwrap_or(Value::Null);
    let name = f.env.names().get(at).cloned().unwrap_or(Value::Null);
    let ty = if f.is_var(at) { Value::sym("var") } else { Value::Null };
    Value::Result(gc(vec![value, name, ty, Value::Null])).into()
}

//. Frame.allStored: true if the last statement of the code is an assignment, so it gives nothing new to show
//. > "x = 10".eval(frame=true).allStored == true
pub fn frame_all_stored(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    use crate::code::*;
    let Some(f) = frame_of(args.target.as_ref()) else { return vm.fail("run requires a frame") };
    let ops = &f.closure.code.ops;
    let op = if ops.len() >= 3 { ops[ops.len() - 3] } else { 0 };
    let stored = matches!(op, OP_STORE | OP_RSTORE | OP_VSTORE | OP_VRSTORE | OP_EVSTORE | OP_EVRSTORE);
    Value::Bool(stored).into()
}

// _module_codes(module): the code of all functions and blocks of a module (compiler.load(...).module),
// as [[code, offset, statements, main]]: offset where it starts in the source, statements how many
// it has (OP_STMTs), main true for the code of the module itself
fn module_codes(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = module_of(args.get(0)) else { return vm.fail("expect a module as args[1]") };
    let mut res = vec![];
    let mut had_body = false;
    let all = m.data.iter().cloned().chain(std::iter::once(Value::Code(m.body.clone())));
    for v in all {
        let Value::Code(c) = v else { continue };
        let main = Gc::ptr_eq(&c, &m.body);
        if main {
            if had_body {
                continue;
            }
            had_body = true;
        }
        let offset = c.debug.offset.clone();
        let n = c.nstmts() as i64;
        res.push(Value::list(vec![Value::Code(c), offset, Value::Int(n), Value::Bool(main)]));
    }
    Value::list(res).into()
}

// _module_code_at(module, offset): the code of the function or block of module that starts at
// offset in its source (see the debuginfo the compiler writes), or null
fn module_code_at(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = module_of(args.get(0)) else { return vm.fail("expect a module as args[1]") };
    let Some(Value::Int(offset)) = args.get(1) else { return vm.fail("expect an offset as args[2]") };
    for v in m.data.iter() {
        if let Value::Code(c) = v {
            if !Gc::ptr_eq(c, &m.body) && matches!(c.debug.offset, Value::Int(o) if o == *offset) {
                return v.clone().into();
            }
        }
    }
    Value::Null.into()
}

// _closure_with_code(fn, code): a function that runs code (see _module_code_at) in the scope fn
// runs in: the names around it are those of fn; code must be compiled in a scope laid out the
// same (the live editor recompiles the statement a function is in, changed only inside it)
fn closure_with_code(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Closure(f)) = args.get(0) else { return vm.fail("expect a function as args[1]") };
    let Some(code) = code_of(args.get(1)) else { return vm.fail("expect code as args[2]") };
    Value::Closure(gc(Closure { code, env: f.env.clone() })).into()
}

impl crate::heap::Trace for FrameValue {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.closure);
        t.gc(&self.args);
        t.gc(&self.env);
    }
}
