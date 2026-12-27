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
        let at = self.keys.binary_search_by(|k| k.as_str().cmp(key.as_str())).unwrap_or_else(|i| i);
        let mut keys = Vec::with_capacity(self.keys.len() + 1);
        keys.extend_from_slice(&self.keys[..at]);
        keys.push(key.clone());
        keys.extend_from_slice(&self.keys[at..]);
        let cur = self.vals.borrow();
        let mut vals = Vec::with_capacity(cur.len() + 1);
        vals.extend_from_slice(&cur[..at]);
        vals.push(v);
        vals.extend_from_slice(&cur[at..]);
        gc(Object::from_sorted(Keys::new(keys), vals))
    }
    /// O(|self| + |other|) merge of two sorted Objects; on_both combines values for matching keys
    pub fn merge_with<E>(
        &self,
        other: &Object,
        mut on_both: impl FnMut(&Value, &Value) -> Result<Value, E>,
    ) -> Result<Gc<Object>, E> {
        let (ak, bk) = (&*self.keys, &*other.keys);
        let (av, bv) = (self.vals.borrow(), other.vals.borrow());
        let cap = ak.len() + bk.len();
        let mut keys = Vec::with_capacity(cap);
        let mut vals = Vec::with_capacity(cap);
        let (mut i, mut j) = (0, 0);
        while i < ak.len() && j < bk.len() {
            if ak[i].ptr_eq(&bk[j]) {
                keys.push(ak[i].clone());
                vals.push(on_both(&av[i], &bv[j])?);
                i += 1;
                j += 1;
            } else {
                match ak[i].as_str().cmp(bk[j].as_str()) {
                    std::cmp::Ordering::Less => {
                        keys.push(ak[i].clone());
                        vals.push(av[i].clone());
                        i += 1;
                    }
                    std::cmp::Ordering::Greater => {
                        keys.push(bk[j].clone());
                        vals.push(bv[j].clone());
                        j += 1;
                    }
                    std::cmp::Ordering::Equal => {
                        keys.push(ak[i].clone());
                        vals.push(on_both(&av[i], &bv[j])?);
                        i += 1;
                        j += 1;
                    }
                }
            }
        }
        if i < ak.len() {
            keys.extend_from_slice(&ak[i..]);
            vals.extend_from_slice(&av[i..]);
        }
        if j < bk.len() {
            keys.extend_from_slice(&bk[j..]);
            vals.extend_from_slice(&bv[j..]);
        }
        Ok(gc(Object::from_sorted(Keys::new(keys), vals)))
    }
    pub fn del(&self, key: &Sym) -> Gc<Object> {
        let Some(i) = self.index(key) else {
            return gc(Object::from_sorted(self.keys.clone(), self.vals.borrow().clone()));
        };
        let mut keys = Vec::with_capacity(self.keys.len() - 1);
        keys.extend_from_slice(&self.keys[..i]);
        keys.extend_from_slice(&self.keys[i + 1..]);
        let cur = self.vals.borrow();
        let mut vals = Vec::with_capacity(cur.len() - 1);
        vals.extend_from_slice(&cur[..i]);
        vals.extend_from_slice(&cur[i + 1..]);
        gc(Object::from_sorted(Keys::new(keys), vals))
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
// The entries are in a list (with None tombstones for deleted entries on mutables, lazily compacted so
// deletion is O(1) amortized and capacity shrinks after spikes), and the index is an open addressed
// table of their places: a key is in the first free slot from where its hash says, with (part of) that
// hash, so most other keys are passed without comparing. A small table has no index.
#[derive(Clone, Default)]
pub struct Table {
    entries: Vec<Option<(Value, Value)>>,
    live: usize,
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
    #[inline]
    pub fn len(&self) -> usize {
        self.live
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
    #[inline]
    pub fn is_dense(&self) -> bool {
        self.live == self.entries.len()
    }
    #[inline]
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &(Value, Value)> + '_ {
        self.entries.iter().flatten()
    }
    #[inline]
    pub fn first(&self) -> Option<&(Value, Value)> {
        self.iter().next()
    }
    #[inline]
    pub fn last(&self) -> Option<&(Value, Value)> {
        self.iter().next_back()
    }
    /// logical nth live entry (0-based): O(1) when dense or at either end
    pub fn nth(&self, idx: usize) -> Option<&(Value, Value)> {
        if idx >= self.live {
            return None;
        }
        if self.is_dense() {
            return self.entries[idx].as_ref();
        }
        if idx == 0 {
            return self.first();
        }
        if idx == self.live - 1 {
            return self.last();
        }
        self.iter().nth(idx)
    }
    /// next live entry at or after raw index *at; updates *at to its raw index
    pub fn next_raw(&self, at: &mut usize) -> Option<&(Value, Value)> {
        while let Some(slot) = self.entries.get(*at) {
            if let Some(e) = slot {
                return Some(e);
            }
            *at += 1;
        }
        None
    }
    /// raw entry at slot index (caller guarantees it is live, e.g. from places()/next_like())
    #[inline]
    pub fn entry_at(&self, raw: usize) -> &(Value, Value) {
        self.entries[raw].as_ref().expect("live table entry")
    }
    pub fn get(&self, k: &Value) -> Option<&Value> {
        self.slot_index(k).and_then(|i| self.entries[i].as_ref().map(|e| &e.1))
    }
    pub fn has(&self, k: &Value) -> bool {
        self.slot_index(k).is_some()
    }
    /// internal raw index in entries
    fn slot_index(&self, k: &Value) -> Option<usize> {
        if self.slots.is_empty() {
            return self.scan(k);
        }
        self.find(k, key_hash(k)).ok()
    }
    /// logical 0-based position among live entries
    pub fn position(&self, k: &Value) -> Option<usize> {
        let raw = self.slot_index(k)?;
        if self.is_dense() {
            return Some(raw);
        }
        Some(self.entries[..raw].iter().filter(|e| e.is_some()).count())
    }

    #[inline]
    pub fn has_index(&self) -> bool {
        !self.slots.is_empty()
    }
    /// the raw places of all live entries, in any order, with the hash of their keys if there is an index
    pub fn places(&self) -> impl Iterator<Item = (usize, Option<u32>)> + '_ {
        let small = if self.has_index() { 0 } else { self.entries.len() };
        let slots = self.slots.iter().filter(|s| s.at != FREE).map(|s| (s.at as usize, Some(s.hash)));
        (0..small).filter(|&at| self.entries[at].is_some()).map(|at| (at, None)).chain(slots)
    }
    /// the raw places of the keys that can be one with this hash, one for each call, with a cursor from 0;
    /// those of all live keys when there is no index
    #[inline]
    pub fn next_like(&self, hash: u32, cursor: &mut usize) -> Option<usize> {
        if !self.has_index() {
            while *cursor < self.entries.len() {
                let at = *cursor;
                *cursor += 1;
                if self.entries[at].is_some() {
                    return Some(at);
                }
            }
            return None;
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

    /// the raw place of k in a small table
    fn scan(&self, k: &Value) -> Option<usize> {
        check_hashable(k);
        match k {
            // most keys: no need to look at the type of both each time
            Value::Str(s) => self.entries.iter().position(|e| matches!(e, Some((Value::Str(t), _)) if s == t)),
            k => self.entries.iter().position(|e| matches!(e, Some((ek, _)) if same_key(ek, k))),
        }
    }
    #[inline]
    fn first_slot(&self, hash: u32) -> usize {
        hash as usize >> (32 - self.slots.len().trailing_zeros())
    }
    /// the raw place of k in entries, or the slot to put it in
    fn find(&self, k: &Value, hash: u32) -> Result<usize, usize> {
        let mut s = self.first_slot(hash);
        loop {
            let slot = self.slots[s];
            if slot.at == FREE {
                return Err(s);
            }
            if slot.hash == hash && value_eq(&self.entry_at(slot.at as usize).0, k) {
                return Ok(slot.at as usize);
            }
            s = (s + 1) & (self.slots.len() - 1);
        }
    }
    fn slots_for(live: usize) -> usize {
        (live * 2).max(4 * SMALL).next_power_of_two()
    }
    /// grow index keeping existing slot hashes (entries must be dense)
    fn reindex_grow(&mut self, size: usize) {
        assert!(size <= FREE as usize / 2, "too many keys");
        let old = std::mem::replace(&mut self.slots, vec![Slot { hash: 0, at: FREE }; size].into());
        if old.is_empty() {
            for at in 0..self.entries.len() {
                if let Some((k, _)) = &self.entries[at] {
                    let hash = key_hash(k);
                    self.place(Slot { hash, at: at as u32 });
                }
            }
        }
        for slot in old.iter().filter(|s| s.at != FREE) {
            self.place(*slot);
        }
    }
    /// rebuild index from scratch after compacting entries
    fn reindex_fresh(&mut self, size: usize) {
        assert!(size <= FREE as usize / 2, "too many keys");
        self.slots = vec![Slot { hash: 0, at: FREE }; size].into();
        for at in 0..self.entries.len() {
            if let Some((k, _)) = &self.entries[at] {
                let hash = key_hash(k);
                self.place(Slot { hash, at: at as u32 });
            }
        }
    }
    fn place(&mut self, slot: Slot) {
        let mut s = self.first_slot(slot.hash);
        while self.slots[s].at != FREE {
            s = (s + 1) & (self.slots.len() - 1);
        }
        self.slots[s] = slot;
    }
    /// remove tombstones, shrink backing storage if oversized, and size slots to live entries
    pub fn compact(&mut self) {
        if self.live == 0 {
            self.clear();
            return;
        }
        if !self.is_dense() {
            self.entries.retain(Option::is_some);
            if self.entries.capacity() > 4 * SMALL && self.entries.len() * 4 < self.entries.capacity() {
                self.entries.shrink_to(self.entries.len() * 2);
            }
        }
        if self.live <= SMALL {
            self.slots = Box::new([]);
        } else {
            let target = Self::slots_for(self.live);
            self.reindex_fresh(target);
        }
    }
    /// return a dense clone (zero tombstones), for immutable Map/Set
    pub fn to_dense(&self) -> Table {
        if self.is_dense() {
            return self.clone();
        }
        let mut t = Table::new();
        t.entries = self.entries.iter().filter(|e| e.is_some()).cloned().collect();
        t.live = t.entries.len();
        if t.live > SMALL {
            let target = Self::slots_for(t.live);
            t.reindex_fresh(target);
        }
        t
    }

    /// set k to v; returns the old value
    pub fn set(&mut self, k: Value, v: Value) -> Option<Value> {
        if self.slots.is_empty() {
            if let Some(i) = self.scan(&k) {
                return Some(std::mem::replace(&mut self.entries[i].as_mut().unwrap().1, v));
            }
            self.entries.push(Some((k, v)));
            self.live += 1;
            if self.live > SMALL {
                if !self.is_dense() {
                    self.entries.retain(Option::is_some);
                }
                self.reindex_grow(4 * SMALL);
            } else if self.entries.len() > 2 * SMALL {
                self.entries.retain(Option::is_some);
            }
            return None;
        }
        let hash = key_hash(&k);
        match self.find(&k, hash) {
            Ok(i) => return Some(std::mem::replace(&mut self.entries[i].as_mut().unwrap().1, v)),
            Err(s) => {
                let at = self.entries.len();
                self.slots[s] = Slot { hash, at: at as u32 };
                self.entries.push(Some((k, v)));
                self.live += 1;
            }
        }
        if self.live > self.slots.len() / 4 * 3 {
            if self.is_dense() {
                self.reindex_grow(self.slots.len() * 2);
            } else {
                self.compact();
            }
        } else if self.entries.len() >= self.slots.len() {
            self.compact();
        }
        None
    }
    pub fn del(&mut self, k: &Value) -> Option<Value> {
        let i = self.slot_index(k)?;
        if !self.slots.is_empty() {
            self.free_slot(key_hash(k), i as u32);
        }
        let (_, v) = self.entries[i].take().expect("live entry");
        self.live -= 1;
        if self.live == 0 {
            self.clear();
            return Some(v);
        }
        if self.entries.len() > 2 * SMALL && self.live * 2 <= self.entries.len() {
            self.compact();
        }
        Some(v)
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
    for (k, v) in table.iter() {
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
    table.iter().all(|(k, v)| k.acyclic() && v.acyclic())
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
            assert!(table.iter().zip(&list).all(|(e, l)| e.0.as_int() == Some(l.0) && e.1.as_int() == Some(l.1)));
        }
    }

    #[test]
    fn table_del_shrinks_slots_and_scales_linearly() {
        let mut table = Table::new();
        let n = 20_000i64;
        for i in 0..n {
            table.set(Value::Int(i), Value::Int(i * 10));
        }
        let start = std::time::Instant::now();
        for i in 0..(n - 10) {
            assert_eq!(table.del(&Value::Int(i)).and_then(|v| v.as_int()), Some(i * 10));
        }
        let elapsed = start.elapsed();
        assert_eq!(table.len(), 10);
        for (idx, i) in ((n - 10)..n).enumerate() {
            assert_eq!(table.position(&Value::Int(i)), Some(idx));
            assert_eq!(table.get(&Value::Int(i)).and_then(|v| v.as_int()), Some(i * 10));
        }
        assert!(
            table.slots.len() <= 128,
            "Table::del never shrank slots: still {} slots for {} live entries",
            table.slots.len(),
            table.len()
        );
        assert!(
            elapsed.as_millis() < 200,
            "Table::del scaled quadratically: deleting {} entries took {:?}",
            n - 10,
            elapsed
        );
    }
}
