// The methods of Set and MutableSet.

use crate::args::Args;
use crate::collections::{MSet, Set, Table};
use crate::heap::{gc, Gc};
use crate::ops::value_hash;
use crate::print;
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
    if others.is_empty() || (op == '|' && others.iter().all(|o| o.len() == 0)) {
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
//. Set.hash: the hash of this #Set, the same for sets with the same elements in another order
pub fn hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int((value_hash(&args.target.clone().unwrap_or(Value::Null)) & 0xFFFF_FFFF) as i64).into()
}
//. Set.size: the count of elements
pub fn set_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_set(args).map_or(0, |s| s.table.len()) as i64).into()
}
//. Set.has(value): true if the value is an element of this #Set
pub fn set_has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(target_set(args).map_or(false, |s| s.table.has(&args.arg(0)))).into()
}
//. Set.find(value): the position of value in this #Set, or null
pub fn set_find(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
        None => args.get(1).cloned().unwrap_or_else(Value::undef).into(),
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
//. Set.get(at, default): the element at position at, in the order added; #default (or undefined)
//. if at is outside the set
pub fn set_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(set) = target_set(args) else { return vm.fail("expected a Set") };
    get_at(vm, args, &set.table)
}
//. Set.slice(first, last): a #Set of the elements from position first to last
pub fn set_slice(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(set) = target_set(args) else { return vm.fail("expected a Set") };
    if set.table.len() > 0 {
        let (offset, len) = sub_offset(int_or(args.get(0), 1), int_or(args.get(1), -1), set.table.len());
        if offset == 0 && len == set.table.len() {
            return Value::Set(set).into();
        }
    }
    slice_of(args, &set.table).into()
}
//. Set.add(*values): a new #Set with the values added at the end, those not already in it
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
//. Set.del(*values): a new #Set without the values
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
//. Set.union(*others): a #Set of all elements of this one, then those of each other not in it yet
//. an other can be a #List, #MutableList, #Set or #MutableSet; `set | other` does the same for sets
pub fn set_union(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_op(vm, args, '|')
}
//. Set.intersect(*others): a #Set of the elements of this one that are also in all others
//. `set & other` does the same for sets
pub fn set_intersect(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_op(vm, args, '&')
}
//. Set.difference(*others): a #Set of the elements of this one that are not in any other
//. `set - other` does the same for sets
pub fn set_difference(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_op(vm, args, '-')
}
//. Set.toList: a #List of the elements, in order
pub fn set_to_list(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::list(target_set(args).map(|s| keys(&s.table).collect()).unwrap_or_default()).into()
}
//. Set.toSet: this #Set
pub fn set_to_set(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    args.target.clone().unwrap_or(Value::Null).into()
}
pub fn set_mutable(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_of(target_set(args).map(|s| s.table.clone()).unwrap_or_default()).into()
}

//. Set.mutable(*values): a new #MutableSet of the values; `set.mutable` gives a new #MutableSet
//. with the elements of a set
//. > Set.mutable(1, 2).add(3).toSet == [|1, 2, 3|]
//. > [|1, 2|].mutable.add(3).toSet == [|1, 2, 3|]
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
    vm.fail(format!("expected a List, Array, Set or MutableSet, not: {}", print::repr(from)))
}

//. MutableSet.size: the count of elements
pub fn mset_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(mset!(vm, args).table.borrow().len() as i64).into()
}
//. MutableSet.has(value): true if the value is an element of this set
pub fn mset_has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(mset!(vm, args).table.borrow().has(&args.arg(0))).into()
}
//. MutableSet.find(value): the position of value in this set, or null
pub fn mset_find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match mset!(vm, args).table.borrow().position(&args.arg(0)) {
        Some(at) => Value::Int(at as i64 + 1).into(),
        None => Value::Null.into(),
    }
}
//. MutableSet.get(at, default): the element at position at, in the order added; #default (or undefined)
//. if at is outside the set
pub fn mset_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    let t = s.table.borrow();
    get_at(vm, args, &t)
}
//. MutableSet.slice(first, last): a new #Set of the elements from position first to last
pub fn mset_slice(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    let t = s.table.borrow();
    slice_of(args, &t).into()
}
//. MutableSet.add(*values): add the values not in this set yet, at the end; returns this set
pub fn mset_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    if let Some(f) = vm.change(&s) {
        return f;
    }
    add_to(&mut s.table.borrow_mut(), args.positional());
    Value::MSet(s).into()
}
//. MutableSet.addAll(*lists): add the elements of each #List, #MutableList, #Set or #MutableSet; returns
//. this set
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
//. MutableSet.del(*values): remove the values; returns this set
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
//. MutableSet.clear: remove all elements; returns this set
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
//. MutableSet.union(*others): a new #Set of the elements of this set, then those of each other, like `set | other`;
//. this set does not change (see #unionInPlace). An other can be a #List, #MutableList, #Set or
//. #MutableSet
//. > s = Set.mutable(1, 2); s.union([2, 3]) == [|1, 2, 3|] and s.size == 2
pub fn mset_union(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_op(vm, args, '|')
}
//. MutableSet.intersect(*others): a new #Set of the elements also in all others, like `set & other`; this set does
//. not change (see #intersectInPlace)
pub fn mset_intersect(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_op(vm, args, '&')
}
//. MutableSet.difference(*others): a new #Set of the elements not in any other, like `set - other`; this set does
//. not change (see #differenceInPlace)
pub fn mset_difference(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    mset_op(vm, args, '-')
}
//. MutableSet.unionInPlace(*others): add the elements of each other not in this set yet, at the end; returns this set
//. > s = Set.mutable(1, 2); s.unionInPlace([2, 3]); s.toList == [1, 2, 3]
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
//. MutableSet.intersectInPlace(*others): remove the elements that are not in all others; returns this set
pub fn mset_intersect_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    keep_in(vm, args, true)
}
//. MutableSet.differenceInPlace(*others): remove the elements that are in any other; returns this set
pub fn mset_difference_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    keep_in(vm, args, false)
}
//. MutableSet.toSet: an immutable #Set of the elements
pub fn mset_to_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_of(mset!(vm, args).table.borrow().clone()).into()
}
//. MutableSet.toList: an immutable #List of the elements, in order
pub fn mset_to_list(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = mset!(vm, args);
    let items: Vec<Value> = keys(&s.table.borrow()).collect();
    Value::list(items).into()
}
//. MutableSet.mutable: a new #MutableSet with the same elements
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
    index: std::cell::RefCell<std::collections::HashMap<usize, usize>>,
}
impl crate::vm::Opaque for IdentitySet {
    fn kind_name(&self) -> &'static str {
        "IdentitySet"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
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
