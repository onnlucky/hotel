// User classes and their objects: `class Point(x, y): ...`.
//
// The compiler turns a class into `_class(name, mutable, constructor, extends, fields, methods,
// classfields, varfields, hidden)`. Calling the class makes an object with no field set, then runs
// its constructor with args (class, ...) and the object as `this`. The constructor sets fields with
// `_setfield` (a field that is not var only once), runs base constructors with `_extend`, and ends
// with `_seal`. The object is sealed as soon as all its fields that are not var are set, or when its
// constructor ends; then unset fields become null.

use std::cell::{Cell, RefCell};

use crate::collections::Object;
use crate::heap::Gc;
use crate::value::{Sym, Value};

pub struct UserClass {
    pub name: Sym,
    /// declared `mutable class`: its objects compare by identity and lock on calls
    pub mutable: bool,
    pub constructor: Value,
    pub extends: Vec<Gc<UserClass>>,
    /// all base classes in left-to-right DFS order, deduplicated (prevents diamond blowup)
    pub ancestors: Vec<Gc<UserClass>>,
    /// the field names in the order they were declared, bases first; an object's slots follow it
    pub order: Vec<Sym>,
    /// per slot: a var field, that may change after construction
    pub var: Vec<bool>,
    /// per slot: an inner class, not part of equality, hashing or printing
    pub hidden: Vec<bool>,
    pub methods: Gc<Object>,
    /// per slot: a method, own or of a base, has the name of the field, and goes first
    pub covered: Vec<bool>,
    pub classfields: Gc<Object>,
}

pub struct UserObject {
    pub cls: Gc<UserClass>,
    /// while constructing: the base classes whose constructor already ran
    pub building: RefCell<Option<Vec<Gc<UserClass>>>>,
    pub sealed: Cell<bool>,
    /// per slot of the class: None while not set
    pub fields: RefCell<Vec<Option<Value>>>,
    /// an object with var fields is called holding it (see task.rs)
    pub lock: crate::task::Lock,
    pub epoch: Cell<i64>,
}

impl UserClass {
    #[inline]
    pub fn slot(&self, name: &Sym) -> Option<usize> {
        self.order.iter().position(|n| n.ptr_eq(name))
    }
    pub fn is_var(&self, name: &Sym) -> bool {
        self.slot(name).is_some_and(|i| self.var[i])
    }
    pub fn is_hidden(&self, name: &Sym) -> bool {
        self.slot(name).is_some_and(|i| self.hidden[i])
    }
    /// a value class is a non-mutable class with fields
    pub fn is_value_class(&self) -> bool {
        !self.mutable && self.hidden.iter().filter(|h| !**h).count() > 0
    }
    /// deduplicated left-to-right DFS ancestor list for direct bases `extends`
    pub fn ancestors_of(extends: &[Gc<UserClass>]) -> Vec<Gc<UserClass>> {
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for base in extends {
            if seen.insert(crate::heap::addr(base)) {
                out.push(base.clone());
            }
            for anc in &base.ancestors {
                if seen.insert(crate::heap::addr(anc)) {
                    out.push(anc.clone());
                }
            }
        }
        out
    }
    /// which of the fields in order a method covers
    pub fn covered(order: &[Sym], methods: &Object, ancestors: &[Gc<UserClass>]) -> Vec<bool> {
        order.iter().map(|n| methods.get(n).is_some() || ancestors.iter().any(|c| c.methods.get(n).is_some())).collect()
    }
    /// the method called name of this class or the classes it extends
    pub fn method(&self, name: &Sym) -> Option<Value> {
        if let Some(m) = self.methods.get(name) {
            return Some(m);
        }
        self.ancestors.iter().find_map(|c| c.methods.get(name))
    }
}

pub fn list_method(extends: &[Gc<UserClass>], name: &Sym) -> Option<Value> {
    let mut seen = std::collections::HashSet::new();
    for base in extends {
        if seen.insert(crate::heap::addr(base)) {
            if let Some(m) = base.methods.get(name) {
                return Some(m);
            }
        }
        for anc in &base.ancestors {
            if seen.insert(crate::heap::addr(anc)) {
                if let Some(m) = anc.methods.get(name) {
                    return Some(m);
                }
            }
        }
    }
    None
}

impl UserObject {
    /// a new object of cls, its fields not set yet, for its constructor to build
    pub fn new(cls: &Gc<UserClass>) -> UserObject {
        let o = UserObject {
            cls: cls.clone(),
            building: RefCell::new(Some(vec![])),
            sealed: Cell::new(false),
            fields: RefCell::new(vec![None; cls.order.len()]),
            lock: Default::default(),
            epoch: Cell::new(crate::journal::epoch_now()),
        };
        o.try_seal();
        o
    }
    /// seal: fields that were not set become null
    pub fn seal(&self) {
        for f in self.fields.borrow_mut().iter_mut() {
            if f.is_none() {
                *f = Some(Value::Null);
            }
        }
        self.sealed.set(true);
    }
    /// seal once all fields that are not var are set
    pub fn try_seal(&self) {
        let done = self.fields.borrow().iter().zip(self.cls.var.iter()).all(|(f, var)| f.is_some() || *var);
        if done {
            self.seal();
        }
    }
    pub fn get(&self, slot: usize) -> Option<Value> {
        self.fields.borrow().get(slot).cloned().flatten()
    }
    /// where the fields are that take part in equality, in declared order
    pub fn seen(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.cls.order.len()).filter(|at| !self.cls.hidden[*at])
    }
    /// the fields that take part in equality, in declared order
    pub fn visible(&self) -> Vec<(Sym, Option<Value>)> {
        let f = self.fields.borrow();
        self.cls
            .order
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.cls.hidden[*i])
            .map(|(i, n)| (n.clone(), f[i].clone()))
            .collect()
    }
}

/// value objects compare by class and fields; others by identity
pub fn equals(a: &Gc<UserObject>, b: &Gc<UserObject>, eq: &mut impl FnMut(&Value, &Value) -> bool) -> bool {
    if Gc::ptr_eq(a, b) {
        return true;
    }
    if a.cls.mutable || !Gc::ptr_eq(&a.cls, &b.cls) {
        return false;
    }
    let (fa, fb) = (a.fields.borrow(), b.fields.borrow());
    for i in 0..fa.len() {
        if a.cls.hidden[i] {
            continue;
        }
        match (&fa[i], &fb[i]) {
            (Some(x), Some(y)) => {
                if !eq(x, y) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

impl Gc<UserClass> {
    /// is cls this class, or one it extends
    pub fn isa(&self, base: &Gc<UserClass>) -> bool {
        Gc::ptr_eq(self, base) || self.ancestors.iter().any(|c| Gc::ptr_eq(c, base))
    }
}

impl crate::heap::Trace for UserClass {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.value(&self.constructor);
        self.extends.iter().for_each(|c| t.gc(c));
        self.ancestors.iter().for_each(|c| t.gc(c));
        t.gc(&self.methods);
        t.gc(&self.classfields);
    }
}
impl crate::heap::Trace for UserObject {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.cls);
        if let Ok(b) = self.building.try_borrow() {
            b.iter().flatten().for_each(|c| t.gc(c));
        }
        if let Ok(f) = self.fields.try_borrow() {
            t.values(f.iter().flatten())
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut f) = self.fields.try_borrow_mut() {
            f.iter_mut().for_each(|v| *v = None);
        }
        if let Ok(mut b) = self.building.try_borrow_mut() {
            *b = None;
        }
    }
}
