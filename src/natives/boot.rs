// The natives the boot script (modules/init.tl) needs to build the std lib: installing globals and
// methods, the fallbacks of print and "$x", and the is* checks.

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::print;
use crate::value::{Str, Value};
use crate::vm::{Flow, Vm};

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_install", install_),
        ("_install_global", install_global),
        ("_install_constructor", install_constructor),
        ("_install_method", install_method),
        ("_install_static", install_static),
        ("_set_text_fallback", set_text_fallback),
        ("_set_print_fallback", set_print_fallback),
        ("_set_exitcode", set_exitcode),
        ("print", print_),
        ("show", print_),
        ("type", type_),
        ("isNull", |_, a| is(a, |v| matches!(v, Value::Null))),
        ("isBool", |_, a| is(a, |v| matches!(v, Value::Bool(_)))),
        ("isInt", |_, a| is(a, |v| matches!(v, Value::Int(_) | Value::Big(_)))),
        ("isFloat", |_, a| is(a, |v| matches!(v, Value::Float(_)))),
        ("isBignum", |_, a| is(a, |v| matches!(v, Value::Big(_)))),
        ("isDecimal", |_, a| is(a, |v| matches!(v, Value::Dec(_)))),
        ("isNumber", |_, a| is(a, |v| matches!(v, Value::Int(_) | Value::Big(_) | Value::Float(_) | Value::Dec(_)))),
        ("isString", |_, a| is(a, |v| matches!(v, Value::Str(_)))),
        ("isList", |_, a| is(a, |v| matches!(v, Value::List(_)))),
        ("isObject", |_, a| is(a, |v| matches!(v, Value::Object(_)))),
        ("isFunction", |_, a| is(a, |v| matches!(v, Value::Closure(_)))),
        ("isFrame", |_, a| is(a, |v| opaque_is(v, "Frame"))),
        ("isSet", |_, a| is(a, |v| matches!(v, Value::Set(_)))),
        ("isMap", |_, a| is(a, |v| matches!(v, Value::Map(_)))),
        ("isBytes", |_, a| is(a, |v| opaque_is(v, "Bytes"))),
        ("isBin", |_, a| is(a, |v| opaque_is(v, "Bytes"))),
        ("isMutableBytes", |_, a| is(a, |v| opaque_is(v, "MutableBytes"))),
        ("isArray", |_, a| is(a, |v| matches!(v, Value::MList(_)))),
        ("isMutableList", |_, a| is(a, |v| matches!(v, Value::MList(_)))),
        ("isHashMap", |_, a| is(a, |v| matches!(v, Value::MMap(_)))),
        ("isMutableMap", |_, a| is(a, |v| matches!(v, Value::MMap(_)))),
        ("isMutableSet", |_, a| is(a, |v| matches!(v, Value::MSet(_)))),
        ("isBuffer", |_, a| is(a, |v| opaque_is(v, "Buffer"))),
        ("isRegex", |_, a| is(a, |v| opaque_is(v, "Regex"))),
    ]);
}

//. isNull(value): true if the value is `null`
//. isBool(value): true if the value is `true` or `false`
//. isNumber(value): true if the value is a number of any kind: whole, decimal or float
//. isInt(value): true if the value is a whole number of any size; `1.0` is a decimal
//. isBignum(value): true if the value is a whole number too big for 64 bits
//. isDecimal(value): true if the value is an exact number with a point, like `1.5` and `1.0`
//. isFloat(value): true if the value is a binary floating point number, like `1.5f`
//. isString(value): true if the value is a string
//. isList(value): true if the value is a list; for a mutable one use `isMutableList`
//. isSet(value): true if the value is a set; for a mutable one use `isMutableSet`
//. isMap(value): true if the value is a map; for a mutable one use `isMutableMap`
//. isBytes(value): true if the value is a `Bytes`; for a mutable one use `isMutableBytes`
//. isMutableList(value): true if the value is a `MutableList`
//. isMutableSet(value): true if the value is a `MutableSet`
//. isMutableMap(value): true if the value is a `MutableMap`
//. isMutableBytes(value): true if the value is a `MutableBytes`
//. isObject(value): true if the value is a value object, like `{x=1}`; false for objects of a class
//. isFunction(value): true if the value is a function written in hotel; false for built-in ones like `print`
//. isBuffer(value): true if the value is a `Buffer`
//. isRegex(value): true if the value is a `Regex`
//. isFrame(value): true if the value is a `Frame`
//. isArray(value): the old name of `isMutableList`
//. isHashMap(value): the old name of `isMutableMap`
//. isBin(value): the old name of `isBytes`
fn is(args: &Gc<Args>, f: fn(&Value) -> bool) -> Flow {
    Value::Bool(args.get(0).map(f).unwrap_or(false)).into()
}

fn opaque_is(v: &Value, kind: &str) -> bool {
    matches!(v, Value::Opaque(o) if o.kind_name() == kind)
}

fn sym_arg(v: Option<&Value>) -> Option<Str> {
    match v {
        Some(Value::Str(s)) => Some(Str::sym(s.as_str())),
        _ => None,
    }
}

/// _install(object, name, value): set a field of an object that has one of that name
fn install_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("expected a Map") };
    let Some(sym) = sym_arg(args.get(1)) else { return vm.fail("expected a Sym") };
    let Some(v) = args.get(2) else { return vm.fail("expected a Value") };
    if !o.set_in_place(&sym, v.clone()) {
        return vm.fail(format!("cannot install '{}': the object has no such field", sym));
    }
    Value::Null.into()
}

/// _install_global(name, value, keep=false): a global from now on, also for the boot module itself;
/// with keep, a global the VM has already (a native that does the same, faster) stays
fn install_global(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(name)) = args.get(0) else { return vm.fail("expected a String") };
    let Some(v) = args.get(1) else { return vm.fail("expected a Value") };
    if args.named("keep").map_or(false, |k| k.truthy()) && vm.get_global(name.as_str()).is_some() {
        return Value::Null.into();
    }
    let sym = Str::sym(name.as_str());
    vm.global(sym.as_str(), v.clone());
    if let Some(m) = vm.init_module.clone() {
        if let Some(i) = m.links.iter().position(|l| l.ptr_eq(&sym)) {
            m.linked.borrow_mut()[i] = v.clone();
        }
    }
    Value::Null.into()
}

fn install_constructor(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Class(cls)) = args.get(0) else { return vm.fail("expected a Class") };
    let Some(v) = args.get(1) else { return vm.fail("expected a Value") };
    *cls.constructor.borrow_mut() = Some(v.clone());
    Value::Null.into()
}

fn install_method(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Class(cls)) = args.get(0) else { return vm.fail("expected a Class") };
    let Some(sym) = sym_arg(args.get(1)) else { return vm.fail("expected a Sym") };
    let Some(v) = args.get(2) else { return vm.fail("expected a Value") };
    let methods = cls.methods.borrow().clone();
    if !methods.set_in_place(&sym, v.clone()) {
        *cls.methods.borrow_mut() = methods.set(&sym, v.clone());
    }
    Value::Null.into()
}

/// _install_static(class, name, value): a static method of a native class (List.fill)
fn install_static(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Class(cls)) = args.get(0) else { return vm.fail("expected a Class") };
    let Some(sym) = sym_arg(args.get(1)) else { return vm.fail("expected a Sym") };
    let Some(v) = args.get(2) else { return vm.fail("expected a Value") };
    let statics = cls.statics.borrow().clone();
    if !statics.set_in_place(&sym, v.clone()) {
        *cls.statics.borrow_mut() = statics.set(&sym, v.clone());
    }
    Value::Null.into()
}

fn fallback_arg(args: &Args) -> Option<Value> {
    args.get(0).cloned().or_else(|| args.block().cloned())
}

fn set_text_fallback(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    vm.text_fallback = fallback_arg(args);
    Value::Null.into()
}

fn set_print_fallback(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    vm.print_fallback = fallback_arg(args);
    Value::Null.into()
}

fn set_exitcode(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let code = match args.get(0) {
        Some(Value::Int(i)) => *i as i32,
        _ => 0,
    };
    _vm.exit_code = Some(code);
    Value::Null.into()
}

/// written natively by print and "$x"; anything else goes to the hotel fallback
pub fn is_plain(v: &Value) -> bool {
    matches!(
        v,
        Value::Str(_) | Value::Int(_) | Value::Big(_) | Value::Float(_) | Value::Dec(_) | Value::Bool(_) | Value::Null | Value::Undef(_)
    )
}

/// the call of a fallback with the arguments of this call
pub fn fallback_call(f: &Value, args: &Args) -> Flow {
    Flow::Call(gc(Args::from(args, f.clone(), None, None)))
}

//. print(*values, sep=" ", begin="", end="\n"): write the values as text, with a space between them and a new line after
//. [sep] what to write between the values
//. [begin] [end] what to write before the first and after the last value
//. > print "x", [1, 2], sep=": "  #. x: [1, 2]
//
//. show(*values): open an inspector on the values in the live editor, or draw a `Canvas`; elsewhere the same as `print`
fn print_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let opts = [args.named("sep").cloned(), args.named("begin").cloned(), args.named("end").cloned()];
    if let Some(f) = vm.print_fallback.clone() {
        let plain = opts.iter().all(|o| o.as_ref().map(is_plain).unwrap_or(true))
            && (0..args.size()).all(|i| is_plain(&args.arg(i)));
        if !plain {
            return fallback_call(&f, args);
        }
    }
    let opt = |o: &Option<Value>, default: &str| -> String {
        match o {
            None | Some(Value::Undef(_)) => default.to_string(),
            Some(v) if v.truthy() => print::text_of(v).as_str().to_string(),
            Some(_) => String::new(),
        }
    };
    let sep = opt(&opts[0], " ");
    let begin = opt(&opts[1], "");
    let end = opt(&opts[2], "\n");
    let mut s = begin;
    for i in 0..args.size() {
        if i > 0 {
            s.push_str(&sep);
        }
        s.push_str(print::text_of(&args.arg(i)).as_str());
    }
    s.push_str(&end);
    vm.write_out(&s);
    vm.flush();
    Value::Null.into()
}

//. type(value): the class or methods of a value; to test for one use `isString(value)` and the like
/// type(v): the class of a value
fn type_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    match vm.class_for(&v) {
        Some(c) => Value::Class(c).into(),
        None => match vm.kind_of(&v).and_then(|k| k.klass.borrow().clone()) {
            Some(k) => Value::Object(k).into(),
            None => Value::Null.into(),
        },
    }
}
