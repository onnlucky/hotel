// The methods of List and MutableList not in kinds.rs.

use crate::args::Args;
use crate::collections::{MList, Set, Table};
use crate::heap::{gc, Gc};
use crate::number;
use crate::ops::{value_eq, value_hash};
use crate::print;
use crate::undefined::Kind;
use crate::value::Value;
use crate::vm::{Flow, Vm};

use super::kinds::{at_offset, at_offset_wrap, sub_offset};

fn num_of(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Int(i) => Some(*i),
        v @ (Value::Float(_) | Value::Dec(_)) => Some(number::to_i64(v)),
        _ => None,
    }
}

/// the elements of a List (or Args), or of a MutableList as they are now
fn items_of(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::List(l) => Some(l.items.clone()),
        Value::Args(a) => Some(a.positional()),
        Value::MList(l) => Some(l.items.borrow().clone()),
        _ => None,
    }
}

fn target_items(args: &Args) -> Vec<Value> {
    args.target.as_ref().and_then(items_of).unwrap_or_default()
}

/// what f makes of the elements of the target: they are not copied, so f can make no calls
pub fn with_items<R>(args: &Args, f: impl FnOnce(&[Value]) -> R) -> R {
    match &args.target {
        Some(Value::List(l)) => f(&l.items),
        Some(Value::MList(l)) => f(&l.items.borrow()),
        _ => f(&target_items(args)),
    }
}

fn target_mlist(vm: &mut Vm, args: &Args) -> Result<Gc<MList>, Flow> {
    match &args.target {
        Some(Value::MList(l)) => Ok(l.clone()),
        _ => Err(vm.fail("expected a MutableList")),
    }
}

/// a Set of the elements, the first of equal ones kept
pub fn set_from(items: Vec<Value>) -> Value {
    let mut table = Table::new();
    for v in items {
        if !table.has(&v) {
            table.set(v, Value::Null);
        }
    }
    Value::Set(gc(Set { table }))
}

/// the String of a list of code points
fn to_char(vm: &mut Vm, items: &[Value]) -> Flow {
    let mut s = String::new();
    for (i, v) in items.iter().enumerate() {
        match v {
            Value::Int(n) if *n >= 0 && char::from_u32(*n as u32).is_some() => s.push(char::from_u32(*n as u32).unwrap()),
            _ => return vm.fail(format!("toChar: element {} is no code point: {}", i + 1, print::tl_str(v))),
        }
    }
    Value::string(s).into()
}

// ---- List ----

/// List(values*)
pub fn list_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::list(args.positional()).into()
}
//. List.mutable(*values): a new `MutableList` of the values; `list.mutable` makes a mutable copy of a list
//. > xs = List.mutable(1, 2); xs.add(3); xs.toList == [1, 2, 3]
pub fn list_mutable_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::MList(gc(MList::new(args.positional()))).into()
}
pub fn to_list(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &args.target {
        Some(v @ Value::List(_)) => v.clone().into(),
        Some(v) => Value::list(items_of(v).unwrap_or_default()).into(),
        None => Value::list(vec![]).into(),
    }
}
//
//. List.toSet: a set of the elements, without duplicates
pub fn to_set(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    set_from(target_items(args)).into()
}
pub fn mutable(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::MList(gc(MList::new(target_items(args)))).into()
}
//
//. List.contains(element): the same as `has`
//
//. List.has(element): true if one of the elements equals `element`
pub fn has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let needle = args.arg(0);
    Value::Bool(with_items(args, |items| items.iter().any(|v| value_eq(&needle, v)))).into()
}
//. List.hash: a number made from the elements, the same for equal lists; throws if an element cannot be hashed
pub fn hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.target.clone().unwrap_or(Value::Null);
    Value::Int((value_hash(&v) & 0xFFFF_FFFF) as i64).into()
}
/// maximum length a sparse set/insert may grow a list to, preventing OOM aborts
pub const MAX_LIST_LEN: usize = 16 * 1024 * 1024;

//. List.set(index, element): a new list with the element at `index` replaced
//. past the end the list grows, with null for the elements in between
//. > [1, 2].set(2, 9) == [1, 9]
pub fn list_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut items = target_items(args);
    let Some(at) = num_of(args.get(0)).map(|n| n - 1).filter(|n| *n >= 0) else {
        return vm.fail("index out of bounds");
    };
    if at >= MAX_LIST_LEN as i64 {
        return vm.fail(format!("index {} exceeds maximum list size {}", at + 1, MAX_LIST_LEN));
    }
    let at = at as usize;
    let v = match args.get(1) {
        None | Some(Value::Undef(_)) => Value::Null,
        Some(v) => v.clone(),
    };
    if at >= items.len() {
        items.resize(at + 1, Value::Null);
    }
    items[at] = v;
    Value::list(items).into()
}
//. List.prepend(*values): a new list with the values added at the front
//. > [3].prepend(1, 2) == [1, 2, 3]
pub fn prepend(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut items = args.positional();
    items.extend(target_items(args));
    Value::list(items).into()
}
/// the elements of all arguments from the at-th on, which must be Lists or MutableLists
fn lists_from(vm: &mut Vm, args: &Gc<Args>, at: usize) -> Result<Vec<Value>, Flow> {
    let mut all = vec![];
    for i in at..args.size() {
        let v = args.arg(i);
        match items_of(&v) {
            Some(xs) if matches!(v, Value::List(_) | Value::MList(_)) => all.extend(xs),
            _ => return Err(vm.fail(format!("expected a List or MutableList, not {}", crate::preview::preview(&v)))),
        }
    }
    Ok(all)
}
//. List.cat(*lists): a new list of the elements of this one, followed by those of the others (concatenate)
//. > [1].cat([2], [3, 4]) == [1, 2, 3, 4]
pub fn list_cat(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let add = match lists_from(vm, args, 0) {
        Ok(add) => add,
        Err(f) => return f,
    };
    let mut items = target_items(args);
    items.extend(add);
    Value::list(items).into()
}
//. List.remove(index): a new list without the element at `index`
//. > ["a", "b", "c"].remove(2) == ["a", "c"]
pub fn list_remove(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if args.get(0).is_none() {
        return vm.fail("remove(at) needs a position");
    }
    let mut items = target_items(args);
    match at_offset(args.get(0), items.len()) {
        None => args.target.clone().unwrap_or(Value::Null).into(),
        Some(at) => {
            items.remove(at);
            Value::list(items).into()
        }
    }
}
//. List.reverse: a new list with the elements in the opposite order
//. > [1, 2, 3].reverse == [3, 2, 1]
pub fn reverse(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut items = target_items(args);
    items.reverse();
    Value::list(items).into()
}
//
//. List.toChar: a string of the characters with these numbers (unicode code points)
//. > [104, 105].toChar == "hi"
pub fn char_of(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    to_char(vm, &target_items(args))
}

// ---- MutableList ----

//. List.first: the first element, or undefined if the list is empty
pub fn first(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    with_items(args, |items| items.first().cloned()).unwrap_or_else(|| Value::no_element(Kind::List)).into()
}
//. List.last: the last element, or undefined if the list is empty
pub fn last(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    with_items(args, |items| items.last().cloned()).unwrap_or_else(|| Value::no_element(Kind::List)).into()
}
//. MutableList.clear: remove all elements; returns the list
pub fn clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = match target_mlist(vm, args) {
        Ok(l) => l,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&l) {
        return f;
    }
    l.items.borrow_mut().clear();
    Value::MList(l).into()
}
//. MutableList.cat(*lists): add the elements of the other lists at the end; returns the list
pub fn mlist_cat(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = match target_mlist(vm, args) {
        Ok(l) => l,
        Err(f) => return f,
    };
    let add = match lists_from(vm, args, 0) {
        Ok(add) => add,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&l) {
        return f;
    }
    l.items.borrow_mut().extend(add);
    Value::MList(l).into()
}
//. MutableList.reverseInPlace: put the elements in the opposite order; returns the list
pub fn reverse_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = match target_mlist(vm, args) {
        Ok(l) => l,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&l) {
        return f;
    }
    l.items.borrow_mut().reverse();
    Value::MList(l).into()
}
/// the 0 based position set and insert take: past the end is fine, up to MAX_LIST_LEN
fn put_at(vm: &mut Vm, v: Option<&Value>, size: usize) -> Result<usize, Flow> {
    match num_of(v) {
        Some(n) if n > MAX_LIST_LEN as i64 => Err(vm.fail(format!("index {} exceeds maximum list size {}", n, MAX_LIST_LEN))),
        Some(n) if n >= 1 => Ok(n as usize - 1),
        _ => at_offset(v, size).ok_or_else(|| vm.fail("index must be >= 1")),
    }
}
/// put the values before the 0 based at; past the end the list grows with nulls first
fn insert_at(vm: &mut Vm, l: Gc<MList>, at: usize, values: Vec<Value>) -> Flow {
    if !values.is_empty() {
        if let Some(f) = vm.change(&l) {
            return f;
        }
        let mut items = l.items.borrow_mut();
        if at > items.len() {
            items.resize(at, Value::Null);
        }
        items.splice(at..at, values);
    }
    Value::MList(l).into()
}
//. MutableList.insert(index, *values): insert the values before the element at `index`; returns the list
//. past the end the list grows, with null for the elements in between
//. > List.mutable(1, 4).insert(2, 2, 3).toList == [1, 2, 3, 4]
pub fn insert(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = match target_mlist(vm, args) {
        Ok(l) => l,
        Err(f) => return f,
    };
    let size = l.items.borrow().len();
    match put_at(vm, args.get(0), size) {
        Ok(at) => insert_at(vm, l, at, args.positional().into_iter().skip(1).collect()),
        Err(f) => f,
    }
}
//. MutableList.prepend(*values): add the values at the front; returns the list
pub fn mlist_prepend(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match target_mlist(vm, args) {
        Ok(l) => insert_at(vm, l, 0, args.positional()),
        Err(f) => f,
    }
}
//. MutableList.remove(index): remove the element at `index` and return it; throws if there is none
pub fn mlist_remove(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if args.get(0).is_none() {
        return vm.fail("remove(at) needs a position");
    }
    let l = match target_mlist(vm, args) {
        Ok(l) => l,
        Err(f) => return f,
    };
    let size = l.items.borrow().len();
    let Some(at) = at_offset(args.get(0), size) else {
        let what = vm.preview(&args.arg(0));
        return vm.fail(format!("cannot remove element {}: the list has {}", what, size));
    };
    if let Some(f) = vm.change(&l) {
        return f;
    }
    let v = l.items.borrow_mut().remove(at);
    v.into()
}
//. MutableList.splice(first, last, *lists): replace the elements from index `first` up to and including `last`
//. [lists] the elements to put there; without any, the old ones are only removed
//. > List.mutable(1, 2, 3, 4).splice(2, 3, [7, 8, 9]).toList == [1, 7, 8, 9, 4]
pub fn splice(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = match target_mlist(vm, args) {
        Ok(l) => l,
        Err(f) => return f,
    };
    let size = l.items.borrow().len() as i64;
    let min = |v: Option<&Value>| -> Option<i64> {
        let Some(v) = v.filter(|v| !v.is_null()) else { return Some(0) };
        let mut at = num_of(Some(v))?;
        if at < 0 {
            at = size + at + 1;
        }
        Some(if at <= 0 { 0 } else if at > size { size } else { at - 1 })
    };
    let max = |v: Option<&Value>| -> Option<i64> {
        let Some(v) = v.filter(|v| !v.is_null()) else { return Some(size) };
        let mut at = num_of(Some(v))?;
        if at < 0 {
            at = size + at + 1;
        }
        Some(if at <= 0 { 0 } else if at > size { size } else { at })
    };
    let Some(mut from) = min(args.get(0)) else { return vm.fail("require an index from") };
    let Some(mut to) = max(args.get(1)) else { return vm.fail("require an index to") };
    if from > to {
        std::mem::swap(&mut from, &mut to);
    }
    let add = match lists_from(vm, args, 2) {
        Ok(add) => add,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&l) {
        return f;
    }
    l.items.borrow_mut().splice(from as usize..to as usize, add);
    Value::MList(l).into()
}
pub fn mlist_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let first = num_of(args.get(0)).unwrap_or(0);
    let last = num_of(args.get(1)).unwrap_or(-1);
    let part = with_items(args, |items| {
        let (offset, len) = sub_offset(first, last, items.len());
        items[offset..offset + len].to_vec()
    });
    Value::list(part).into()
}
pub fn mlist_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let items = target_items(args);
    let wrap = args.named("wrap").is_some_and(|v| v.truthy());
    let at = if wrap { at_offset_wrap(args.get(0), items.len()) } else { at_offset(args.get(0), items.len()) };
    match at {
        Some(at) => items[at].clone().into(),
        None => args.get(1).cloned().unwrap_or_else(|| Value::no_index(args.get(0), items.len(), Kind::List)).into(),
    }
}
