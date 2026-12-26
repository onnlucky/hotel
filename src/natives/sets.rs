// The methods of Set and MutableSet.

use crate::args::Args;
use crate::collections::{MSet, Set, Table};
use crate::heap::{gc, Gc};
use crate::ops::value_hash;
use crate::print;
use crate::undefined::Kind;
use crate::value::Value;
use crate::vm::{Flow, Vm};

use super::kinds::{at_offset, sub_offset};

const EXPECTED_SET: &str = "expected a Set, MutableSet or List of values that can be hashed";

fn int_or(v: Option<&Value>, d: i64) -> i64 {
    match v {
        Some(Value::Int(i)) => *i,
        Some(v @ (Value::Float(_) | Value::Dec(_))) => crate::number::to_i64(v),
        _ => d,
    }
}

fn target_set(args: &Args) -> Option<Gc<Set>> {
    match &args.target {
        Some(Value::Set(s)) => Some(s.clone()),
        _ => None,
    }
}
fn target_mset(vm: &mut Vm, args: &Args) -> Result<Gc<MSet>, Flow> {
    match &args.target {
        Some(Value::MSet(s)) => Ok(s.clone()),
        _ => Err(vm.fail("expected a MutableSet")),
    }
}

/// the elements of a List, MutableList, Set or MutableSet (addAll), in order
pub fn elements_of(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::List(l) => Some(l.items.clone()),
        Value::MList(l) => Some(l.items.borrow().clone()),
        Value::Set(s) => Some(s.table.entries.iter().map(|e| e.0.clone()).collect()),
        Value::MSet(s) => Some(s.table.borrow().entries.iter().map(|e| e.0.clone()).collect()),
        _ => None,
    }
}

fn add_to(table: &mut Table, items: impl IntoIterator<Item = Value>) {
    for v in items {
        if !table.has(&v) {
            table.set(v, Value::Null);
        }
    }
}

fn set_of(table: Table) -> Value {
    Value::Set(gc(Set { table }))
}
fn mset_of(table: Table) -> Value {
    Value::MSet(gc(MSet::new(table)))
}

/// a table of the elements of other, to test with has (asSet and setArg)
fn table_of(v: &Value) -> Option<Table> {
    match v {
        Value::Set(s) => Some(s.table.clone()),
        Value::MSet(s) => Some(s.table.borrow().clone()),
        v => {
            let mut t = Table::new();
            add_to(&mut t, elements_of(v)?);
            Some(t)
        }
    }
}

fn keys(table: &Table) -> impl Iterator<Item = Value> + '_ {
    table.entries.iter().map(|e| e.0.clone())
}

/// set op each of the others as a new Set: '|' union, '&' intersect, '-' difference
pub fn operation(op: char, set: &Table, others: &[Table]) -> Value {
    let mut res = Table::new();
    match op {
        '|' => {
            add_to(&mut res, keys(set));
            for other in others {
                add_to(&mut res, keys(other));
            }
        }
        _ => add_to(&mut res, keys(set).filter(|v| others.iter().all(|o| o.has(v) == (op == '&')))),
    }
    set_of(res)
}

/// the tables of all arguments, or the first that is no collection of elements
fn tables_of(args: &Gc<Args>) -> Result<Vec<Table>, Value> {
    args.positional().into_iter().map(|v| table_of(&v).ok_or(v)).collect()
}

fn set_op(vm: &mut Vm, args: &Gc<Args>, op: char) -> Flow {
    let Some(set) = target_set(args) else { return vm.fail("expected a Set") };
    let Ok(others) = tables_of(args) else { return vm.fail(EXPECTED_SET) };
    if others.is_empty() || (op == '|' && others.iter().all(|o| o.is_empty())) {
        return Value::Set(set).into();
    }
    operation(op, &set.table, &others).into()
}

// ---- Set ----

/// Set(*values)
pub fn set_call(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut t = Table::new();
    add_to(&mut t, args.positional());
    set_of(t).into()
}
//. Set.hash: a number made from the elements, the same for equal sets
pub fn hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int((value_hash(&args.target.clone().unwrap_or(Value::Null)) & 0xFFFF_FFFF) as i64).into()
}
//. Set.size: how many elements there are
pub fn set_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_set(args).map_or(0, |s| s.table.len()) as i64).into()
}
//. Set.has(element): true if `element` is in the set
pub fn set_has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(target_set(args).is_some_and(|s| s.table.has(&args.arg(0)))).into()
}
//. Set.indexOf(element): the index of `element`, in the order they were added, or null if it is not in the set
pub fn set_index_of(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match target_set(args).and_then(|s| s.table.position(&args.arg(0))) {
        Some(at) => Value::Int(at as i64 + 1).into(),
        None => Value::Null.into(),
    }
}
fn get_at(vm: &mut Vm, args: &Args, table: &Table) -> Flow {
    if !matches!(args.get(0), Some(Value::Int(_))) {
        return vm.fail("expected a position, use has(value) to test an element");
    }
    match at_offset(args.get(0), table.len()) {
        Some(at) => table.entries[at].0.clone().into(),
        None => args.get(1).cloned().unwrap_or_else(|| Value::no_index(args.get(0), table.len(), Kind::Set)).into(),
    }
}
fn slice_of(args: &Args, table: &Table) -> Value {
    let first = int_or(args.get(0), 1);
    let last = int_or(args.get(1), -1);
    let (offset, len) = sub_offset(first, last, table.len());
    let mut t = Table::new();
    add_to(&mut t, table.entries[offset..offset + len].iter().map(|e| e.0.clone()));
    set_of(t)
}
//. Set.get(index, default=undefined): the element at `index`, in the order they were added
//. [default] what to give when `index` is outside the set
pub fn set_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(set) = target_set(args) else { return vm.fail("expected a Set") };
    get_at(vm, args, &set.table)
}
//. Set.slice(first, last): a new set of the elements from index `first` up to and including `last`
pub fn set_slice(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(set) = target_set(args) else { return vm.fail("expected a Set") };
    if !set.table.is_empty() {
        let (offset, len) = sub_offset(int_or(args.get(0), 1), int_or(args.get(1), -1), set.table.len());
        if offset == 0 && len == set.table.len() {
            return Value::Set(set).into();
        }
    }
    slice_of(args, &set.table).into()
}
//. Set.add(*values): a new set with the values added
pub fn set_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(set) = target_set(args) else { return vm.fail("expected a Set") };
    let vals = args.positional();
    if vals.iter().all(|v| set.table.has(v)) {
        return Value::Set(set).into();
    }
    let mut t = set.table.clone();
    add_to(&mut t, vals);
    set_of(t).into()
}
//. Set.del(*values): a new set without these values
pub fn set_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(set) = target_set(args) else { return vm.fail("expected a Set") };
    let vals = args.positional();
    if !vals.iter().any(|v| set.table.has(v)) {
        return Value::Set(set).into();
    }
    let mut t = set.table.clone();
    for v in &vals {
        t.del(v);
    }
    set_of(t).into()
}
//. Set.union(*others): a new set of the elements of this set and of all others; for two sets also `a | b`
//. [others] sets or lists
//. > [|1, 2|].union([2, 3]) == [|1, 2, 3|]
pub fn set_union(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_op(vm, args, '|')
}
//. Set.intersect(*others): a new set of the elements that are also in all others; for two sets also `a & b`
//. [others] sets or lists
//. > [|1, 2|].intersect([2, 3]) == [|2|]
pub fn set_intersect(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_op(vm, args, '&')
}
//. Set.difference(*others): a new set of the elements that are in none of the others; for two sets also `a - b`
//. [others] sets or lists
//. > [|1, 2|].difference([2, 3]) == [|1|]
pub fn set_difference(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_op(vm, args, '-')
}
//. Set.toList: a list of the elements, in the order they were added
pub fn set_to_list(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::list(target_set(args).map(|s| keys(&s.table).collect()).unwrap_or_default()).into()
}
//. Set.toSet: the set itself, or an immutable copy of a `MutableSet`
pub fn set_to_set(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    args.target.clone().unwrap_or(Value::Null).into()
}
pub fn set_mutable(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_of(target_set(args).map(|s| s.table.clone()).unwrap_or_default()).into()
}

//. Set.mutable(*values): a new `MutableSet` of the values; `set.mutable` makes a mutable copy of a set
//. > s = Set.mutable(1, 2); s.add(3); s.toSet == [|1, 2, 3|]
pub fn set_mutable_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut t = Table::new();
    add_to(&mut t, args.positional());
    mset_of(t).into()
}

// ---- MutableSet ----

macro_rules! mset {
    ($vm:expr, $args:expr) => {
        match target_mset($vm, $args) {
            Ok(s) => s,
            Err(f) => return f,
        }
    };
}

fn expected_all(vm: &mut Vm, from: &Value) -> Flow {
    vm.fail(format!("expected a List, MutableList, Set or MutableSet, not: {}", print::repr(from)))
}

pub fn mset_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(mset!(vm, args).table.borrow().len() as i64).into()
}
pub fn mset_has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(mset!(vm, args).table.borrow().has(&args.arg(0))).into()
}
pub fn mset_index_of(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match mset!(vm, args).table.borrow().position(&args.arg(0)) {
        Some(at) => Value::Int(at as i64 + 1).into(),
        None => Value::Null.into(),
    }
}
pub fn mset_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    let t = s.table.borrow();
    get_at(vm, args, &t)
}
pub fn mset_slice(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    let t = s.table.borrow();
    slice_of(args, &t).into()
}
//. MutableSet.add(*values): add the values; those already in the set are ignored; returns the set
pub fn mset_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    if let Some(f) = vm.change(&s) {
        return f;
    }
    add_to(&mut s.table.borrow_mut(), args.positional());
    Value::MSet(s).into()
}
//. MutableSet.addAll(*others): add the elements of lists or sets; returns the set
pub fn mset_add_all(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    let mut items = vec![];
    for from in args.positional() {
        let Some(more) = elements_of(&from) else { return expected_all(vm, &from) };
        items.extend(more);
    }
    if let Some(f) = vm.change(&s) {
        return f;
    }
    add_to(&mut s.table.borrow_mut(), items);
    Value::MSet(s).into()
}
//. MutableSet.del(*values): remove the values; returns the set
pub fn mset_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    {
        if let Some(f) = vm.change(&s) {
            return f;
        }
        let mut t = s.table.borrow_mut();
        for v in args.positional() {
            t.del(&v);
        }
    }
    Value::MSet(s).into()
}
//. MutableSet.clear: remove all elements; returns the set
pub fn mset_clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    if let Some(f) = vm.change(&s) {
        return f;
    }
    s.table.borrow_mut().clear();
    Value::MSet(s).into()
}
fn mset_op(vm: &mut Vm, args: &Gc<Args>, op: char) -> Flow {
    let s = mset!(vm, args);
    let others = match tables_of(args) {
        Ok(others) => others,
        Err(v) => return expected_all(vm, &v),
    };
    let t = s.table.borrow().clone();
    operation(op, &t, &others).into()
}
pub fn mset_union(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_op(vm, args, '|')
}
pub fn mset_intersect(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_op(vm, args, '&')
}
pub fn mset_difference(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_op(vm, args, '-')
}
//. MutableSet.unionInPlace(*others): add the elements of all others; returns the set
//. [others] sets or lists
pub fn mset_union_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_add_all(vm, args)
}
fn keep_in(vm: &mut Vm, args: &Gc<Args>, keep: bool) -> Flow {
    let s = mset!(vm, args);
    let others = match tables_of(args) {
        Ok(others) => others,
        Err(v) => return expected_all(vm, &v),
    };
    {
        if let Some(f) = vm.change(&s) {
            return f;
        }
        let mut t = s.table.borrow_mut();
        let drop: Vec<Value> = keys(&t).filter(|v| others.iter().any(|o| o.has(v) != keep)).collect();
        for v in &drop {
            t.del(v);
        }
    }
    Value::MSet(s).into()
}
//. MutableSet.intersectInPlace(*others): remove the elements that are not in all others; returns the set
//. [others] sets or lists
pub fn mset_intersect_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    keep_in(vm, args, true)
}
//. MutableSet.differenceInPlace(*others): remove the elements that are in any of the others; returns the set
//. [others] sets or lists
pub fn mset_difference_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    keep_in(vm, args, false)
}
pub fn mset_to_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_of(mset!(vm, args).table.borrow().clone()).into()
}
pub fn mset_to_list(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    let items: Vec<Value> = keys(&s.table.borrow()).collect();
    Value::list(items).into()
}
pub fn mset_mutable(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_of(mset!(vm, args).table.borrow().clone()).into()
}

/// `a | b`, `a & b` and `a - b` of two sets (Set or MutableSet): a new Set
pub fn binop(op: char, l: &Value, r: &Value) -> Option<Value> {
    if !matches!(l, Value::Set(_) | Value::MSet(_)) || !matches!(r, Value::Set(_) | Value::MSet(_)) {
        return None;
    }
    let (l, r) = (table_of(l)?, table_of(r)?);
    Some(operation(op, &l, &[r]))
}

// ---- IdentitySet: a set of values by identity, not numbers, booleans or null ----

pub struct IdentitySet {
    items: std::cell::RefCell<Vec<Value>>,
    index: std::cell::RefCell<std::collections::HashMap<usize, usize, crate::collections::NumHash>>,
}
impl crate::vm::Opaque for IdentitySet {
    fn kind_name(&self) -> &'static str {
        "IdentitySet"
    }
}
impl IdentitySet {
    fn add(&self, v: Value) -> bool {
        let a = v.heap_addr().unwrap();
        if self.index.borrow().contains_key(&a) {
            return false;
        }
        let mut items = self.items.borrow_mut();
        self.index.borrow_mut().insert(a, items.len());
        items.push(v);
        true
    }
    fn del(&self, v: &Value) -> bool {
        let a = v.heap_addr().unwrap();
        let Some(at) = self.index.borrow_mut().remove(&a) else { return false };
        let mut items = self.items.borrow_mut();
        items.remove(at);
        let mut index = self.index.borrow_mut();
        for (k, v) in items.iter().enumerate().skip(at) {
            index.insert(v.heap_addr().unwrap(), k);
        }
        true
    }
}

fn idset(vm: &mut Vm, args: &Args) -> Result<Gc<IdentitySet>, Flow> {
    match &args.target {
        Some(Value::Opaque(o)) => crate::vm::downcast_opaque::<IdentitySet>(o).ok_or_else(|| vm.fail("expected an IdentitySet")),
        _ => Err(vm.fail("expected an IdentitySet")),
    }
}

pub fn idset_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let set = IdentitySet { items: Default::default(), index: Default::default() };
    for v in args.positional() {
        if v.heap_addr().is_none() {
            return vm.fail(format!("expect non primive values: {}", crate::print::tl_str(&v)));
        }
        set.add(v);
    }
    Value::Opaque(crate::heap::gc_opaque(set)).into()
}
pub fn idset_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match idset(vm, args) {
        Ok(s) => Value::Int(s.items.borrow().len() as i64).into(),
        Err(f) => f,
    }
}
pub fn idset_has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = match idset(vm, args) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let v = args.get(0).cloned().unwrap_or(Value::Null);
    Value::Bool(v.heap_addr().is_some_and(|a| s.index.borrow().contains_key(&a))).into()
}
pub fn idset_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = match idset(vm, args) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let v = args.get(0).cloned().unwrap_or(Value::Null);
    if !v.is_number() {
        return vm.fail("expected a number");
    }
    let items = s.items.borrow();
    match super::kinds::at_offset(Some(&v), items.len()) {
        Some(at) => items[at].clone().into(),
        None => Value::undef().into(),
    }
}
pub fn idset_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = match idset(vm, args) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let v = args.get(0).cloned().unwrap_or(Value::Null);
    if v.heap_addr().is_none() {
        return vm.fail(format!("expect non primive values: {}", crate::print::tl_str(&v)));
    }
    Value::Bool(s.add(v)).into()
}
pub fn idset_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = match idset(vm, args) {
        Ok(s) => s,
        Err(f) => return f,
    };
    let v = args.get(0).cloned().unwrap_or(Value::Null);
    if v.heap_addr().is_none() {
        return Value::Bool(false).into();
    }
    Value::Bool(s.del(&v)).into()
}
pub fn idset_clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match idset(vm, args) {
        Ok(s) => {
            s.items.borrow_mut().clear();
            s.index.borrow_mut().clear();
            Value::Null.into()
        }
        Err(f) => f,
    }
}

impl crate::heap::Trace for IdentitySet {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(items) = self.items.try_borrow() {
            t.values(items.iter())
        }
    }
    fn clear_cells(&self) {
        if let (Ok(mut items), Ok(mut index)) = (self.items.try_borrow_mut(), self.index.try_borrow_mut()) {
            items.clear();
            index.clear();
        }
    }
}
