// The object natives of object.c of the C VM that do not need user classes (those are not in
// the Rust VM yet: nothing is a user object or user class).

use crate::args::Args;
use crate::heap::Gc;
use crate::value::Value;
use crate::vm::{Flow, Vm};

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_settable", settable),
        ("_same", same),
        ("_type_name", type_name),
        ("_is_user_object", |_, _| Value::Bool(false).into()),
        ("isMutableObject", |_, _| Value::Bool(false).into()),
        ("isUserClass", |_, _| Value::Bool(false).into()),
        ("_isa", isa),
    ]);
}

/// the name C gives a kind of value
pub fn type_name_of(v: &Value) -> &'static str {
    match v.kind_name() {
        "Symbol" => "String",
        "Num" => "Number",
        n => n,
    }
}

/// _settable(x): x, when `x[k] = v` can set an element of it; throws for values that cannot change
fn settable(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    let kind = match &v {
        Value::List(_) => Some(("List", "; make it with .mutable or List.mutable()")),
        Value::Map(_) => Some(("Map", "; make it with .mutable or Map.mutable()")),
        Value::Set(_) => Some(("Set", "")),
        Value::Str(_) => Some(("String", "")),
        Value::Opaque(o) if o.kind_name() == "Bytes" => Some(("Bytes", "; make it with .mutable or Bytes.mutable()")),
        _ => None,
    };
    if let Some((kind, how)) = kind {
        let p = vm.preview(&v);
        return vm.fail(format!("cannot set an element of {}: a {} cannot change{}", p, kind, how));
    }
    if let Value::Object(_) = v {
        let p = vm.preview(&v);
        return vm.fail(format!("cannot set a key of {}: it cannot change; use Object.set(o, {{x=v}}), or a Map.mutable", p));
    }
    v.into()
}

fn same(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(args.arg(0).same(&args.arg(1))).into()
}

fn type_name(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.get(0) {
        None => Value::Null.into(),
        Some(Value::Class(c)) => Value::Str(c.name.clone()).into(),
        Some(v) => Value::str(type_name_of(v)).into(),
    }
}

fn isa(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if !matches!(args.get(0), Some(Value::Class(_))) {
        return vm.fail("isa expects a class as first argument");
    }
    Value::Bool(false).into()
}
