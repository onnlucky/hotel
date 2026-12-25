// The collections: List, Object (keyed by symbols), Map, Set and their mutable kinds.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::heap::{gc, Gc};
use crate::ops::{check_hashable, key_hash, same_key, value_eq};
use crate::value::{Sym, Value};

// ---- List: immutable ----

pub struct List {
    pub items: Vec<Value>,
}

impl List {
    pub fn new(items: Vec<Value>) -> List {
        List { items }
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn get(&self, at: usize) -> Option<&Value> {
        self.items.get(at)
    }
}

thread_local! {
    static EMPTY_LIST: Gc<List> = gc(List::new(vec![]));
    static EMPTY_OBJECT: Gc<Object> = gc(Object::from_sorted(Keys::new(vec![]), vec![]));
}

pub fn empty_list() -> Gc<List> {
    EMPTY_LIST.with(|l| l.clone())
}

// ---- Object: an immutable record of symbol keys to values ----
// Keys are kept sorted by their text, so two objects with the same keys line up; the values can
// be set in place right after construction (an Error gets its stack when thrown, methods are
// installed into a class's methods by the boot script).

pub struct Object {
    pub keys: Gc<Keys>,
    pub vals: RefCell<Vec<Value>>,
}

/// the keys of an Object, shared by those made from it with other values
pub struct Keys {
    names: Box<[Sym]>,
    index: OnceCell<HashMap<usize, usize, NumHash>>, // key address -> position, for big objects
}

impl Keys {
    pub fn new(names: Vec<Sym>) -> Gc<Keys> {
        gc(Keys { names: names.into(), index: OnceCell::new() })
    }
}
impl std::ops::Deref for Keys {
    type Target = [Sym];
    #[inline]
    fn deref(&self) -> &[Sym] {
        &self.names
    }
}
impl Trace for Keys {
    const MAY_CYCLE: bool = false;
}

/// a hasher for keys of one or a few numbers (addresses, positions): they only need to be spread
#[derive(Default, Clone, Copy)]
pub struct NumHash;
pub struct NumHasher(u64);
impl std::hash::BuildHasher for NumHash {
    type Hasher = NumHasher;
    fn build_hasher(&self) -> NumHasher {
        NumHasher(0)
    }
}
impl Hasher for NumHasher {
    fn finish(&self) -> u64 {
        // the low bits of an address are always 0, those of a product hardly mixed: a HashMap looks there
        self.0 ^ self.0 >> 32
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_usize(*b as usize);
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.write_usize(n as usize);
    }
    fn write_usize(&mut self, n: usize) {
        self.0 = (self.0.rotate_left(23) ^ n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

const OBJECT_SCAN: usize = 16; // up to this many keys, a scan is faster than the index

impl Object {
    pub fn empty() -> Gc<Object> {
        EMPTY_OBJECT.with(|o| o.clone())
    }
    pub fn from_sorted(keys: Gc<Keys>, vals: Vec<Value>) -> Object {
        Object { keys, vals: RefCell::new(vals) }
    }
    /// from pairs in any order; a later key wins
    pub fn from_pairs(pairs: Vec<(Sym, Value)>) -> Gc<Object> {
        let mut pairs = pairs;
        pairs.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        let mut keys: Vec<Sym> = Vec::with_capacity(pairs.len());
        let mut vals: Vec<Value> = Vec::with_capacity(pairs.len());
        for (k, v) in pairs {
            if let Some(last) = keys.last() {
                if last.ptr_eq(&k) {
                    *vals.last_mut().unwrap() = v;
                    continue;
                }
            }
            keys.push(k);
            vals.push(v);
        }
        gc(Object::from_sorted(Keys::new(keys), vals))
    }
    pub fn len(&self) -> usize {
        self.keys.len()
    }
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
    /// the position of a key; keys are symbols, compared by identity
    #[inline]
    pub fn index(&self, key: &Sym) -> Option<usize> {
        if self.keys.len() <= OBJECT_SCAN {
            return self.keys.iter().position(|k| k.ptr_eq(key));
        }
        let index = self.keys.index.get_or_init(|| self.keys.iter().enumerate().map(|(i, k)| (k.addr(), i)).collect());
        index.get(&key.addr()).copied()
    }
    pub fn get(&self, key: &Sym) -> Option<Value> {
        self.index(key).map(|i| self.vals.borrow()[i].clone())
    }
    pub fn get_str(&self, key: &str) -> Option<Value> {
        self.get(&Sym::sym(key))
    }
    /// a new object with key set to v
    pub fn set(&self, key: &Sym, v: Value) -> Gc<Object> {
        if let Some(i) = self.index(key) {
            let mut vals = self.vals.borrow().clone();
            vals[i] = v;
            return gc(Object::from_sorted(self.keys.clone(), vals));
        }
        let mut pairs = self.pairs();
        pairs.push((key.clone(), v));
        Object::from_pairs(pairs)
    }
    pub fn del(&self, key: &Sym) -> Gc<Object> {
        let pairs = self.pairs().into_iter().filter(|(k, _)| !k.ptr_eq(key)).collect();
        Object::from_pairs(pairs)
    }
    pub fn pairs(&self) -> Vec<(Sym, Value)> {
        let vals = self.vals.borrow();
        self.keys.iter().cloned().zip(vals.iter().cloned()).collect()
    }
    pub fn value_at(&self, i: usize) -> Value {
        self.vals.borrow()[i].clone()
    }
}

// ---- keys by value, for Map, Set and the mutable kinds ----

#[derive(Clone)]
#[repr(transparent)]
pub struct Key(pub Value);

impl Key {
    /// a value as a key to look up, without cloning it
    #[inline]
    pub fn of(v: &Value) -> &Key {
        // a Key is a Value (transparent)
        unsafe { &*(v as *const Value as *const Key) }
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        value_eq(&self.0, &other.0)
    }
}
impl Eq for Key {}
impl Hash for Key {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(key_hash(&self.0) as u64)
    }
}

/// an ordered hash table: the order keys were added; the base of Map, Set and their mutables
//
// The entries are in a list, and the index is an open addressed table of their places: a key is in the
// first free slot from where its hash says, with (part of) that hash, so most other keys are passed
// without comparing. A small table has no index, its keys are compared one by one.
#[derive(Clone, Default)]
pub struct Table {
    pub entries: Vec<(Value, Value)>,
    slots: Box<[Slot]>, // a power of two of them, at most 3/4 used; empty for a small table
}

#[derive(Clone, Copy)]
struct Slot {
    hash: u32,
    at: u32, // in entries, or FREE
}
const FREE: u32 = u32::MAX;
const SMALL: usize = 8; // up to this many entries have no index

impl Table {
    pub fn new() -> Table {
        Table::default()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn get(&self, k: &Value) -> Option<&Value> {
        self.position(k).map(|i| &self.entries[i].1)
    }
    pub fn has(&self, k: &Value) -> bool {
        self.position(k).is_some()
    }
    pub fn position(&self, k: &Value) -> Option<usize> {
        if self.slots.is_empty() {
            return self.scan(k);
        }
        self.find(k, key_hash(k)).ok()
    }

    #[inline]
    pub fn has_index(&self) -> bool {
        !self.slots.is_empty()
    }
    /// the places of all entries, in any order, with the hash of their keys if there is an index
    pub fn places(&self) -> impl Iterator<Item = (usize, Option<u32>)> + '_ {
        let small = if self.has_index() { 0 } else { self.entries.len() };
        let slots = self.slots.iter().filter(|s| s.at != FREE).map(|s| (s.at as usize, Some(s.hash)));
        (0..small).map(|at| (at, None)).chain(slots)
    }
    /// the places of the keys that can be one with this hash, one for each call, with a cursor from 0;
    /// those of all keys when there is no index
    #[inline]
    pub fn next_like(&self, hash: u32, cursor: &mut usize) -> Option<usize> {
        if !self.has_index() {
            let at = *cursor;
            *cursor += 1;
            return (at < self.entries.len()).then_some(at);
        }
        loop {
            let slot = self.slots[(self.first_slot(hash) + *cursor) & (self.slots.len() - 1)];
            if slot.at == FREE {
                return None;
            }
            *cursor += 1;
            if slot.hash == hash {
                return Some(slot.at as usize);
            }
        }
    }

    /// the place of k in a small table
    fn scan(&self, k: &Value) -> Option<usize> {
        check_hashable(k);
        match k {
            // most keys: no need to look at the type of both each time
            Value::Str(s) => self.entries.iter().position(|e| matches!(&e.0, Value::Str(t) if s == t)),
            k => self.entries.iter().position(|e| same_key(&e.0, k)),
        }
    }
    #[inline]
    fn first_slot(&self, hash: u32) -> usize {
        hash as usize >> (32 - self.slots.len().trailing_zeros())
    }
    /// the place of k in entries, or the slot to put it in
    fn find(&self, k: &Value, hash: u32) -> Result<usize, usize> {
        let mut s = self.first_slot(hash);
        loop {
            let slot = self.slots[s];
            if slot.at == FREE {
                return Err(s);
            }
            if slot.hash == hash && value_eq(&self.entries[slot.at as usize].0, k) {
                return Ok(slot.at as usize);
            }
            s = (s + 1) & (self.slots.len() - 1);
        }
    }
    /// an index of size slots, for the entries there are
    fn reindex(&mut self, size: usize) {
        assert!(size <= FREE as usize / 2, "too many keys");
        let old = std::mem::replace(&mut self.slots, vec![Slot { hash: 0, at: FREE }; size].into());
        if old.is_empty() {
            for at in 0..self.entries.len() {
                self.place(Slot { hash: key_hash(&self.entries[at].0), at: at as u32 });
            }
        }
        for slot in old.iter().filter(|s| s.at != FREE) {
            self.place(*slot);
        }
    }
    fn place(&mut self, slot: Slot) {
        let mut s = self.first_slot(slot.hash);
        while self.slots[s].at != FREE {
            s = (s + 1) & (self.slots.len() - 1);
        }
        self.slots[s] = slot;
    }

    /// set k to v; returns the old value
    pub fn set(&mut self, k: Value, v: Value) -> Option<Value> {
        let at = self.entries.len();
        if self.slots.is_empty() {
            if let Some(i) = self.scan(&k) {
                return Some(std::mem::replace(&mut self.entries[i].1, v));
            }
            self.entries.push((k, v));
            if at == SMALL {
                self.reindex(4 * SMALL);
            }
            return None;
        }
        let hash = key_hash(&k);
        match self.find(&k, hash) {
            Ok(i) => return Some(std::mem::replace(&mut self.entries[i].1, v)),
            Err(s) => self.slots[s] = Slot { hash, at: at as u32 },
        }
        self.entries.push((k, v));
        if self.entries.len() > self.slots.len() / 4 * 3 {
            self.reindex(self.slots.len() * 2);
        }
        None
    }
    pub fn del(&mut self, k: &Value) -> Option<Value> {
        let i = self.position(k)?;
        if !self.slots.is_empty() {
            self.free_slot(key_hash(k), i as u32);
            if i + 1 < self.entries.len() {
                // those after i move down one. Without a branch: which they are is as good as random
                let next = i as u32 + 1;
                for s in self.slots.iter_mut() {
                    s.at -= (s.at.wrapping_sub(next) < FREE - next) as u32;
                }
            }
        }
        Some(self.entries.remove(i).1)
    }
    /// free the slot of the entry at, moving those after it back so none is cut off from its first slot
    fn free_slot(&mut self, hash: u32, at: u32) {
        let mask = self.slots.len() - 1;
        let mut hole = self.first_slot(hash);
        while self.slots[hole].at != at {
            hole = (hole + 1) & mask;
        }
        let mut s = hole;
        loop {
            s = (s + 1) & mask;
            let slot = self.slots[s];
            if slot.at == FREE {
                break;
            }
            // it may move to the hole when that is not before its first slot
            if s.wrapping_sub(self.first_slot(slot.hash)) & mask >= s.wrapping_sub(hole) & mask {
                self.slots[hole] = slot;
                hole = s;
            }
        }
        self.slots[hole].at = FREE;
    }
    pub fn clear(&mut self) {
        *self = Table::new();
    }
}

pub struct Map {
    pub table: Table,
}
pub struct Set {
    pub table: Table, // values are the elements, the values null
}

// ---- the mutable kinds: compared by identity ----

pub struct MList {
    pub items: RefCell<Vec<Value>>,
    pub version: Cell<i64>,
    pub epoch: Cell<i64>, // see journal.rs
    pub lock: crate::task::Lock,
}
impl MList {
    pub fn new(items: Vec<Value>) -> MList {
        MList { items: RefCell::new(items), version: Cell::new(0), epoch: Cell::new(crate::journal::epoch_now()), lock: Default::default() }
    }
    pub fn changed(&self) {
        self.version.set(self.version.get() + 1)
    }
}

pub struct MMap {
    pub table: RefCell<Table>,
    pub default: Option<Value>,
    /// called as factory(key) for a missing key, the result stored (`Map.mutable: List.mutable`)
    pub factory: Option<Value>,
    pub version: Cell<i64>,
    pub epoch: Cell<i64>, // see journal.rs
    pub lock: crate::task::Lock,
}
impl Default for MMap {
    fn default() -> MMap {
        MMap::new()
    }
}
impl MMap {
    pub fn new() -> MMap {
        MMap {
            table: RefCell::new(Table::new()),
            default: None,
            factory: None,
            version: Cell::new(0),
            epoch: Cell::new(crate::journal::epoch_now()),
            lock: Default::default(),
        }
    }
    pub fn changed(&self) {
        self.version.set(self.version.get() + 1)
    }
}

pub struct MSet {
    pub table: RefCell<Table>,
    pub version: Cell<i64>,
    pub epoch: Cell<i64>, // see journal.rs
    pub lock: crate::task::Lock,
}
impl MSet {
    pub fn new(table: Table) -> MSet {
        MSet { table: RefCell::new(table), version: Cell::new(0), epoch: Cell::new(crate::journal::epoch_now()), lock: Default::default() }
    }
    pub fn changed(&self) {
        self.version.set(self.version.get() + 1)
    }
}

// ---- what the collector sees (heap.rs) ----

use crate::heap::{Trace, Tracer};

fn trace_table(t: &mut Tracer, table: &Table) {
    for (k, v) in &table.entries {
        t.value(k);
        t.value(v);
    }
}
impl Trace for List {
    fn trace(&self, t: &mut Tracer) {
        t.values(&self.items)
    }
    fn acyclic(&self) -> bool {
        self.items.iter().all(|v| v.acyclic())
    }
}
impl Trace for Object {
    fn trace(&self, t: &mut Tracer) {
        if let Ok(vals) = self.vals.try_borrow() {
            t.values(vals.iter())
        }
    }
    fn acyclic(&self) -> bool {
        self.vals.try_borrow().is_ok_and(|vals| vals.iter().all(|v| v.acyclic()))
    }
    fn clear_cells(&self) {
        if let Ok(mut vals) = self.vals.try_borrow_mut() {
            vals.iter_mut().for_each(|v| *v = Value::Null);
        }
    }
}
fn table_acyclic(table: &Table) -> bool {
    table.entries.iter().all(|(k, v)| k.acyclic() && v.acyclic())
}
impl Trace for Map {
    fn trace(&self, t: &mut Tracer) {
        trace_table(t, &self.table)
    }
    fn acyclic(&self) -> bool {
        table_acyclic(&self.table)
    }
}
impl Trace for Set {
    fn trace(&self, t: &mut Tracer) {
        trace_table(t, &self.table)
    }
    fn acyclic(&self) -> bool {
        table_acyclic(&self.table)
    }
}
impl Trace for MList {
    fn trace(&self, t: &mut Tracer) {
        if let Ok(items) = self.items.try_borrow() {
            t.values(items.iter())
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut items) = self.items.try_borrow_mut() {
            items.clear();
        }
    }
}
impl Trace for MMap {
    fn trace(&self, t: &mut Tracer) {
        if let Ok(table) = self.table.try_borrow() {
            trace_table(t, &table)
        }
        t.values(self.default.iter().chain(self.factory.iter()))
    }
    fn clear_cells(&self) {
        if let Ok(mut table) = self.table.try_borrow_mut() {
            *table = Table::new();
        }
    }
}
impl Trace for MSet {
    fn trace(&self, t: &mut Tracer) {
        if let Ok(table) = self.table.try_borrow() {
            trace_table(t, &table)
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut table) = self.table.try_borrow_mut() {
            *table = Table::new();
        }
    }
}

impl Gc<Object> {
    /// set in place, only for a key it has (see the note above)
    pub fn set_in_place(&self, key: &Sym, v: Value) -> bool {
        match self.index(key) {
            Some(i) => {
                if !v.acyclic() {
                    Gc::note_change(self);
                }
                self.vals.borrow_mut()[i] = v;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// numbers that are == are found the same way with an index as without
    #[test]
    fn numbers_of_all_kinds_are_the_same_keys_in_a_large_table() {
        let two: num_bigint::BigInt = 2.into();
        let mut keys = vec![Value::Float(0.5), Value::Float(-0.0), Value::Float(f64::INFINITY), Value::Float(1e300)];
        for at in [0, 1, 52, 53, 54, 62, 63, 64, 70] {
            for by in [-1, 0, 1] {
                for sign in [-1, 1] {
                    let n = (two.pow(at) + by) * sign;
                    keys.push(Value::Float(num_traits::ToPrimitive::to_f64(&n).unwrap()));
                    keys.push(crate::number::int_from_big(n));
                }
            }
        }
        for f in [9.0e18, -9.0e18, 1.0e19] {
            keys.push(Value::Float(f));
            keys.push(crate::number::float_to_number(f));
        }
        let nested: Vec<Value> = keys.iter().map(|k| Value::list(vec![k.clone()])).collect();
        keys.extend(nested);
        for a in &keys {
            let (mut small, mut large) = (Table::new(), Table::new());
            small.set(a.clone(), Value::Null);
            large.set(a.clone(), Value::Null);
            (0..20).for_each(|i| drop(large.set(Value::str(&format!("other {i}")), Value::Null)));
            for b in &keys {
                assert_eq!(small.has(b), large.has(b), "{a:?} {b:?}");
            }
        }
        for f in [9.0e18, 1.0e19, 1.0e300, -9223372036854775808.0] {
            let mut t = Table::new();
            t.set(crate::number::float_to_number(f), Value::Int(1));
            t.set(Value::Float(f), Value::Int(2));
            assert_eq!(t.len(), 1);
        }
    }

    /// a Table against a plain list, through a long row of random changes
    #[test]
    fn table_does_what_a_list_does() {
        for range in [6, 40, 3000] {
            let (mut table, mut list) = (Table::new(), Vec::<(i64, i64)>::new());
            let mut rng = 42u64;
            for step in 0..20_000i64 {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let k = ((rng >> 33) % range) as i64;
                let at = list.iter().position(|e| e.0 == k);
                assert_eq!(table.position(&Value::Int(k)), at);
                if (rng >> 20) % 5 < 2 {
                    let old = table.del(&Value::Int(k)).and_then(|v| v.as_int());
                    assert_eq!(old, at.map(|at| list.remove(at).1));
                } else {
                    let old = table.set(Value::Int(k), Value::Int(step)).and_then(|v| v.as_int());
                    match at {
                        Some(at) => assert_eq!(old, Some(std::mem::replace(&mut list[at].1, step))),
                        None => list.push((k, step)),
                    }
                }
                assert_eq!(table.len(), list.len());
            }
            assert!(table.entries.iter().zip(&list).all(|(e, l)| e.0.as_int() == Some(l.0) && e.1.as_int() == Some(l.1)));
        }
    }
}
