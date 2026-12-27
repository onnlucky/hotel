// Undo journals and tapes, for the live editor.
//
// A journal records the state of mutable values (var slots, MutableLists, MutableMaps,
// MutableSets, MutableBytes, the random state) the first time a task that has it changes them, so
// all those changes can be undone. Every journal has an epoch, higher than any before it; mutable
// values carry the epoch they were last recorded in (or made in). A value is recorded only when
// its epoch is older than the journal: values made during the journal are not recorded, and each
// value is recorded once per journal. A read-only journal records nothing: changing a value older
// than it throws.
//
// A tape records the results of outside effects (files, sockets, time), so doing the same effect
// again replays the result. How many times each effect was used is a MutableMap the journal records,
// so undoing a journal rewinds the tape.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};

use crate::collections::{Key, MList, MMap, MSet, Table};
use crate::env::Env;
use crate::heap::Gc;
use crate::task::Task;
use crate::value::Value;
use crate::vm::Opaque;

/// the epoch newly made mutable values get: that of the newest journal
static EPOCH_NOW: AtomicI64 = AtomicI64::new(0);

#[inline]
pub fn epoch_now() -> i64 {
    EPOCH_NOW.load(Ordering::Relaxed)
}

/// the epoch of a value no journal ever records
pub const EXEMPT: i64 = i64::MAX;

pub enum Entry {
    Env(Gc<Env>, Vec<Option<Value>>),
    MList(Gc<MList>, Vec<Value>),
    MMap(Gc<MMap>, Table),
    MSet(Gc<MSet>, Table),
    MBytes(Gc<crate::natives::buffers::MutableBytes>, Vec<u8>),
    UObject(Gc<crate::userclass::UserObject>, Vec<Option<Value>>),
    Hash(Gc<crate::natives::crypto::Hash>, crate::natives::crypto::State),
    WeakMap(Gc<crate::natives::weakmap::WeakMap>, Vec<(Value, Value)>),
    Rng(u64),
}

pub struct Journal {
    pub epoch: i64,
    /// what was recorded, with the epoch the value had before
    pub entries: RefCell<Vec<(Entry, i64)>>,
    pub replayed: Cell<i64>,
    pub live: Cell<i64>,
    pub random: Cell<i64>,
    pub paused: Cell<bool>,
    pub parked: RefCell<Vec<Gc<Task>>>,
    pub tasks: RefCell<Vec<Gc<Task>>>,
    pub parent: Option<Gc<Journal>>,
    pub limit_pause: Cell<bool>,
    pub limit_hit: RefCell<Option<&'static str>>,
    pub limit_task: RefCell<Option<Gc<Task>>>,
    pub limit_root: RefCell<Option<Gc<Task>>>,
    pub limit_waiter: RefCell<Option<Gc<Task>>>,
    pub readonly: bool,
    /// scratch RNG state for read-only journals so rejection sampling advances without mutating Vm.rng
    pub readonly_rng: Cell<u64>,
}

impl Opaque for Journal {
    fn kind_name(&self) -> &'static str {
        "Journal"
    }
    fn to_text(&self, v: &Value) -> String {
        format!("<Journal@{}>", crate::print::addr_text(v))
    }
}

impl Journal {
    pub fn new(readonly: bool, parent: Option<Gc<Journal>>) -> Journal {
        let epoch = EPOCH_NOW.fetch_add(1, Ordering::Relaxed) + 1;
        Journal {
            epoch,
            entries: RefCell::new(vec![]),
            replayed: Cell::new(0),
            live: Cell::new(0),
            random: Cell::new(0),
            paused: Cell::new(false),
            parked: RefCell::new(vec![]),
            tasks: RefCell::new(vec![]),
            parent,
            limit_pause: Cell::new(false),
            limit_hit: RefCell::new(None),
            limit_task: RefCell::new(None),
            limit_root: RefCell::new(None),
            limit_waiter: RefCell::new(None),
            readonly,
            readonly_rng: Cell::new(0),
        }
    }

    /// self or nearest ancestor journal that is currently paused
    pub fn paused_root(j: &Gc<Journal>) -> Option<Gc<Journal>> {
        if j.paused.get() {
            return Some(j.clone());
        }
        let mut cur = j.parent.clone();
        while let Some(p) = cur {
            if p.paused.get() {
                return Some(p);
            }
            cur = p.parent.clone();
        }
        None
    }

    /// self or nearest ancestor journal that has limit_pause enabled
    pub fn limit_pause_root(j: &Gc<Journal>) -> Option<Gc<Journal>> {
        if j.limit_pause.get() {
            return Some(j.clone());
        }
        let mut cur = j.parent.clone();
        while let Some(p) = cur {
            if p.limit_pause.get() {
                return Some(p);
            }
            cur = p.parent.clone();
        }
        None
    }

    /// put everything recorded back, newest first; returns how many; the journal is empty after
    pub fn undo(&self, rng: &mut u64, rng_epoch: &mut i64) -> usize {
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        let n = entries.len();
        for (e, epoch) in entries.into_iter().rev() {
            match e {
                Entry::Env(env, data) => {
                    *env.data.borrow_mut() = data;
                    env.epoch.set(epoch);
                }
                Entry::MList(l, items) => {
                    *l.items.borrow_mut() = items;
                    l.epoch.set(epoch);
                }
                Entry::MMap(m, t) => {
                    *m.table.borrow_mut() = t;
                    m.epoch.set(epoch);
                }
                Entry::MSet(s, t) => {
                    *s.table.borrow_mut() = t;
                    s.epoch.set(epoch);
                }
                Entry::MBytes(b, d) => {
                    *b.data.borrow_mut() = d;
                    b.epoch.set(epoch);
                }
                Entry::UObject(o, fields) => {
                    *o.fields.borrow_mut() = fields;
                    o.epoch.set(epoch);
                }
                Entry::Hash(h, s) => {
                    *h.state.borrow_mut() = s;
                    h.epoch.set(epoch);
                }
                Entry::WeakMap(m, pairs) => {
                    m.restore(pairs);
                    m.epoch.set(epoch);
                }
                Entry::Rng(s) => {
                    *rng = s;
                    *rng_epoch = epoch;
                }
            }
        }
        n
    }
}

/// a mutable value a journal can record
pub trait Journaled {
    fn epoch(&self) -> &Cell<i64>;
    fn bump(&self) {}
    fn save(this: &Gc<Self>) -> Entry
    where
        Self: Sized;
}

impl Journaled for Env {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn save(this: &Gc<Self>) -> Entry {
        Entry::Env(this.clone(), this.data.borrow().clone())
    }
}
impl Journaled for MList {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn bump(&self) {
        self.changed()
    }
    fn save(this: &Gc<Self>) -> Entry {
        Entry::MList(this.clone(), this.items.borrow().clone())
    }
}
impl Journaled for MMap {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn bump(&self) {
        self.changed()
    }
    fn save(this: &Gc<Self>) -> Entry {
        Entry::MMap(this.clone(), this.table.borrow().clone())
    }
}
impl Journaled for MSet {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn bump(&self) {
        self.changed()
    }
    fn save(this: &Gc<Self>) -> Entry {
        Entry::MSet(this.clone(), this.table.borrow().clone())
    }
}
impl Journaled for crate::natives::buffers::MutableBytes {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn bump(&self) {
        self.version.set(self.version.get() + 1)
    }
    fn save(this: &Gc<Self>) -> Entry {
        Entry::MBytes(this.clone(), this.data.borrow().clone())
    }
}
impl Journaled for crate::userclass::UserObject {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn save(this: &Gc<Self>) -> Entry {
        Entry::UObject(this.clone(), this.fields.borrow().clone())
    }
}

/// a read-only journal refuses a change to a value older than it
pub struct ReadOnly;

/// what to do before a task with journal j changes v: Ok when it may (recorded if needed), Err when
/// the journal is read-only and v is older than it
pub fn record<T: Journaled>(j: &Journal, v: &Gc<T>) -> Result<(), ReadOnly> {
    let epoch = v.epoch().get();
    if epoch >= j.epoch {
        return Ok(());
    }
    if j.readonly {
        return Err(ReadOnly);
    }
    j.entries.borrow_mut().push((T::save(v), epoch));
    v.epoch().set(j.epoch);
    Ok(())
}

pub const REFUSED: &str = "cannot change values from outside while read-only";

// ---- tapes ----

pub struct Tape {
    /// effect -> its results, [value] or [null, error], kept for good
    pub recorded: RefCell<HashMap<Key, Vec<Value>>>,
    /// effect -> how many times it was used: a MutableMap, so journals record it
    pub used: Gc<MMap>,
    /// a run that was not asked for (see _tape_guard): a task about to change something outside stops instead
    pub guard: Cell<bool>,
    /// what the first of those was about to do
    pub outside: RefCell<Option<String>>,
}

impl Opaque for Tape {
    fn kind_name(&self) -> &'static str {
        "Tape"
    }
    fn to_text(&self, v: &Value) -> String {
        format!("<Tape@{}>", crate::print::addr_text(v))
    }
}

impl Default for Tape {
    fn default() -> Tape {
        Tape::new()
    }
}

impl Tape {
    pub fn new() -> Tape {
        Tape {
            recorded: RefCell::new(HashMap::new()),
            used: Gc::new(MMap::new()),
            guard: Cell::new(false),
            outside: RefCell::new(None),
        }
    }
}

// ---- what the collector sees (heap.rs) ----

impl crate::heap::Trace for Journal {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(entries) = self.entries.try_borrow() {
            for (e, _) in entries.iter() {
                match e {
                    Entry::Env(env, data) => {
                        t.gc(env);
                        t.values(data.iter().flatten());
                    }
                    Entry::MList(l, items) => {
                        t.gc(l);
                        t.values(items);
                    }
                    Entry::MMap(m, table) => {
                        t.gc(m);
                        table.iter().for_each(|(k, v)| {
                            t.value(k);
                            t.value(v)
                        });
                    }
                    Entry::MSet(s, table) => {
                        t.gc(s);
                        table.iter().for_each(|(k, v)| {
                            t.value(k);
                            t.value(v)
                        });
                    }
                    Entry::UObject(o, fields) => {
                        t.gc(o);
                        t.values(fields.iter().flatten());
                    }
                    Entry::WeakMap(m, pairs) => {
                        t.gc(m);
                        pairs.iter().for_each(|(k, v)| {
                            t.value(k);
                            t.value(v)
                        });
                    }
                    Entry::MBytes(..) | Entry::Hash(..) | Entry::Rng(_) => {}
                }
            }
        }
        if let Ok(p) = self.parked.try_borrow() {
            p.iter().for_each(|task| t.gc(task));
        }
        if let Ok(ts) = self.tasks.try_borrow() {
            ts.iter().for_each(|task| t.gc(task));
        }
        t.opt(&self.parent);
        if let Ok(lt) = self.limit_task.try_borrow() {
            t.opt(&*lt);
        }
        if let Ok(lr) = self.limit_root.try_borrow() {
            t.opt(&*lr);
        }
        if let Ok(lw) = self.limit_waiter.try_borrow() {
            t.opt(&*lw);
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut e) = self.entries.try_borrow_mut() {
            e.clear();
        }
        if let Ok(mut p) = self.parked.try_borrow_mut() {
            p.clear();
        }
        if let Ok(mut ts) = self.tasks.try_borrow_mut() {
            ts.clear();
        }
        if let Ok(mut lt) = self.limit_task.try_borrow_mut() {
            *lt = None;
        }
        if let Ok(mut lr) = self.limit_root.try_borrow_mut() {
            *lr = None;
        }
        if let Ok(mut lw) = self.limit_waiter.try_borrow_mut() {
            *lw = None;
        }
    }
}
impl crate::heap::Trace for Tape {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(r) = self.recorded.try_borrow() {
            for (k, vs) in r.iter() {
                t.value(&k.0);
                t.values(vs);
            }
        }
        t.gc(&self.used);
    }
    fn clear_cells(&self) {
        if let Ok(mut r) = self.recorded.try_borrow_mut() {
            r.clear();
        }
    }
}
