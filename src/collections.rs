// The collections: List, Object (keyed by symbols), Map, Set and their mutable kinds.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::heap::{gc, Gc};
use crate::ops::{value_eq, value_hash};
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
    index: OnceCell<HashMap<usize, usize, PtrHash>>, // key address -> position, for big objects
}

impl Keys {
    fn new(names: Vec<Sym>) -> Gc<Keys> {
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
        h.write_u64(value_hash(&self.0))
    }
}

/// an ordered hash table: the order keys were added; the base of Map, Set and their mutables
#[derive(Clone, Default)]
pub struct Table {
    pub entries: Vec<(Value, Value)>,
    index: HashMap<Key, usize>,
}

impl Table {
    pub fn new() -> Table {
        Table { entries: vec![], index: HashMap::new() }
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn get(&self, k: &Value) -> Option<&Value> {
        self.index.get(&Key(k.clone())).map(|i| &self.entries[*i].1)
    }
    pub fn position(&self, k: &Value) -> Option<usize> {
        self.index.get(&Key(k.clone())).copied()
    }
    pub fn has(&self, k: &Value) -> bool {
        self.index.contains_key(&Key(k.clone()))
    }
    /// set k to v; returns the old value
    pub fn set(&mut self, k: Value, v: Value) -> Option<Value> {
        let key = Key(k.clone());
        if let Some(i) = self.index.get(&key) {
            return Some(std::mem::replace(&mut self.entries[*i].1, v));
        }
        self.index.insert(key, self.entries.len());
        self.entries.push((k, v));
        None
    }
    pub fn del(&mut self, k: &Value) -> Option<Value> {
        let i = self.index.remove(&Key(k.clone()))?;
        let (_, v) = self.entries.remove(i);
        for e in self.index.values_mut() {
            if *e > i {
                *e -= 1;
            }
        }
        Some(v)
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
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
