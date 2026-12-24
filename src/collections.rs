// The collections: List, Object (keyed by symbols), Map, Set and their mutable kinds.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::heap::{gc, Gc};
use crate::ops::{key_hash, value_eq, value_hash};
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
    pub fn get(&self, at: usize) -> Option<&Value> {
        self.items.get(at)
    }
}

thread_local! {
    static EMPTY_LIST: Gc<List> = gc(List::new(vec![]));
    static EMPTY_OBJECT: Gc<Object> = gc(Object::from_sorted(Gc::from(vec![]), vec![]));
}

pub fn empty_list() -> Gc<List> {
    EMPTY_LIST.with(|l| l.clone())
}

// ---- Object: an immutable record of symbol keys to values ----
// Keys are kept sorted by their text, so two objects with the same keys line up; the values can
// be set in place right after construction (an Error gets its stack when thrown, methods are
// installed into a class's methods by the boot script).

pub struct Object {
    pub keys: Gc<[Sym]>,
    pub vals: RefCell<Vec<Value>>,
    index: std::cell::OnceCell<HashMap<usize, usize, PtrHash>>, // key address -> position, for big objects
}

/// a hasher for addresses: they are unique already, only spread them
#[derive(Default, Clone, Copy)]
pub struct PtrHash;
pub struct PtrHasher(u64);
impl std::hash::BuildHasher for PtrHash {
    type Hasher = PtrHasher;
    fn build_hasher(&self) -> PtrHasher {
        PtrHasher(0)
    }
}
impl Hasher for PtrHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 << 8 | *b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    fn write_usize(&mut self, n: usize) {
        self.0 = ((n as u64) >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

const OBJECT_SCAN: usize = 16; // up to this many keys, a scan is faster than the index

impl Object {
    pub fn empty() -> Gc<Object> {
        EMPTY_OBJECT.with(|o| o.clone())
    }
    pub fn from_sorted(keys: Gc<[Sym]>, vals: Vec<Value>) -> Object {
        Object { keys, vals: RefCell::new(vals), index: std::cell::OnceCell::new() }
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
        gc(Object::from_sorted(Gc::from(keys), vals))
    }
    pub fn len(&self) -> usize {
        self.keys.len()
    }
    /// the position of a key; keys are symbols, compared by identity
    #[inline]
    pub fn index(&self, key: &Sym) -> Option<usize> {
        if self.keys.len() <= OBJECT_SCAN {
            return self.keys.iter().position(|k| k.ptr_eq(key));
        }
        let index = self.index.get_or_init(|| self.keys.iter().enumerate().map(|(i, k)| (k.addr(), i)).collect());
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
        h.write_u64(value_hash(&self.0))
    }
}

/// up to this many entries a table has no index: comparing the keys in turn is faster than hashing
const TABLE_SCAN: usize = 8;

/// an ordered hash table: the order keys were added; the base of Map, Set and their mutables.
/// The index only has positions in entries, so an entry is the one place that holds its key
#[derive(Clone, Default)]
pub struct Table {
    pub entries: Vec<(Value, Value)>,
    /// the hash of each entry's key, once there is an index
    hashes: Vec<u32>,
    /// where to find an entry: its position + 1 in the first free slot from its hash on, 0 is free.
    /// Its size is a power of two, at most three quarters used; empty up to TABLE_SCAN entries
    slots: Vec<u32>,
}

impl Table {
    pub fn new() -> Table {
        Table::default()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn get(&self, k: &Value) -> Option<&Value> {
        self.position(k).map(|i| &self.entries[i].1)
    }
    pub fn position(&self, k: &Value) -> Option<usize> {
        if self.slots.is_empty() {
            return self.scan(k);
        }
        self.slot_of(k, key_hash(k)).ok()
    }
    pub fn has(&self, k: &Value) -> bool {
        self.position(k).is_some()
    }
    fn scan(&self, k: &Value) -> Option<usize> {
        crate::ops::check_hashable(k);
        match k {
            // most keys: no need to look at the type of both each time
            Value::Str(s) => self.entries.iter().position(|e| matches!(&e.0, Value::Str(t) if s == t)),
            k => self.entries.iter().position(|e| value_eq(&e.0, k)),
        }
    }
    /// the position of key k with this hash, or else the free slot for it
    fn slot_of(&self, k: &Value, hash: u32) -> Result<usize, usize> {
        let mask = self.slots.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            match self.slots[at] {
                0 => return Err(at),
                n => {
                    let i = n as usize - 1;
                    if self.hashes[i] == hash && value_eq(&self.entries[i].0, k) {
                        return Ok(i);
                    }
                }
            }
            at = (at + 1) & mask;
        }
    }
    /// the free slot for an entry that is not in the index
    fn free_slot(&self, hash: u32) -> usize {
        let mask = self.slots.len() - 1;
        let mut at = hash as usize & mask;
        while self.slots[at] != 0 {
            at = (at + 1) & mask;
        }
        at
    }
    /// make the index again, for size slots
    fn reindex(&mut self, size: usize) {
        if self.hashes.len() != self.entries.len() {
            self.hashes = self.entries.iter().map(|e| key_hash(&e.0)).collect();
        }
        self.slots.clear();
        self.slots.resize(size, 0);
        for i in 0..self.entries.len() {
            let at = self.free_slot(self.hashes[i]);
            self.slots[at] = i as u32 + 1;
        }
    }
    /// set k to v; returns the old value
    pub fn set(&mut self, k: Value, v: Value) -> Option<Value> {
        if self.slots.is_empty() {
            if let Some(i) = self.scan(&k) {
                return Some(std::mem::replace(&mut self.entries[i].1, v));
            }
            self.entries.push((k, v));
            if self.entries.len() > TABLE_SCAN {
                self.reindex(TABLE_SCAN * 4);
            }
            return None;
        }
        let hash = key_hash(&k);
        match self.slot_of(&k, hash) {
            Ok(i) => return Some(std::mem::replace(&mut self.entries[i].1, v)),
            Err(at) => {
                self.entries.push((k, v));
                self.hashes.push(hash);
                self.slots[at] = self.entries.len() as u32;
            }
        }
        if self.entries.len() * 4 > self.slots.len() * 3 {
            self.reindex(self.slots.len() * 2);
        }
        None
    }
    pub fn del(&mut self, k: &Value) -> Option<Value> {
        let i = self.position(k)?;
        let (_, v) = self.entries.remove(i);
        if !self.slots.is_empty() {
            self.hashes.remove(i);
            if self.entries.len() <= TABLE_SCAN / 2 {
                self.hashes.clear();
                self.slots.clear();
            } else {
                self.reindex(self.slots.len());
            }
        }
        Some(v)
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
