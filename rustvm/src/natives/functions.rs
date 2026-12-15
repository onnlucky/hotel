// The methods of functions, lazy arguments and natives (bcode.c and call.c of the C VM).

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::value::{Str, Value};
use crate::vm::{Flow, Vm};

/// fn.call(args, this=, method=): call a function with an Args, as it was called
pub fn closure_call(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f @ Value::Closure(_)) = args.target.clone() else { return vm.fail(".call expects a Function as this") };
    let from = match args.get(0) {
        None => Args::empty(),
        Some(Value::Args(a)) => a.clone(),
        Some(v) => return vm.fail(format!(".call expects an Args or nothing, not: {}", crate::print::tl_str(v))),
    };
    let target = args.named("this").cloned();
    let method = match args.named("method") {
        Some(Value::Str(s)) => Some(Str::sym(s.as_str())),
        _ => None,
    };
    let mut call = Args::from(&from, f, None, None);
    if target.is_some() || method.is_some() {
        call.target = target;
        call.method = method;
    }
    Flow::Call(gc(call))
}

fn code_of(args: &Args) -> Option<Gc<crate::code::Code>> {
    match &args.target {
        Some(Value::Closure(c)) => Some(c.code.clone()),
        _ => None,
    }
}

pub fn closure_name(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match code_of(args).and_then(|c| c.name().cloned()) {
        Some(n) => Value::Str(n).into(),
        None => Value::Null.into(),
    }
}
pub fn closure_file(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match code_of(args) {
        Some(c) => Value::Str(c.module().name.clone()).into(),
        None => Value::Null.into(),
    }
}
pub fn closure_line(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match code_of(args) {
        Some(c) => c.debug.line.clone().into(),
        None => Value::Null.into(),
    }
}
pub fn closure_args(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match code_of(args) {
        Some(c) => Value::List(c.argspec.clone()).into(),
        None => Value::Null.into(),
    }
}

/// lazy.call: evaluate a lazy argument
pub fn lazy_call(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.target.clone().unwrap_or(Value::Null);
    match &v {
        Value::LazyData(d) => (**d).clone().into(),
        _ => Flow::Call(gc(Args::new(v, vec![]))),
    }
}

/// native.call(args*): call a native with these arguments
pub fn native_call(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let f = args.target.clone().unwrap_or(Value::Null);
    Flow::Call(gc(Args::from(args, f, None, None)))
}
