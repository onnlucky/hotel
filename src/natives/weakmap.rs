// WeakMap and WeakValueMap: maps that do not keep their keys, or their values. An entry is there for as
// long as something else holds its key (WeakMap) or its value (WeakValueMap); when the last reference to
// that goes, the entry goes with it, at once.
//
//   WeakMap        data about an object: keys compare by identity, the value lives as long as its key
//   WeakValueMap   one object for a name: keys are kept and compare by value, the value may go
//
// The weak side is held without counting it (`ManuallyDrop`, never dropped). That is safe because no
// entry outlives it: such a value has the WEAK bit in its header, and freeing one (heap.rs) calls `died`
// first, which removes the entries it is in. HOLDERS says which those are. That is done as soon as its
// count is zero, also when the value then waits to be freed. So whatever is in a table is alive, and `get`
// (or `clear`, which runs while values are freed) only has to clone it.
//
// In a WeakMap a value often refers to its key (`meta[node] = [node]`). If the map held the value, the
// key would never go. So for the cycle collector the key holds it: tracing a key names its values
// (`trace_owned`), the map names nothing, and the key and its value are a cycle like any other. What is
// left: a map that only a value in it holds stays for as long as the key of that value.
//
// The keys of a WeakValueMap are held twice, by its table and by HOLDERS, so its trace names each twice.
//
// A value only a cycle holds is still alive until the cycle collector finds it. While a journal has
// recorded a map, it holds the entries the map had, as an undo puts them back.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::rc::{Rc, Weak};

use crate::args::Args;
use crate::collections::{Key, Table};
use crate::heap::{gc, Gc};
use crate::ops::{value_eq, value_hash};
use crate::undefined::Cause;
use crate::value::Value;
use crate::vm::{downcast_opaque, opaque, Flow, Opaque, Vm};

/// hashes a number that is an address or a hash already: only mixes it
#[derive(Default, Clone, Copy)]
struct Mix(u64);
impl std::hash::Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(*b as u64));
    }
    fn write_u64(&mut self, n: u64) {
        let h = (self.0 ^ n).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ h >> 32; // the low bits of an address are always 0, a HashMap looks at those
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64)
    }
}
type MixMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Mix>>;

thread_local! {
    /// address of a value -> the entries that are there only as long as it is
    static HOLDERS: RefCell<MixMap<usize, Holders>> = RefCell::new(MixMap::default());
}

enum Holder {
    /// it is the key of an entry
    Key(Weak<KeyTable>),
    /// it is the value of the entry with this key
    Value(Weak<ValueTable>, Value),
}

/// which entry a Holder is about, to find it
enum Which<'a> {
    Key(&'a KeyTable),
    Value(&'a ValueTable, &'a Value),
}
impl Which<'_> {
    fn is(&self, h: &Holder) -> bool {
        match (self, h) {
            (Which::Key(table), Holder::Key(t)) => std::ptr::eq(t.as_ptr(), *table),
            (Which::Value(table, key), Holder::Value(t, k)) => std::ptr::eq(t.as_ptr(), *table) && value_eq(k, key),
            _ => false,
        }
    }
    fn hash(&self) -> u64 {
        match self {
            Which::Key(table) => *table as *const KeyTable as u64,
            Which::Value(table, key) => (*table as *const ValueTable as u64).rotate_left(32) ^ value_hash(key),
        }
    }
}
impl Holder {
    fn hash(&self) -> u64 {
        match self {
            Holder::Key(t) => t.as_ptr() as u64,
            Holder::Value(t, k) => (t.as_ptr() as u64).rotate_left(32) ^ value_hash(k),
        }
    }
}

/// the entries of one value: nearly always one, so that is kept without a list
enum Holders {
    One(Holder),
    Few(Vec<Holder>),
    /// by Holder::hash, so that finding one does not look at all
    Many(MixMap<u64, Vec<Holder>>),
}
const FEW: usize = 16;

impl Holders {
    fn add(&mut self, h: Holder) {
        match self {
            Holders::Many(m) => m.entry(h.hash()).or_default().push(h),
            Holders::Few(l) if l.len() < FEW => l.push(h),
            _ => {
                let old = std::mem::replace(self, Holders::Few(vec![]));
                *self = match old {
                    Holders::One(one) => Holders::Few(vec![one, h]),
                    Holders::Few(l) => {
                        let mut m = MixMap::default();
                        for h in l.into_iter().chain([h]) {
                            m.entry(h.hash()).or_insert_with(Vec::new).push(h);
                        }
                        Holders::Many(m)
                    }
                    many => many,
                };
            }
        }
    }

    /// take out the one for this entry, unless it is the only one
    fn take(&mut self, which: &Which) -> Option<Holder> {
        fn from(l: &mut Vec<Holder>, which: &Which) -> Option<Holder> {
            l.iter().position(|h| which.is(h)).map(|i| l.swap_remove(i))
        }
        match self {
            Holders::One(_) => None,
            Holders::Few(l) => from(l, which),
            Holders::Many(m) => {
                let mut hash = which.hash();
                if !m.get(&hash).is_some_and(|l| l.iter().any(|h| which.is(h))) {
                    // a key that hashes differently now, see remove_dead
                    hash = *m.iter().find(|(_, l)| l.iter().any(|h| which.is(h)))?.0;
                }
                let l = m.get_mut(&hash)?;
                let h = from(l, which);
                if l.is_empty() {
                    m.remove(&hash);
                }
                h
            }
        }
    }

    /// whether which is the only one
    fn is_last(&self, which: &Which) -> bool {
        match self {
            Holders::One(h) => which.is(h),
            Holders::Few(l) => matches!(&l[..], [h] if which.is(h)),
            Holders::Many(m) => m.len() == 1 && m.values().all(|l| matches!(&l[..], [h] if which.is(h))),
        }
    }

    fn each(&self, mut f: impl FnMut(&Holder)) {
        match self {
            Holders::One(h) => f(h),
            Holders::Few(l) => l.iter().for_each(f),
            Holders::Many(m) => m.values().flatten().for_each(f),
        }
    }
}

// Dropping an entry can free values, and so call `died`: never do it while HOLDERS or a table is borrowed.

/// the end of a thread: HOLDERS is gone, and values may be freed without telling the tables
fn ending() -> bool {
    HOLDERS.try_with(|_| ()).is_err()
}

fn hold(addr: usize, holder: Holder) {
    use std::collections::hash_map::Entry;
    HOLDERS.with(|h| match h.borrow_mut().entry(addr) {
        Entry::Vacant(e) => {
            e.insert(Holders::One(holder));
        }
        Entry::Occupied(mut e) => e.get_mut().add(holder),
    });
}

/// v is no longer in this entry; gives what said so, to be dropped when nothing is borrowed
#[must_use]
fn forget(v: &Value, which: Which) -> Option<Holder> {
    let addr = v.heap_addr()?;
    let r = HOLDERS.try_with(|h| {
        let mut holders = h.borrow_mut();
        let of = holders.get_mut(&addr)?;
        if !of.is_last(&which) {
            return of.take(&which);
        }
        v.set_weak(false);
        match holders.remove(&addr)? {
            Holders::One(h) => Some(h),
            Holders::Few(mut l) => l.pop(),
            Holders::Many(m) => m.into_values().flatten().next(),
        }
    });
    r.ok().flatten()
}

/// the entries a dead value was in, taken out of their tables; dropping it drops what they held
#[derive(Default)]
pub struct Dead {
    keyed: Vec<KeyEntry>,
    valued: Vec<(Key, Entry)>,
    tables: (Vec<Rc<KeyTable>>, Vec<Rc<ValueTable>>),
    _holders: Option<Holders>,
}

/// a value with the WEAK bit is dead (heap.rs): take the entries it is in out of their tables, so that
/// none has it any more. This drops nothing: dropping an entry can free another map the value is in, and
/// needs the host's stack, so the caller does it when it can
#[cold]
pub fn died(addr: usize) -> Dead {
    let mut dead = Dead::default();
    let Ok(Some(holders)) = HOLDERS.try_with(|h| h.borrow_mut().remove(&addr)) else { return dead };
    holders.each(|h| match h {
        Holder::Key(t) => {
            if let Some(t) = t.upgrade() {
                dead.keyed.extend(t.remove_at(addr));
                dead.tables.0.push(t);
            }
        }
        Holder::Value(t, k) => {
            if let Some(t) = t.upgrade() {
                dead.valued.extend(t.remove_dead(k, addr));
                dead.tables.1.push(t);
            }
        }
    });
    dead._holders = Some(holders);
    dead
}

/// name the values a key with the WEAK bit holds, for the cycle collector (heap.rs)
#[cold]
pub fn trace_owned(addr: usize, t: &mut crate::heap::Tracer) {
    let _ = HOLDERS.try_with(|h| {
        let Ok(holders) = h.try_borrow() else { return };
        let Some(of) = holders.get(&addr) else { return };
        of.each(|h| {
            let Holder::Key(table) = h else { return };
            let Some(table) = table.upgrade() else { return };
            if let Ok(entries) = table.entries.try_borrow() {
                if let Some(e) = entries.get(&addr) {
                    t.value(&e.value);
                }
            };
        });
    });
}

/// a key with the WEAK bit is garbage: let go of the values it holds
#[cold]
pub fn clear_owned(addr: usize) {
    let mut tables: Vec<Rc<KeyTable>> = vec![];
    let _ = HOLDERS.try_with(|h| {
        if let Some(of) = h.borrow().get(&addr) {
            of.each(|h| {
                if let Holder::Key(t) = h {
                    tables.extend(t.upgrade());
                }
            });
        }
    });
    let gone: Vec<_> = tables.iter().map(|t| t.remove_at(addr)).collect();
    drop(gone);
}

/// entries in the order they were added
fn in_order(mut all: Vec<(u64, Value, Value)>) -> Vec<(Value, Value)> {
    all.sort_by_key(|e| e.0);
    all.into_iter().map(|(_, k, v)| (k, v)).collect()
}

// ---- weak keys ----

struct KeyEntry {
    key: ManuallyDrop<Value>,
    value: Value,
    at: u64,
}

/// address of the key -> entry
#[derive(Default)]
struct KeyTable {
    entries: RefCell<MixMap<usize, KeyEntry>>,
    added: Cell<u64>,
    version: Cell<i64>,
}

/// can v be a key: a value that is compared by identity
pub fn can_be_key(v: &Value) -> bool {
    match v {
        Value::MList(_) | Value::MMap(_) | Value::MSet(_) => true,
        Value::Closure(_) | Value::Native(_) | Value::Class(_) | Value::UClass(_) => true,
        Value::UObject(o) => o.cls.mutable,
        Value::Opaque(o) => o.hash().is_none(),
        _ => false,
    }
}

impl KeyTable {
    fn get(&self, key: &Value) -> Option<Value> {
        self.entries.borrow().get(&key.heap_addr()?).map(|e| e.value.clone())
    }

    /// key is one that can_be_key
    fn set(self: &Rc<Self>, key: &Value, value: Value) {
        let Some(addr) = key.heap_addr() else { return };
        let mut value = value;
        if let Some(e) = self.entries.borrow_mut().get_mut(&addr) {
            std::mem::swap(&mut e.value, &mut value); // the old one is dropped at the end
            return;
        }
        key.set_weak(true);
        key.may_cycle_now();
        hold(addr, Holder::Key(Rc::downgrade(self)));
        self.added.set(self.added.get() + 1);
        // not counted: this copy is never dropped
        let key = unsafe { ManuallyDrop::new(std::ptr::read(key)) };
        self.entries.borrow_mut().insert(addr, KeyEntry { key, value, at: self.added.get() });
    }

    fn del(&self, key: &Value) -> Option<Value> {
        let removed = self.entries.borrow_mut().remove(&key.heap_addr()?);
        let e = removed?;
        self.forget(key);
        Some(e.value)
    }

    fn forget(&self, key: &Value) {
        drop(forget(key, Which::Key(self)));
    }

    fn clear(&self) {
        if ending() {
            return;
        }
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        // hold all keys first: dropping a value can drop the last reference to another key
        let keys: Vec<Value> = entries.values().map(|e| (*e.key).clone()).collect();
        for key in &keys {
            self.forget(key);
        }
        drop(entries);
    }

    fn pairs(&self) -> Vec<(Value, Value)> {
        let entries = self.entries.borrow();
        in_order(entries.values().map(|e| (e.at, (*e.key).clone(), e.value.clone())).collect())
    }

    /// the key at addr is being freed: remove its entry, and give it to be dropped later
    fn remove_at(&self, addr: usize) -> Option<KeyEntry> {
        self.version.set(self.version.get() + 1);
        self.entries.borrow_mut().remove(&addr)
    }
}

impl Drop for KeyTable {
    fn drop(&mut self) {
        self.clear()
    }
}

// ---- weak values ----

struct Entry {
    value: ManuallyDrop<Value>,
    /// entries are numbered as they are added, for toMap
    at: u64,
}
impl Entry {
    fn addr(&self) -> usize {
        self.value.heap_addr().unwrap_or(0)
    }
}

#[derive(Default)]
struct ValueTable {
    entries: RefCell<MixMap<Key, Entry>>,
    added: Cell<u64>,
    version: Cell<i64>,
}

impl ValueTable {
    fn get(&self, key: &Value) -> Option<Value> {
        self.entries.borrow().get(Key::of(key)).map(|e| (*e.value).clone())
    }

    /// value is one that can_be_weak
    fn set(self: &Rc<Self>, key: &Value, value: &Value) {
        let Some(addr) = value.heap_addr() else { return };
        // not counted: this copy is never dropped
        let copy = unsafe { ManuallyDrop::new(std::ptr::read(value)) };
        let mut entries = self.entries.borrow_mut();
        if let Some(e) = entries.get_mut(Key::of(key)) {
            // only moves the Holder, nothing is dropped
            if e.addr() == addr {
                return;
            }
            let holder = forget(&e.value, Which::Value(self, key));
            e.value = copy;
            value.set_weak(true);
            hold(addr, holder.unwrap_or_else(|| Holder::Value(Rc::downgrade(self), key.clone())));
            return;
        }
        value.set_weak(true);
        hold(addr, Holder::Value(Rc::downgrade(self), key.clone()));
        self.added.set(self.added.get() + 1);
        entries.insert(Key(key.clone()), Entry { value: copy, at: self.added.get() });
    }

    fn del(&self, key: &Value) -> Option<Value> {
        let removed = self.entries.borrow_mut().remove_entry(Key::of(key));
        let (key, e) = removed?;
        let value = (*e.value).clone();
        self.forget(&key.0, &value);
        Some(value)
    }

    fn forget(&self, key: &Value, value: &Value) {
        drop(forget(value, Which::Value(self, key)));
    }

    fn clear(&self) {
        if ending() {
            return;
        }
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        // hold all values first: forgetting one can drop a key that is the last to hold another
        let entries: Vec<(Key, Value)> = entries.into_iter().map(|(k, e)| (k, (*e.value).clone())).collect();
        for (key, value) in &entries {
            self.forget(&key.0, value);
        }
    }

    fn pairs(&self) -> Vec<(Value, Value)> {
        let entries = self.entries.borrow();
        in_order(entries.iter().map(|(k, e)| (e.at, k.0.clone(), (*e.value).clone())).collect())
    }

    /// the value at addr is being freed: remove its entry for key, and give it to be dropped later
    fn remove_dead(&self, key: &Value, addr: usize) -> Vec<(Key, Entry)> {
        let key = Key::of(key);
        let mut entries = self.entries.borrow_mut();
        let mut dead = vec![];
        if entries.get(key).is_some_and(|e| e.addr() == addr) {
            dead.extend(entries.remove_entry(key));
        } else {
            // a key that hashes differently now (an object that was not fully constructed): look at all,
            // an entry of a freed value must not stay
            let (gone, kept) = std::mem::take(&mut *entries).into_iter().partition(|(_, e)| e.addr() == addr);
            *entries = kept;
            let gone: MixMap<Key, Entry> = gone;
            dead.extend(gone);
        }
        self.version.set(self.version.get() + 1);
        dead
    }
}

impl Drop for ValueTable {
    fn drop(&mut self) {
        self.clear()
    }
}

// ---- the maps ----

enum Weakly {
    Keys(Rc<KeyTable>),
    Values(Rc<ValueTable>),
}

/// a WeakMap or a WeakValueMap
pub struct WeakMap {
    table: Weakly,
    pub epoch: Cell<i64>, // see journal.rs
    lock: crate::task::Lock,
}

macro_rules! table {
    ($m:expr, $t:ident => $e:expr) => {
        match &$m.table {
            Weakly::Keys($t) => $e,
            Weakly::Values($t) => $e,
        }
    };
}

impl WeakMap {
    fn new(table: Weakly) -> WeakMap {
        WeakMap { table, epoch: Cell::new(crate::journal::epoch_now()), lock: Default::default() }
    }
    fn len(&self) -> usize {
        table!(self, t => t.entries.borrow().len())
    }
    fn get(&self, key: &Value) -> Option<Value> {
        table!(self, t => t.get(key))
    }
    fn set(&self, key: &Value, value: &Value) {
        match &self.table {
            Weakly::Keys(t) => t.set(key, value.clone()),
            Weakly::Values(t) => t.set(key, value),
        }
    }
    fn del(&self, key: &Value) -> Option<Value> {
        table!(self, t => t.del(key))
    }
    fn clear(&self) {
        table!(self, t => t.clear())
    }
    /// the entries, in the order they were added
    fn pairs(&self) -> Vec<(Value, Value)> {
        table!(self, t => t.pairs())
    }
    pub fn version(&self) -> i64 {
        table!(self, t => t.version.get())
    }
    /// an undo puts these entries back
    pub fn restore(&self, pairs: Vec<(Value, Value)>) {
        self.clear();
        for (k, v) in &pairs {
            self.set(k, v);
        }
    }
}

impl Opaque for WeakMap {
    fn kind_name(&self) -> &'static str {
        match self.table {
            Weakly::Keys(_) => "WeakMap",
            Weakly::Values(_) => "WeakValueMap",
        }
    }
    fn to_text(&self, v: &Value) -> String {
        format!("<{}@{} {}>", self.kind_name(), crate::print::addr_text(v), self.len())
    }
    fn lock(&self) -> Option<&crate::task::Lock> {
        Some(&self.lock)
    }
}

impl crate::heap::Trace for WeakMap {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        let Weakly::Values(table) = &self.table else { return }; // see trace_owned
        if let Ok(entries) = table.entries.try_borrow() {
            for k in entries.keys() {
                t.value(&k.0);
                t.value(&k.0); // the one in HOLDERS
            }
        };
    }
    fn clear_cells(&self) {
        self.clear()
    }
}

impl crate::journal::Journaled for WeakMap {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn bump(&self) {
        table!(self, t => t.version.set(t.version.get() + 1))
    }
    fn save(this: &Gc<Self>) -> crate::journal::Entry {
        crate::journal::Entry::WeakMap(this.clone(), this.pairs())
    }
}

/// v when it is a WeakMap or a WeakValueMap
pub fn weakmap_of(v: Option<&Value>) -> Option<Gc<WeakMap>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<WeakMap>(o),
        _ => None,
    }
}

// ---- the natives, the same for both ----

fn target(vm: &mut Vm, args: &Gc<Args>) -> Result<Gc<WeakMap>, Flow> {
    weakmap_of(args.target.as_ref()).ok_or_else(|| vm.fail("expected a WeakMap or WeakValueMap"))
}
/// the same to only look at it, without counting a reference
fn peek<'a>(vm: &mut Vm, args: &'a Gc<Args>) -> Result<&'a WeakMap, Flow> {
    args.target.as_ref().and_then(opaque::<WeakMap>).ok_or_else(|| vm.fail("expected a WeakMap or WeakValueMap"))
}

macro_rules! ok {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(f) => return f,
        }
    };
}

fn make(vm: &mut Vm, args: &Gc<Args>, table: Weakly) -> Flow {
    let m = WeakMap::new(table);
    if args.size() > 0 {
        return vm.fail(format!("{}.new takes no arguments", m.kind_name()));
    }
    Value::Opaque(crate::heap::gc_opaque(m)).into()
}

//. WeakMap.new: a new, empty `WeakMap`
pub fn new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    make(vm, args, Weakly::Keys(Default::default()))
}
//. WeakValueMap.new: a new, empty `WeakValueMap`
pub fn new_values(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    make(vm, args, Weakly::Values(Default::default()))
}

//. WeakMap.size: how many entries there are now
pub fn size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = ok!(peek(vm, args));
    Value::Int(m.len() as i64).into()
}

//. WeakMap.get(key, default): the value of `key`, or `default` if it has none; `map[key]` does the same, without `default`
//
//. WeakValueMap.get(key, default): the value of `key`, or `default` if it is not there or no longer in use
//. `map[key]` does the same, without `default`; without one a missing value is undefined
pub fn get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = ok!(peek(vm, args));
    let Some(key) = args.get(0) else { return vm.fail("expected a key") };
    m.get(key).or_else(|| args.get(1).cloned()).unwrap_or_else(|| Value::undef_cause(Cause::Key(None))).into()
}

//. WeakMap.has(key): true if `key` has a value
//
//. WeakValueMap.has(key): true if `key` is there, and its value still in use
pub fn has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = ok!(peek(vm, args));
    let Some(key) = args.get(0) else { return vm.fail("expected a key") };
    Value::Bool(m.get(key).is_some()).into()
}

//. WeakMap.set(key, value): set the value of `key`; `map[key] = value` does the same; returns the value
//. throws for a key that compares by value, like a string or a list: an equal one could be made at any time
//
//. WeakValueMap.set(key, value): add `key`, or replace its value; `map[key] = value` does the same; returns the value
//. strings, numbers, booleans and null throw as a value: they are copied around, so nobody holds on to one
pub fn set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = ok!(target(vm, args));
    let (Some(key), Some(value)) = (args.get(0), args.get(1)) else { return vm.fail("expected a key and a value") };
    match m.table {
        Weakly::Keys(_) if !can_be_key(key) => {
            return vm.fail(format!(
                "a WeakMap cannot have {} as a key: its keys are mutable objects and collections, functions and the like, not values",
                crate::preview::preview(key)
            ))
        }
        Weakly::Values(_) if !value.can_be_weak() => {
            return vm.fail(format!(
                "a WeakValueMap cannot hold {}: its values are objects, collections and the like, not plain values",
                crate::preview::preview(value)
            ))
        }
        _ => {}
    }
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.set(key, value);
    value.clone().into()
}

//. WeakMap.del(*keys): remove the keys; returns the value each had, or undefined
pub fn del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = ok!(target(vm, args));
    if let Some(f) = vm.change(&m) {
        return f;
    }
    let mut had: Vec<Value> = args.positional().iter().map(|k| m.del(k).unwrap_or_else(Value::undef)).collect();
    match had.len() {
        0 => Value::undef().into(),
        1 => had.remove(0).into(),
        _ => Value::Result(gc(had)).into(),
    }
}

//. WeakMap.clear: remove all entries; returns the map
pub fn clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = ok!(target(vm, args));
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.clear();
    args.target.clone().unwrap_or(Value::Null).into()
}

//. WeakMap.toMap: a `Map` of the entries there are now, in the order they were added; it does keep its keys and values
pub fn to_map(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = ok!(target(vm, args));
    let mut table = Table::new();
    for (k, v) in m.pairs() {
        table.set(k, v);
    }
    Value::Map(gc(crate::collections::Map { table })).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::MList;

    fn mlist(items: Vec<Value>) -> Value {
        Value::MList(gc(MList::new(items)))
    }
    fn values() -> WeakMap {
        WeakMap::new(Weakly::Values(Default::default()))
    }
    fn keys() -> WeakMap {
        WeakMap::new(Weakly::Keys(Default::default()))
    }
    fn push(l: &Value, v: &Value) {
        let Value::MList(l) = l else { panic!("not a list") };
        l.items.borrow_mut().push(v.clone());
    }
    fn holders() -> usize {
        HOLDERS.with(|h| h.borrow().len())
    }

    #[test]
    fn goes_with_the_value() {
        let m = values();
        let (v, w) = (mlist(vec![]), mlist(vec![]));
        m.set(&Value::Int(1), &v);
        m.set(&Value::Int(2), &v);
        m.set(&Value::Int(1), &w);
        assert_eq!(m.pairs().len(), 2);
        drop(v);
        assert!(m.get(&Value::Int(2)).is_none());
        assert!(m.get(&Value::Int(1)).unwrap().same(&w));
        drop(m);
        assert_eq!(holders(), 0);
        drop(w);
    }

    #[test]
    fn a_held_value_is_not_changed_in_place() {
        let m = values();
        let mut list = gc(crate::collections::List::new(vec![]));
        assert!(Gc::get_mut_acyclic(&mut list).is_some());
        m.set(&Value::Int(1), &Value::List(list.clone()));
        assert!(Gc::get_mut_acyclic(&mut list).is_none());
        m.clear();
        assert!(Gc::get_mut_acyclic(&mut list).is_some());
    }

    #[test]
    fn a_dying_key_takes_others_along() {
        // the key of the first entry holds the value of the second
        let m = values();
        let (a, b) = (mlist(vec![]), mlist(vec![]));
        m.set(&mlist(vec![b.clone()]), &a);
        m.set(&Value::Int(2), &b);
        drop(b);
        assert_eq!(m.pairs().len(), 2);
        drop(a);
        assert_eq!(m.pairs().len(), 0);
        assert_eq!(holders(), 0);
    }

    #[test]
    fn a_dying_key_takes_a_map_along() {
        // v is in m and in other, and m's key for it holds other
        let m = values();
        let other = Gc::new(values());
        let v = mlist(vec![]);
        other.set(&Value::Int(1), &v);
        m.set(&mlist(vec![Value::Opaque(other.into_opaque())]), &v);
        drop(v);
        assert_eq!(m.pairs().len(), 0);
        assert_eq!(holders(), 0);
    }

    /// v in so many lists in each other, that hold nothing else
    fn deep(v: Value, depth: usize) -> Value {
        (0..depth).fold(v, |v, _| Value::list(vec![v]))
    }

    #[test]
    fn a_map_freed_while_what_it_has_waits() {
        // freed in one go: the map, and deep in a list its only key or value, around the depth from which
        // values wait to be freed (heap.rs); the map goes before or after it
        for depth in (0..5).chain(90..110).chain([250]) {
            for (weak_keys, map_first) in [(true, true), (true, false), (false, true), (false, false)] {
                let (m, v) = (if weak_keys { keys() } else { values() }, mlist(vec![]));
                // what the entry holds is in another map again
                let (other, held) = (keys(), mlist(vec![]));
                other.set(&held, &Value::Int(1));
                match weak_keys {
                    true => m.set(&v, &deep(held, depth)),
                    false => m.set(&{ held }, &v),
                }
                let (m, v) = (Value::Opaque(Gc::new(m).into_opaque()), deep(v, depth));
                drop(Value::list(if map_first { vec![m, v] } else { vec![v, m] }));
                assert_eq!(other.pairs().len(), 0);
                assert_eq!(holders(), 0);
            }
        }
    }

    #[test]
    fn a_long_chain_through_maps_goes_at_once() {
        // each key is the only one to hold the next: through its entry, and as its element
        let (m, by_name) = (keys(), values());
        let mut first = mlist(vec![]);
        for i in 0..100_000 {
            let next = if i % 2 == 0 { mlist(vec![first]) } else { let k = mlist(vec![]); m.set(&k, &first); k };
            by_name.set(&Value::Int(i), &next);
            first = next;
        }
        assert_eq!(by_name.pairs().len(), 100_000);
        drop(first);
        assert_eq!((m.pairs().len(), by_name.pairs().len(), holders()), (0, 0, 0));
    }

    #[test]
    fn clear_when_keys_hold_values() {
        // each key is the only one to hold the value of another entry
        let m = values();
        let vs: Vec<Value> = (0..20).map(|_| mlist(vec![])).collect();
        for i in 0..20 {
            m.set(&mlist(vec![vs[(i + 7) % 20].clone()]), &vs[i]);
        }
        drop(vs);
        assert_eq!(m.pairs().len(), 20);
        m.clear();
        assert_eq!(m.pairs().len(), 0);
        assert_eq!(holders(), 0);
    }

    #[test]
    fn values_and_maps_in_cycles() {
        let m = values();
        let v = mlist(vec![]);
        if let Value::MList(l) = &v {
            l.items.borrow_mut().push(v.clone());
        }
        m.set(&Value::Int(1), &v);
        drop(v);
        assert_eq!(m.pairs().len(), 1);
        crate::heap::collect();
        assert_eq!(m.pairs().len(), 0);

        // a map that is only held by one of its own keys
        let kept = mlist(vec![]);
        let key = mlist(vec![]);
        let m = Gc::new(values());
        m.set(&key, &kept);
        if let Value::MList(l) = &key {
            l.items.borrow_mut().push(Value::Opaque(m.clone().into_opaque()));
        }
        assert_eq!(holders(), 1);
        drop((m, key));
        crate::heap::collect();
        assert_eq!(holders(), 0);
    }

    #[test]
    fn data_goes_with_its_key() {
        let (m, n) = (keys(), keys());
        let (k, data) = (mlist(vec![]), mlist(vec![]));
        m.set(&k, &data);
        m.set(&k, &Value::Int(1));
        assert_eq!(count(&data), 1);
        m.set(&k, &data);
        n.set(&k, &data);
        assert!(m.get(&k).unwrap().same(&data));
        drop(k);
        assert_eq!((m.len(), n.len(), holders(), count(&data)), (0, 0, 0, 1));
        // and with the map
        let k = mlist(vec![]);
        m.set(&k, &data);
        drop(m);
        assert_eq!((holders(), count(&data)), (0, 1));
    }

    #[test]
    fn data_that_holds_its_key_is_a_cycle() {
        let m = keys();
        let (k, data, other) = (mlist(vec![]), mlist(vec![]), mlist(vec![]));
        push(&data, &k);
        push(&data, &other);
        m.set(&k, &data);
        drop(data);
        crate::heap::collect();
        assert_eq!((m.len(), count(&other)), (1, 2)); // k is still held
        drop(k);
        crate::heap::collect();
        assert_eq!((m.len(), holders(), count(&other)), (0, 0, 1));
    }

    #[test]
    fn a_cycle_through_two_keys_and_two_maps() {
        let (m, n) = (keys(), keys());
        let (a, b) = (mlist(vec![]), mlist(vec![]));
        m.set(&a, &b);
        n.set(&b, &a);
        let held = b.clone();
        drop((a, b));
        crate::heap::collect();
        assert_eq!((m.len(), n.len()), (1, 1));
        drop(held);
        crate::heap::collect();
        assert_eq!((m.len(), n.len(), holders()), (0, 0, 0));
    }

    #[test]
    fn a_key_of_a_kind_without_cycles() {
        // MutableBytes hold nothing, so are not traced, until they are a key
        let m = keys();
        let b = crate::natives::buffers::MutableBytes::new(vec![]);
        let k = Value::Opaque(crate::heap::gc_opaque(b));
        m.set(&k, &mlist(vec![k.clone()]));
        drop(k);
        crate::heap::collect();
        assert_eq!((m.len(), holders()), (0, 0));
    }

    #[test]
    fn data_that_holds_its_map() {
        // m is only held by the data of k: it goes when k does
        let m = Gc::new(keys());
        let k = mlist(vec![]);
        m.set(&k, &mlist(vec![Value::Opaque(m.clone().into_opaque())]));
        drop(m);
        crate::heap::collect();
        assert_eq!(holders(), 1);
        drop(k);
        assert_eq!(holders(), 0);
    }

    #[test]
    fn a_map_in_a_cycle_with_live_keys() {
        let m = Gc::new(keys());
        let (k, data) = (mlist(vec![]), mlist(vec![]));
        m.set(&k, &data);
        let holder = mlist(vec![Value::Opaque(m.clone().into_opaque())]);
        m.set(&holder, &Value::Null);
        push(&holder, &holder);
        drop((m, holder));
        crate::heap::collect();
        assert_eq!((holders(), count(&data)), (0, 1));
    }

    #[test]
    fn clear_when_values_hold_keys() {
        let m = keys();
        let ks: Vec<Value> = (0..20).map(|_| mlist(vec![])).collect();
        for i in 0..20 {
            m.set(&ks[i], &mlist(vec![ks[(i + 7) % 20].clone()]));
        }
        drop(ks);
        assert_eq!(m.len(), 20);
        m.clear();
        assert_eq!((m.len(), holders()), (0, 0));
    }

    #[test]
    fn many_entries_for_one_value() {
        // enough for each way to keep them (One, Few, Many), in several maps, removed in any order
        for n in [1, 2, 16, 17, 100] {
            let v = mlist(vec![]);
            let (a, b) = (values(), values());
            let ks: Vec<WeakMap> = (0..n).map(|_| keys()).collect();
            for i in 0..n {
                a.set(&Value::Int(i), &v);
                b.set(&Value::str(&i.to_string()), &v);
                ks[i as usize].set(&v, &Value::Int(i));
            }
            for i in (0..n).step_by(2) {
                assert!(a.del(&Value::Int(i)).unwrap().same(&v));
                assert!(ks[i as usize].del(&v).is_some());
            }
            assert_eq!((a.len() as i64, b.len() as i64), (n / 2, n));
            b.clear();
            assert!(a.pairs().iter().all(|(_, w)| w.same(&v)));
            b.set(&Value::Int(0), &v);
            drop(v);
            assert_eq!((a.len(), b.len(), holders()), (0, 0, 0));
            assert!(ks.iter().all(|m| m.len() == 0));
        }
    }

    #[test]
    fn overwrite_moves_the_entry() {
        let m = values();
        let (v, w) = (mlist(vec![]), mlist(vec![]));
        m.set(&Value::Int(1), &v);
        m.set(&Value::Int(1), &w);
        assert_eq!((count(&v), count(&w), holders()), (1, 1, 1));
        drop(v);
        assert_eq!(m.len(), 1);
        drop(w);
        assert_eq!((m.len(), holders()), (0, 0));
    }

    #[test]
    fn a_chain_goes_at_once() {
        // each key is held only by the data of the one before
        let m = keys();
        let first = mlist(vec![]);
        let mut k = first.clone();
        for _ in 0..100 {
            let next = mlist(vec![]);
            m.set(&k, &next);
            k = next;
        }
        drop(k);
        assert_eq!(m.len(), 100);
        drop(first);
        assert_eq!((m.len(), holders()), (0, 0));
    }

    #[test]
    fn key_in_one_and_value_in_another() {
        let (m, n) = (keys(), values());
        let v = mlist(vec![]);
        m.set(&v, &Value::Int(1));
        n.set(&Value::Int(1), &v);
        m.del(&v);
        assert!(n.get(&Value::Int(1)).unwrap().same(&v));
        m.set(&v, &Value::Int(1));
        drop(v);
        assert_eq!((m.len(), n.len(), holders()), (0, 0, 0));
    }

    fn count(v: &Value) -> usize {
        let Value::MList(l) = v else { panic!("not a list") };
        Gc::strong_count(l)
    }
}
