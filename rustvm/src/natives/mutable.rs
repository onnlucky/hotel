// Mutable (mutable.c): the old objects of dom, sizzle and http. _Mutable_new(object) makes one
// holding object as its fields. A message finds a field in them or along their `class` chain: a
// function is called with the Mutable as `this`, anything else is the answer. `m.x = v` (a call of
// _set) sets a field, unless the chain has a `_set` of its own; a message nothing has goes to a
// `_get` on the chain, if there is one.

use std::cell::RefCell;

use crate::args::Args;
use crate::collections::Object;
use crate::heap::Gc;
use crate::value::{Sym, Value};
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

pub struct Mutable {
    data: RefCell<Gc<Object>>,
}

impl Opaque for Mutable {
    fn kind_name(&self) -> &'static str {
        "Mutable"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub fn install(vm: &mut Vm) {
    vm.native("_Mutable_new", mutable_new);
}

fn mutable_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let data = match args.get(0) {
        Some(Value::Object(o)) => o.clone(),
        _ => Object::empty(),
    };
    let m: Gc<dyn Opaque> = crate::heap::gc_opaque(Mutable { data: RefCell::new(data) });
    Value::Opaque(m).into()
}

/// the first of the fields and their `class` chain that has name
fn find(data: &Gc<Object>, name: &str) -> Option<Value> {
    let mut at = Some(data.clone());
    while let Some(o) = at {
        if let Some(v) = o.get_str(name) {
            return Some(v);
        }
        at = match o.get_str("class") {
            Some(Value::Object(c)) => Some(c),
            _ => None,
        };
    }
    None
}

/// what a message to a Mutable resolves to (mutableSend)
pub fn resolve(o: &Gc<dyn Opaque>, name: &Sym) -> Option<Value> {
    let m = o.as_any().downcast_ref::<Mutable>()?;
    let data = m.data.borrow().clone();
    if let Some(v) = find(&data, name.as_str()) {
        return Some(v);
    }
    if name.as_str() == "_set" {
        return Some(Value::Native(Vm::native_fn("_set", mutable_set)));
    }
    find(&data, "_get")
}

/// m._set(name, value): set a field
fn mutable_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = match &args.target {
        Some(Value::Opaque(o)) => downcast_opaque::<Mutable>(o),
        _ => None,
    };
    let Some(m) = m else { return vm.fail("expected a Mutable") };
    let Some(key) = args.get(0).and_then(|k| k.as_sym()) else { return Value::undef().into() };
    let value = match args.get(1) {
        None | Some(Value::Undef(_)) => Value::Null,
        Some(v) => v.clone(),
    };
    let data = m.data.borrow().clone();
    let next = data.set(&key, value.clone());
    *m.data.borrow_mut() = next;
    value.into()
}

impl crate::heap::Trace for Mutable {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(d) = self.data.try_borrow() {
            t.gc(&d);
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut d) = self.data.try_borrow_mut() {
            *d = Object::empty();
        }
    }
}
