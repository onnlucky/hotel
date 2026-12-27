// The methods of Map and MutableMap not in kinds.rs.

use crate::args::Args;
use crate::collections::{MMap, Map, Object, Table};
use crate::heap::{gc, Gc};
use crate::ops::value_hash;
use crate::print;
use crate::value::{Sym, Value};
use crate::vm::{Flow, NativeFrame, Step, Vm};

use super::core::is_jump;
use super::lists::set_from;

fn target_map(args: &Args) -> Option<Gc<Map>> {
    match &args.target {
        Some(Value::Map(m)) => Some(m.clone()),
        _ => None,
    }
}
fn target_mmap(args: &Args) -> Option<Gc<MMap>> {
    match &args.target {
        Some(Value::MMap(m)) => Some(m.clone()),
        _ => None,
    }
}

/// undefined is stored as null
fn stored(v: Value) -> Value {
    if v.is_undef() {
        Value::Null
    } else {
        v
    }
}

/// collect entries from Maps, Objects, MutableMaps and [key, value] Lists without borrowing a target table
fn collect_entries(vm: &mut Vm, from: &[Value], expected: &str) -> Result<Vec<(Value, Value)>, Flow> {
    let mut entries = Vec::new();
    for v in from {
        match v {
            Value::Map(m) => {
                for (k, v) in m.table.iter() {
                    entries.push((k.clone(), v.clone()));
                }
            }
            Value::Object(o) => {
                for (k, v) in o.pairs() {
                    entries.push((Value::Str(k), v));
                }
            }
            Value::MMap(m) => {
                entries.extend(m.table.borrow().iter().cloned());
            }
            Value::List(l) if l.len() == 2 => {
                entries.push((l.items[0].clone(), stored(l.items[1].clone())));
            }
            v => return Err(vm.fail(format!("{}, not: {}", expected, print::repr(v)))),
        }
    }
    Ok(entries)
}

/// a table of the entries of Maps, Objects, MutableMaps and [key, value] Lists (addAllToMap and
/// _Map_call), the error message naming what it takes when one is something else
fn add_all(vm: &mut Vm, table: &mut Table, from: &[Value], expected: &str) -> Result<(), Flow> {
    for (k, v) in collect_entries(vm, from, expected)? {
        table.set(k, v);
    }
    Ok(())
}

/// an Object of a table with only String keys
fn object_of(table: &Table) -> Option<Value> {
    let mut pairs: Vec<(Sym, Value)> = Vec::with_capacity(table.len());
    for (k, v) in table.iter() {
        let Value::Str(s) = k else { return None };
        pairs.push((s.intern(), v.clone()));
    }
    Some(Value::Object(Object::from_pairs(pairs)))
}

//. Object(value): `Object(map)` makes one from a map; its keys must be strings
//. > Object([a=1]) == {a=1}
/// Object(x): an Object of a Map or MutableMap with only String keys, or the Object itself
pub fn object_from(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.get(0) {
        Some(Value::Object(o)) => Value::Object(o.clone()).into(),
        Some(Value::Map(m)) => match object_of(&m.table) {
            Some(o) => o.into(),
            None => vm.fail("only a Map with all String keys can be an Object"),
        },
        Some(Value::MMap(m)) => match object_of(&m.table.borrow()) {
            Some(o) => o.into(),
            None => vm.fail("only a MutableMap with all String keys can be an Object"),
        },
        _ => vm.fail("expect a Map, Object, or MutableMap"),
    }
}

//. Object.toMap(object): a map with the names and values of the fields
pub fn object_to_map(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let mut table = Table::new();
    for (k, v) in o.pairs() {
        table.set(Value::Str(k), v);
    }
    map_of(table).into()
}

fn map_of(table: Table) -> Value {
    Value::Map(gc(Map { table }))
}

fn hash_of(v: &Value) -> Value {
    Value::Int((value_hash(v) & 0xFFFF_FFFF) as i64)
}

// ---- Map ----

/// Map(*maps, **entries)
pub fn map_call(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut table = Table::new();
    if let Err(f) = add_all(vm, &mut table, &args.positional(), "Map() expects Maps, Objects, MutableMaps or [key, value] Lists") {
        return f;
    }
    for (k, v) in args.named_pairs() {
        table.set(Value::Str(k), stored(v));
    }
    map_of(table).into()
}
//. Map.hash: a number made from the entries, the same for equal maps
pub fn map_hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    hash_of(&args.target.clone().unwrap_or(Value::Null)).into()
}
//. Map.set(key, value): a new map with `key` added, or its value replaced
//. > [a=1].set("b", 2) == [a=1, b=2]
pub fn map_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_map(args) else { return vm.fail("set expects a Map") };
    let Some(key) = args.get(0).cloned() else { return vm.fail("expected a key") };
    let mut table = m.table.clone();
    table.set(key, stored(args.arg(1)));
    map_of(table).into()
}
//. Map.del(*keys): a new map without these keys
pub fn map_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_map(args) else { return vm.fail("del expects a Map") };
    let keys = args.positional();
    if !keys.iter().any(|k| m.table.has(k)) {
        return Value::Map(m).into();
    }
    let mut table = m.table.clone();
    for k in &keys {
        table.del(k);
    }
    table.compact();
    map_of(table).into()
}
//. Map.keys: a set of the keys, in order
pub fn map_keys(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let keys = target_map(args).map(|m| m.table.iter().map(|e| e.0.clone()).collect()).unwrap_or_default();
    set_from(keys).into()
}
//. Map.values: a list of the values, in order
pub fn map_values(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let vals = target_map(args).map(|m| m.table.iter().map(|e| e.1.clone()).collect()).unwrap_or_default();
    Value::list(vals).into()
}
//. Map.toObject: an object with the keys as fields; all keys must be strings
pub fn map_to_object(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_map(args) else { return vm.fail("toObject expects a Map") };
    match object_of(&m.table) {
        Some(o) => o.into(),
        None => vm.fail("only a Map with all String keys can be an Object"),
    }
}
//. Map.toMap: the map itself
pub fn map_to_map(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    args.target.clone().unwrap_or(Value::Null).into()
}
pub fn map_mutable(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = MMap::new();
    if let Some(map) = target_map(args) {
        *m.table.borrow_mut() = map.table.clone();
    }
    Value::MMap(gc(m)).into()
}

// ---- MutableMap ----

//. Map.mutable(*maps, default, **entries): a new `MutableMap`; `map.mutable` makes a mutable copy of a map
//. [maps] [entries] the entries to start with: from maps, objects or [key, value] lists, or as named arguments
//. [default] the value of a key that is not in the map; reading such a key does not add it
//. with a function or block instead, `fn(key)` makes the value of a missing key, which is then added
//. > counts = Map.mutable(default=0); counts["a"] += 1; counts["a"] == 1
//. > groups = Map.mutable(k -> List.mutable); groups["a"].add(1); groups["a"].size == 1
pub fn map_mutable_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut m = MMap::new();
    let deflt = args.named("default").cloned().filter(|d| !d.is_undef());
    if let Some(d) = &deflt {
        let make = match d {
            Value::MList(_) => Some("List.mutable"),
            Value::MSet(_) => Some("Set.mutable"),
            Value::MMap(_) => Some("Map.mutable"),
            Value::Opaque(o) if crate::vm::downcast_opaque::<super::kinds::Buffer>(o).is_some() => Some("Buffer.new"),
            _ => None,
        };
        if let Some(make) = make {
            return vm.fail(format!(
                "default= cannot be a {}, all missing keys would share it; use a block: Map.mutable: k -> {}",
                d.kind_name(),
                make
            ));
        }
    }
    // the block, or a function given as an argument: `Map.mutable(k -> List.mutable)`
    let mut positional = args.positional();
    let factory = match args.block() {
        Some(b) => Some(b.clone()),
        None => positional.iter().position(|v| matches!(v, Value::Closure(_))).map(|i| positional.remove(i)),
    };
    if let Some(b) = factory {
        if deflt.is_some() {
            return vm.fail("expected a default or a block, not both");
        }
        m.factory = Some(b);
    }
    m.default = deflt;
    {
        let mut table = m.table.borrow_mut();
        if let Err(f) = add_all(vm, &mut table, &positional, "expected an Object, Map, MutableMap or [key, value] List") {
            return f;
        }
        let block = vm.syms.block.clone();
        for (k, v) in args.named_pairs() {
            if k.as_str() == "default" || k.ptr_eq(&block) {
                continue;
            }
            table.set(Value::Str(k), v);
        }
    }
    Value::MMap(gc(m)).into()
}

//. MutableMap.mutable: a new `MutableMap` with the same entries and default
pub fn mmap_mutable(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut m = MMap::new();
    if let Some(from) = target_mmap(args) {
        m.default = from.default.clone();
        m.factory = from.factory.clone();
        *m.table.borrow_mut() = from.table.borrow().clone();
    }
    Value::MMap(gc(m)).into()
}
//. MutableMap.clear: remove all entries; returns the map
pub fn mmap_clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("clear expects a MutableMap") };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.table.borrow_mut().clear();
    Value::MMap(m).into()
}
//. MutableMap.setAll(*maps): add the entries of maps or objects, replacing those with the same key; returns the map
pub fn mmap_set_all(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("setAll expects a MutableMap") };
    let entries = match collect_entries(vm, &args.positional(), "expected an Object, Map, MutableMap or [key, value] List") {
        Ok(e) => e,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    {
        let mut table = m.table.borrow_mut();
        for (k, v) in entries {
            table.set(k, v);
        }
    }
    Value::MMap(m).into()
}
//. MutableMap.keys: a set of the keys, in no particular order
pub fn mmap_keys(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let keys = target_mmap(args).map(|m| m.table.borrow().iter().map(|e| e.0.clone()).collect()).unwrap_or_default();
    set_from(keys).into()
}
//. MutableMap.values: a list of the values, in the same order as `keys`
pub fn mmap_values(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let vals = target_mmap(args).map(|m| m.table.borrow().iter().map(|e| e.1.clone()).collect()).unwrap_or_default();
    Value::list(vals).into()
}
pub fn mmap_to_map(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let table = target_mmap(args).map(|m| m.table.borrow().to_dense()).unwrap_or_default();
    map_of(table).into()
}
pub fn mmap_to_object(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("toObject expects a MutableMap") };
    let o = object_of(&m.table.borrow());
    match o {
        Some(o) => o.into(),
        None => vm.fail("only a MutableMap with all String keys can be an Object"),
    }
}

//. MutableMap.get(key, default): the value of `key`; `map[key]` does the same, without `default`
//. [default] what to give for a missing key, instead of the default of the map itself (see `Map.mutable`)
//. > Map.mutable.get("a", 0) == 0
pub fn mmap_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return Value::undef().into() };
    let Some(key) = args.get(0).cloned() else { return vm.fail("expected a key") };
    if let Some(v) = m.table.borrow().get(&key) {
        return v.clone().into();
    }
    if let Some(d) = args.get(1) {
        return d.clone().into();
    }
    if let Some(d) = &m.default {
        return d.clone().into();
    }
    match m.factory.clone() {
        None => Value::no_key(&key).into(),
        Some(f) => Flow::Push(Box::new(DefaultFrame { map: m, key, factory: Some(f) })),
    }
}

struct DefaultFrame {
    map: Gc<MMap>,
    key: Value,
    factory: Option<Value>,
}
impl NativeFrame for DefaultFrame {
    fn name(&self) -> &str {
        "MutableMap.get"
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if let Some(f) = self.factory.take() {
            return Step::Call(vm.args_for(f, [self.key.clone()]));
        }
        let v = stored(value.first());
        if let Some(Flow::Throw(e)) = vm.change(&self.map) {
            return Step::Throw(e);
        }
        self.map.table.borrow_mut().set(self.key.clone(), v.clone());
        Step::Done(v)
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.map);
        t.value(&self.key);
        if let Some(f) = &self.factory {
            t.value(f);
        }
    }
}

/// each(block): block(key, value, at) for each entry, as they are when it starts
pub fn mmap_each(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("each expects a MutableMap") };
    let Some(block) = args.block().cloned().or_else(|| args.get(0).cloned()) else {
        return vm.fail("each requires block or function");
    };
    let entries: Vec<(Value, Value)> = m.table.borrow().iter().cloned().collect();
    Flow::Push(Box::new(EachFrame { block, entries, at: 0 }))
}

struct EachFrame {
    block: Value,
    entries: Vec<(Value, Value)>,
    at: usize,
}
impl EachFrame {
    fn next(&mut self, vm: &mut Vm) -> Step {
        let Some((k, v)) = self.entries.get(self.at).cloned() else { return Step::Done(Value::Null) };
        self.at += 1;
        Step::Call(vm.args_for(self.block.clone(), [k, v, Value::Int(self.at as i64)]))
    }
}
impl NativeFrame for EachFrame {
    fn name(&self) -> &str {
        "MutableMap.each"
    }
    fn resume(&mut self, vm: &mut Vm, _value: Value) -> Step {
        self.next(vm)
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        if is_jump(vm, &error, &vm.syms.continue_) {
            return self.next(vm);
        }
        if is_jump(vm, &error, &vm.syms.break_) {
            return Step::Done(Value::Null);
        }
        Step::Pass(error)
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.value(&self.block);
        for (k, v) in &self.entries {
            t.value(k);
            t.value(v);
        }
    }
}

/// _map_from_pairs(pairs): a Map of a List or MutableList of [key, value] lists
pub fn map_from_pairs(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let items = match args.get(0) {
        Some(Value::List(l)) => l.items.clone(),
        Some(Value::MList(l)) => l.items.borrow().clone(),
        _ => return vm.fail("expected a List of [key, value] Lists"),
    };
    let mut table = Table::new();
    for e in items {
        match e {
            Value::List(l) if l.len() == 2 => {
                table.set(l.items[0].clone(), stored(l.items[1].clone()));
            }
            _ => return vm.fail("expected a List of [key, value] Lists, keys that can be hashed"),
        }
    }
    map_of(table).into()
}

/// _names_of(value): a MutableMap of what can follow `value.`: name -> "field", "method" or
/// "static", without calling anything
pub fn names_of(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.get(0).cloned().unwrap_or(Value::Null);
    let m = MMap::new();
    {
        let mut t = m.table.borrow_mut();
        for (k, kind) in crate::preview::names_of(vm, &v) {
            t.set(Value::Str(k), Value::str(kind));
        }
    }
    Value::MMap(gc(m)).into()
}
