// The natives of user classes: `_class` makes one from what the compiler
// gives it, `_extend`, `_setfield` and `_seal` build an object in its constructor, `_super`,
// `_isa`, and what the live editor and the REPL ask of classes and objects.

use crate::args::Args;
use crate::collections::{List, MMap};
use crate::heap::{gc, Gc};
use crate::userclass::{UserClass, UserObject};
use crate::value::{Sym, Value};
use crate::vm::{Flow, Vm};

thread_local! {
    static SET: Value = {
        let n = Vm::native_fn("_set", uobj_set);
        n.leaf.set(true);
        Value::Native(n)
    };
    static UNSET: Value = Value::Native(Vm::native_fn("_unset", uobj_unset));
}

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_class", class_new),
        ("_extend", extend),
        ("_super", super_),
        ("_isa", isa),
        ("isUserClass", is_user_class),
        ("_is_user_object", is_user_object),
        ("isMutableObject", is_mutable_object),
        ("_class_members", class_members),
        ("_fields_of", fields_of),
        ("_constructor_args", constructor_args),
        ("_call_with_args", call_with_args),
    ]);
    // the value may be undefined: it throws itself, naming the field
    let n = vm.native("_setfield", setfield);
    n.undef.set(0x4);
    // (the interpreter does these itself when it can)
    n.op.set(crate::vm::OP_IS_SETFIELD);
    vm.native("_seal", seal).op.set(crate::vm::OP_IS_SEAL);
}

/// whether name is a sealed, non-var, non-callable field on o (pure immutable field read)
pub fn is_immutable_field(o: &Gc<UserObject>, name: &Sym, vm: &Vm) -> bool {
    if !o.sealed.get() {
        return false;
    }
    if o.cls.method(name).is_some() {
        return false;
    }
    let Some(i) = o.cls.slot(name) else { return false };
    if o.cls.var[i] {
        return false;
    }
    o.get(i).is_some_and(|v| !vm.is_callable(&v))
}

/// a method or field of a user object: methods first
pub fn resolve(o: &Gc<UserObject>, name: &Sym) -> Option<Value> {
    let slot = o.cls.slot(name);
    if !slot.is_some_and(|i| !o.cls.covered[i]) {
        if let Some(m) = o.cls.method(name) {
            return Some(m);
        }
    }
    match slot {
        Some(i) => Some(o.get(i).unwrap_or_else(|| UNSET.with(|u| u.clone()))),
        None if name.as_str() == "_set" => Some(SET.with(|s| s.clone())),
        None => None,
    }
}

/// the call of the constructor of cls: args (class, ...) and a new object as this; it is call
/// itself, changed, when nothing else holds that
pub fn construct(cls: &Gc<UserClass>, mut call: Gc<Args>) -> Gc<Args> {
    let mut a = match Gc::get_mut_acyclic(&mut call) {
        Some(_) => call,
        None => gc((*call).clone()),
    };
    let to = Gc::get_mut_acyclic(&mut a).expect("new Args is shared");
    to.data.insert(0, Value::UClass(cls.clone()));
    if let Some(names) = &to.names {
        let mut n = Vec::with_capacity(names.items.len() + 1);
        n.push(Value::Null);
        n.extend(names.items.iter().cloned());
        to.names = Some(gc(List::new(n)));
    }
    to.fn_ = cls.constructor.clone();
    to.method = Some(cls.name.clone());
    to.target = Some(Value::UObject(gc(UserObject::new(cls))));
    a
}

fn syms(v: Option<&Value>) -> Vec<Sym> {
    match v {
        Some(Value::List(l)) => l.items.iter().filter_map(|n| n.as_sym()).collect(),
        _ => vec![],
    }
}

/// _class(name, mutable, constructor, extends, fields, methods, classfields, varfields, hidden)
fn class_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let name = args.arg(0).as_sym().unwrap_or_else(|| crate::value::sym("<Anon>"));
    let mutable = args.arg(1).truthy();
    let constructor = args.arg(2);
    let mut extends = vec![];
    if let Some(Value::List(l)) = args.get(3) {
        for e in l.items.iter() {
            match e {
                Value::UClass(c) => extends.push(c.clone()),
                e => {
                    let p = vm.preview(e);
                    return vm.fail(format!("{} cannot extend '{}', it is not a class", name, p));
                }
            }
        }
    }
    let own = syms(args.get(4));
    let methods = match args.get(5) {
        Some(Value::Object(o)) => o.clone(),
        _ => crate::collections::Object::empty(),
    };
    let classfields = match args.get(6) {
        Some(Value::Object(o)) => o.clone(),
        _ => crate::collections::Object::empty(),
    };
    let ownvars = match args.get(7) {
        Some(Value::List(_)) => syms(args.get(7)),
        _ if mutable => own.clone(),
        _ => vec![],
    };
    let ownhidden = syms(args.get(8));

    // all fields of the classes it extends, those first
    let mut order: Vec<Sym> = vec![];
    let mut vars: Vec<Sym> = vec![];
    let mut hidden: Vec<Sym> = vec![];
    let has = |l: &Vec<Sym>, n: &Sym| l.iter().any(|x| x.ptr_eq(n));
    for base in extends.iter() {
        if base.mutable && !mutable {
            return vm.fail(format!(
                "{} is a mutable class, declare {} as 'mutable class' to extend it",
                base.name, name
            ));
        }
        for (i, n) in base.order.iter().enumerate() {
            if base.var[i] && !has(&vars, n) {
                vars.push(n.clone());
            }
            if base.hidden[i] && !has(&hidden, n) {
                hidden.push(n.clone());
            }
            if !has(&order, n) {
                order.push(n.clone());
            }
        }
    }
    for n in own.iter() {
        if !has(&order, n) {
            order.push(n.clone());
        }
    }
    vars.extend(ownvars);
    hidden.extend(ownhidden);
    let var: Vec<bool> = order.iter().map(|n| has(&vars, n)).collect();
    let hide: Vec<bool> = order.iter().map(|n| has(&hidden, n)).collect();
    if !mutable && var.iter().any(|v| *v) {
        return vm.fail(format!("{} has var fields, declare it as 'mutable class'", name));
    }
    if mutable {
        if let Some(base) = extends.iter().find(|b| b.is_value_class()) {
            return vm.fail(format!(
                "{} is a value class, mutable class {} cannot extend it",
                base.name, name
            ));
        }
    }
    let ancestors = UserClass::ancestors_of(&extends);
    Value::UClass(gc(UserClass {
        name,
        mutable,
        constructor,
        covered: UserClass::covered(&order, &methods, &ancestors),
        extends,
        ancestors,
        order,
        var,
        hidden: hide,
        methods,
        classfields,
    }))
    .into()
}

/// _extend(class, this, n, args...): run the constructor of base n of class for this, once
fn extend(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (Some(Value::UClass(cls)), Some(Value::UObject(target))) = (args.get(0), args.get(1)) else {
        return vm.fail("_extend: expected a class and an object");
    };
    let n = args.arg(2).as_int().unwrap_or(-1);
    let Some(base) = (n >= 0).then(|| cls.extends.get(n as usize)).flatten().cloned() else {
        return vm.fail("_extend: no such base class");
    };
    {
        let mut building = target.building.borrow_mut();
        if let Some(b) = building.as_mut() {
            if b.iter().any(|c| Gc::ptr_eq(c, &base)) {
                return Value::UObject(target.clone()).into();
            }
            b.push(base.clone());
        }
    }
    // the raw arguments past the first three, with the base class first
    let mut a = (**args).clone();
    a.data.drain(0..2);
    a.data[0] = Value::UClass(base.clone());
    if let Some(names) = &args.names {
        let mut nm: Vec<Value> = names.items.iter().skip(2).cloned().collect();
        nm[0] = Value::Null;
        a.names = Some(gc(List::new(nm)));
    }
    a.fn_ = base.constructor.clone();
    a.method = Some(base.name.clone());
    a.target = Some(Value::UObject(target.clone()));
    Flow::Call(gc(a))
}

/// _setfield(this, name, value): a constructor sets a field; one that is not var only once
fn setfield(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::UObject(o)) = args.get(0) else {
        let p = vm.preview(&args.arg(0));
        return vm.fail(format!("can only set fields of an object in its constructor, not of '{}'", p));
    };
    let name = args.arg(1).as_sym().unwrap_or_else(|| crate::value::sym(""));
    let v = args.arg(2);
    let cls = &o.cls;
    if v.is_undef() {
        let e = vm.undefined_error(format!("{}.{} cannot be undefined", cls.name, name), &v);
        return Flow::Throw(e);
    }
    let Some(i) = cls.slot(&name) else { return vm.fail(format!("not a field: '{}'", name)) };
    let var = cls.var[i];
    if !var && (o.sealed.get() || o.get(i).is_some()) {
        return vm.fail(format!("{}.{} is already set", cls.name, name));
    }
    if var {
        if let Some(f) = vm.change(o) {
            return f;
        }
    }
    o.fields.borrow_mut()[i] = Some(v.clone());
    if !o.sealed.get() && !var {
        o.try_seal();
    }
    v.into()
}

/// _setfield as the interpreter does it: false, and nothing happened, when there is more to it (an
/// error, a journal)
#[inline]
pub fn set_new_field(o: &Gc<UserObject>, name: &Sym, v: &Value, journal: bool) -> bool {
    let cls = &o.cls;
    let Some(i) = cls.slot(name) else { return false };
    let mut fields = o.fields.borrow_mut();
    if v.is_undef() || o.sealed.get() || cls.var[i] && journal || !cls.var[i] && fields[i].is_some() {
        return false;
    }
    let old = fields[i].replace(v.clone());
    let done = !cls.var[i] && fields.iter().zip(&cls.var).all(|(f, var)| f.is_some() || *var);
    drop(fields);
    drop(old);
    if cls.var[i] {
        crate::journal::Journaled::bump(&**o);
    }
    if done {
        o.seal();
    }
    true
}

/// _seal(this, class): the end of a constructor; seals this unless it is that of a base class
fn seal(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    end_constructor(&v, args.get(1));
    v.into()
}

#[inline]
pub fn end_constructor(this: &Value, cls: Option<&Value>) {
    if let (Value::UObject(o), Some(Value::UClass(c))) = (this, cls) {
        if Gc::ptr_eq(&o.cls, c) {
            if !o.sealed.get() {
                o.seal();
            }
            *o.building.borrow_mut() = None;
        }
    }
}

/// the class, cls or one it extends, that has the function f as a method or constructor
fn class_with(vm: &Vm, cls: &Gc<UserClass>, f: &Value) -> Option<Gc<UserClass>> {
    let is_f = |m: &Value| m.same(f) || vm.is_swapped(m, f);
    let matches_cls = |c: &Gc<UserClass>| is_f(&c.constructor) || c.methods.vals.borrow().iter().any(is_f);
    if matches_cls(cls) {
        return Some(cls.clone());
    }
    cls.ancestors.iter().find(|c| matches_cls(c)).cloned()
}

/// the class the code that runs is written in, for an object of cls: cls, or one it extends
fn class_around(vm: &Vm, cls: &Gc<UserClass>) -> Gc<UserClass> {
    let mut env = vm.stack.iter().rev().find_map(|f| f.as_code()).map(|f| f.env.clone());
    while let Some(e) = env {
        if let Some(c) = e.args.as_ref().and_then(|a| class_with(vm, cls, &a.fn_)) {
            return c;
        }
        env = e.parent.clone();
    }
    cls.clone()
}

/// _super(this, name): the method of a base class, or a field one declares (as a lazy value); a base
/// class of the class the code is in, which `this` may be an object of a deeper class of
fn super_(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::UObject(o)) = args.get(0) else { return vm.fail("not an class based object") };
    let Some(name) = args.arg(1).as_sym() else { return vm.fail("require a name") };
    let cls = class_around(vm, &o.cls);
    if let Some(m) = crate::userclass::list_method(&cls.extends, &name) {
        return m.into();
    }
    for base in cls.extends.iter() {
        if base.slot(&name).is_some() {
            let i = o.cls.slot(&name).unwrap();
            return match o.get(i) {
                Some(v) => Value::LazyData(gc(v)).into(),
                None => vm.fail(format!("{}.{} is not set yet", o.cls.name, name)),
            };
        }
    }
    let p = vm.preview(&args.arg(0));
    vm.fail(format!("'{}' is not a property of super('{}')", name, p))
}

fn isa(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::UClass(c)) = args.get(0) else { return vm.fail("isa expects a class as first argument") };
    let r = matches!(args.get(1), Some(Value::UObject(o)) if o.cls.isa(c));
    Value::Bool(r).into()
}

fn is_user_class(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(matches!(args.get(0), Some(Value::UClass(_)))).into()
}

fn is_user_object(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(matches!(args.get(0), Some(Value::UObject(_)))).into()
}

//. isMutableObject(value): true if the value is a `mutable class`, or an object of one
fn is_mutable_object(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let r = match args.get(0) {
        Some(Value::UClass(c)) => c.mutable,
        Some(Value::UObject(o)) => o.cls.mutable,
        _ => false,
    };
    Value::Bool(r).into()
}

fn members_add_one(res: &mut Vec<(Sym, &'static str)>, cls: &UserClass) {
    for (k, _) in cls.methods.pairs() {
        if !res.iter().any(|(n, _)| n.ptr_eq(&k)) {
            res.push((k, "method"));
        }
    }
    for (i, n) in cls.order.iter().enumerate() {
        if res.iter().any(|(k, _)| k.ptr_eq(n)) {
            continue;
        }
        let kind = if cls.hidden[i] {
            "class"
        } else if cls.var[i] {
            "var"
        } else {
            "field"
        };
        res.push((n.clone(), kind));
    }
}

/// _class_members(class): a MutableMap of name -> "field", "var", "method" or "class"
fn class_members(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut res = vec![];
    if let Some(Value::UClass(c)) = args.get(0) {
        members_add_one(&mut res, c);
        for anc in &c.ancestors {
            members_add_one(&mut res, anc);
        }
    }
    let m = MMap::new();
    {
        let mut t = m.table.borrow_mut();
        for (k, kind) in res {
            t.set(Value::Str(k), Value::str(kind));
        }
    }
    Value::MMap(gc(m)).into()
}

/// _fields_of(object): its fields as [name, value] in declared order, not inner classes, an unset
/// one as undefined
fn fields_of(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::UObject(o)) = args.get(0) else { return Value::list(vec![]).into() };
    let items = o
        .visible()
        .into_iter()
        .map(|(n, v)| Value::list(vec![Value::str(n.as_str()), v.unwrap_or_else(Value::undef)]))
        .collect();
    Value::list(items).into()
}

// _constructor_args(args): the args a constructor got (its `args`: the class first, this the object
// it builds), with a new object of that class as this, for the live editor to run the
// constructor again (the object it built is sealed); other args as they are
fn constructor_args(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Args(from)) = args.get(0) else { return vm.fail("expect args as args[1]") };
    let (Some(Value::UClass(cls)), Some(Value::UObject(_))) = (from.get(0), from.target.as_ref()) else {
        return Value::Args(from.clone()).into();
    };
    let mut a = (**from).clone();
    a.target = Some(Value::UObject(gc(UserObject::new(cls))));
    Value::Args(gc(a)).into()
}

/// o._set(name, value): set a var field
fn uobj_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::UObject(o)) = args.target.as_ref() else { return vm.fail("expected an object") };
    let name = args.arg(0).as_sym().unwrap_or_else(|| crate::value::sym(""));
    let v = args.arg(1);
    let Some(i) = o.cls.slot(&name) else { return vm.fail(format!("not a field: '{}'", name)) };
    if !o.cls.var[i] {
        return vm.fail(format!("cannot set {}.{}, it is not a var field", o.cls.name, name));
    }
    if let Some(f) = vm.change(o) {
        return f;
    }
    o.fields.borrow_mut()[i] = Some(v.clone());
    v.into()
}

/// reading a field that is not set yet
fn uobj_unset(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let cls = match args.target.as_ref() {
        Some(Value::UObject(o)) => o.cls.name.to_string(),
        _ => "?".into(),
    };
    let name = args.method.as_ref().map(|m| m.to_string()).unwrap_or("?".into());
    vm.fail(format!("{}.{} is not set yet", cls, name))
}

// _call_with_args(fn, args): call fn with args, an Args as a function gets it (its `args`), with
// its names, block and this
fn call_with_args(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f @ Value::Closure(_)) = args.get(0) else { return vm.fail("expect a function as args[1]") };
    let Some(Value::Args(from)) = args.get(1) else { return vm.fail("expect args as args[2]") };
    let mut a = (**from).clone();
    a.fn_ = f.clone();
    Flow::Call(gc(a))
}
