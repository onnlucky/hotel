// Equality, hashing and ordering of values.
//
// Immutable values compare by value; mutable ones (MutableList, MutableMap, ..., functions,
// objects of a class with var fields) by identity, and hash by identity too.

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use num_traits::ToPrimitive;

use crate::deep::{self, DEEP};
use crate::number;
use crate::value::{Str, Value};

// an object that is not fully constructed cannot be hashed; value_hash notes the first one it
// meets, and the VM throws when the native that hashed it returns (take_unhashable)
static UNHASHABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local! {
    static UNHASHABLE_VALUE: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
}

pub fn note_unhashable(v: &Value) {
    if !UNHASHABLE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        UNHASHABLE_VALUE.with(|u| *u.borrow_mut() = Some(v.clone()));
    }
}

/// the value an operation tried to hash that cannot be (an object not fully constructed)
#[inline]
pub fn take_unhashable() -> Option<Value> {
    if !UNHASHABLE.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    unhashable()
}

// apart, so that a call that finds none does not touch the thread local
#[cold]
#[inline(never)]
fn unhashable() -> Option<Value> {
    UNHASHABLE.store(false, std::sync::atomic::Ordering::Relaxed);
    UNHASHABLE_VALUE.with(|u| u.borrow_mut().take())
}

/// is v compared and hashed by what is in it (an object of a mutable class too, though it is not)
#[inline]
pub fn has_parts(v: &Value) -> bool {
    use Value::*;
    matches!(v, List(_) | Result(_) | Object(_) | Map(_) | Set(_) | UObject(_))
}

#[inline]
pub fn value_eq(a: &Value, b: &Value) -> bool {
    eq_at::<false>(a, b, 0)
}

/// whether a and b are one key, as the index of a Table finds it: equal, with the same hash. A Float is ==
/// to each whole number it is nearest to, past 2 ** 53 to several, but is only one key with the one it is
/// exactly
#[inline]
pub fn same_key(a: &Value, b: &Value) -> bool {
    eq_at::<true>(a, b, 0)
}

/// how eq_parts compares the parts: by recursion, or later (deep.rs, that holds on to what it is given: it
/// must be the part in the value, no copy)
pub trait EqParts {
    fn pair(&mut self, a: &Value, b: &Value) -> bool;
    /// of two Maps, or two Sets, of the same size
    fn tables(&mut self, a: &Value, b: &Value) -> bool;
}

struct EqHere<const KEYS: bool>(u32);
impl<const KEYS: bool> EqParts for EqHere<KEYS> {
    #[inline]
    fn pair(&mut self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            // most parts, without a call
            (Value::Int(x), Value::Int(y)) => x == y,
            (Value::Str(x), Value::Str(y)) => x == y,
            _ => eq_at::<KEYS>(a, b, self.0),
        }
    }
    fn tables(&mut self, a: &Value, b: &Value) -> bool {
        let (x, y, values) = match (a, b) {
            (Value::Map(x), Value::Map(y)) => (&x.table, &y.table, true),
            (Value::Set(x), Value::Set(y)) => (&x.table, &y.table, false),
            _ => return false,
        };
        let depth = self.0;
        let mut same = |e: &(Value, Value), at: Option<usize>| match at {
            Some(at) => !values || self.pair(&e.1, &y.entries[at].1),
            None => false,
        };
        if !y.has_index() {
            return x.entries.iter().all(|e| {
                let at = match &e.0 {
                    Value::Str(s) => y.entries.iter().position(|f| matches!(&f.0, Value::Str(t) if s == t)),
                    k => y.entries.iter().position(|f| eq_at::<true>(k, &f.0, depth)),
                };
                same(e, at)
            });
        }
        let find = |k: &Value, hash: u32| {
            let mut cursor = 0;
            while let Some(at) = y.next_like(hash, &mut cursor) {
                if eq_at::<true>(k, &y.entries[at].0, depth) {
                    return Some(at);
                }
            }
            None
        };
        // the index of x knows the hashes, but goes through its entries in a random order: that only pays
        // for keys with parts
        if x.has_index() && has_parts(&x.entries[0].0) {
            return x.places().all(|(at, hash)| {
                let e = &x.entries[at];
                same(e, find(&e.0, hash.unwrap_or(0)))
            });
        }
        x.entries.iter().all(|e| same(e, find(&e.0, key_hash(&e.0))))
    }
}

/// value_eq, depth levels down in the values it started with, or same_key when KEYS
pub fn eq_at<const KEYS: bool>(a: &Value, b: &Value, depth: u32) -> bool {
    use Value::*;
    match (a, b) {
        (Null, Null) => true,
        (Bool(x), Bool(y)) => x == y,
        (Int(x), Int(y)) => x == y,
        (Str(x), Str(y)) => x == y,
        (Undef(_), Undef(_)) => true,
        (Unknown, Unknown) => true,
        _ if has_parts(a) => {
            if depth >= DEEP {
                deep::eq(a, b, KEYS)
            } else {
                eq_parts(a, b, &mut EqHere::<KEYS>(depth + 1))
            }
        }
        _ if a.is_number() && b.is_number() => {
            number::compare(a, b) == Some(Ordering::Equal) && (!KEYS || key_hash(a) == key_hash(b))
        }
        (Opaque(x), Opaque(_)) => a.same(b) || x.equals(b),
        _ => a.same(b),
    }
}

#[inline]
pub fn eq_parts(a: &Value, b: &Value, parts: &mut impl EqParts) -> bool {
    use Value::*;
    match (a, b) {
        (List(x), List(y)) => {
            crate::heap::same(x, y)
                || (x.items.len() == y.items.len() && x.items.iter().zip(y.items.iter()).all(|(a, b)| parts.pair(a, b)))
        }
        (Result(x), Result(y)) => {
            crate::heap::same(x, y) || (x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| parts.pair(a, b)))
        }
        (Object(x), Object(y)) => {
            if crate::heap::same(x, y) {
                return true;
            }
            if x.keys.len() != y.keys.len() {
                return false;
            }
            let (xv, yv) = (x.vals.borrow(), y.vals.borrow());
            x.keys.iter().zip(y.keys.iter()).all(|(a, b)| a.ptr_eq(b))
                && xv.iter().zip(yv.iter()).all(|(a, b)| parts.pair(a, b))
        }
        (Map(x), Map(y)) => crate::heap::same(x, y) || (x.table.len() == y.table.len() && parts.tables(a, b)),
        (Set(x), Set(y)) => crate::heap::same(x, y) || (x.table.len() == y.table.len() && parts.tables(a, b)),
        (UObject(x), UObject(y)) => crate::userclass::equals(x, y, &mut |a, b| parts.pair(a, b)),
        _ => a.same(b),
    }
}

/// how the hash of a value starts: of whole numbers and text
pub trait HashOf {
    /// whether a whole Float hashes as the whole number it is, however large (or only up to 9e18)
    const LARGE_FLOATS: bool;
    fn int(i: i64) -> u64;
    fn text(s: &Str) -> u64;
}

/// the hash scripts see (`"a".hash`)
pub struct Shown;
impl HashOf for Shown {
    const LARGE_FLOATS: bool = false;
    fn int(i: i64) -> u64 {
        let mut h = DefaultHasher::new();
        i.hash(&mut h);
        h.finish()
    }
    fn text(s: &Str) -> u64 {
        let mut h = DefaultHasher::new();
        s.as_str().hash(&mut h);
        h.finish()
    }
}

/// the hash of keys in a table: quick, and not to be seen
pub struct Quick;
impl HashOf for Quick {
    const LARGE_FLOATS: bool = true;
    #[inline]
    fn int(i: i64) -> u64 {
        mix((i as u64).wrapping_add(SPREAD))
    }
    #[inline]
    fn text(s: &Str) -> u64 {
        s.text_hash() as u64
    }
}
const SPREAD: u64 = 0x9E37_79B9_7F4A_7C15;

/// every bit of x changes about half of the bits (murmur3's finalizer): the hashes of the elements of
/// a list are only added up, they must be mixed well or [1, 2] and [2, 1] and all their like collide
#[inline]
fn mix(mut x: u64) -> u64 {
    x = (x ^ x >> 33).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x = (x ^ x >> 33).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^ x >> 33
}

/// the quick hash of a text, a word at a time. Like SipHash with a fixed key, it does not stop someone
/// who picks keys that collide; it takes a fraction of the time for short text
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = bytes.len() as u64;
    let mut add = |w: u64| {
        h = (h ^ w).wrapping_mul(SPREAD);
        h ^= h >> 32;
    };
    let (words, rest) = bytes.as_chunks::<8>();
    for w in words {
        add(u64::from_le_bytes(*w));
    }
    if !rest.is_empty() {
        add(rest.iter().rev().fold(0, |w, b| w << 8 | *b as u64));
    }
    mix(h)
}

/// a hash that is the same for values that are ==
pub fn value_hash(v: &Value) -> u64 {
    hash_at::<Shown>(v, 0)
}

/// the hash of a value as the key of a table (collections.rs)
#[inline]
pub fn key_hash(v: &Value) -> u32 {
    let h = hash_at::<Quick>(v, 0).wrapping_mul(SPREAD);
    (h >> 32) as u32
}

/// what hashing v does for a value that cannot be hashed, for a table that does not need the hash
#[inline]
pub fn check_hashable(v: &Value) {
    if has_parts(v) {
        check_parts(v, 0);
    }
}
fn check_parts(v: &Value, depth: u32) {
    if depth >= DEEP {
        return deep::check(v);
    }
    parts_to_check(v, |p| {
        if has_parts(p) {
            check_parts(p, depth + 1);
        }
    });
}

/// note v when it cannot be hashed, else call each with its parts that can be such a value
#[inline]
pub fn parts_to_check(v: &Value, each: impl FnMut(&Value)) {
    use Value::*;
    match v {
        List(l) => l.items.iter().for_each(each),
        Result(l) => l.iter().for_each(each),
        Object(o) => o.vals.borrow().iter().for_each(each),
        // the elements and keys were hashed when they were added
        Map(m) => m.table.entries.iter().map(|(_, e)| e).for_each(each),
        UObject(o) if !o.cls.mutable => {
            let fields = o.fields.borrow();
            let visible = || fields.iter().zip(&o.cls.hidden).filter(|(_, hidden)| !**hidden).map(|(f, _)| f);
            if visible().any(|f| f.is_none()) {
                return note_unhashable(v);
            }
            visible().flatten().for_each(each);
        }
        _ => {}
    }
}

/// the hash of a value, depth levels down in the one it started with
pub fn hash_at<H: HashOf>(v: &Value, depth: u32) -> u64 {
    use Value::*;
    let part = |v: &Value| hash_at::<H>(v, depth + 1);
    match v {
        Null => 1,
        Bool(b) => 2 + *b as u64,
        Undef(_) => 5,
        Unknown => 6,
        Int(i) => H::int(*i),
        Float(f) => {
            let d = *f;
            if d.is_finite() && d == d.trunc() && d.abs() < 9.0e18 {
                return H::int(d as i64);
            }
            if H::LARGE_FLOATS && d.is_finite() && d == d.trunc() {
                return part(&number::float_to_number(d));
            }
            let d = if d == 0.0 { 0.0 } else { d };
            d.to_bits().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(3)
        }
        Big(b) => match b.to_i64() {
            Some(i) => H::int(i),
            None => {
                let mut h = DefaultHasher::new();
                b.hash(&mut h);
                h.finish()
            }
        },
        Dec(d) => {
            let v = Dec(d.clone());
            let t = number::trunc(&v);
            if number::compare(&t, &v) == Some(Ordering::Equal) {
                return part(&t);
            }
            let f = number::to_f64(&v);
            f.to_bits().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(3)
        }
        Str(s) => H::text(s),
        _ if depth >= DEEP && has_parts(v) => deep::hash::<H>(v),
        List(l) => l.items.iter().fold(7u64, |acc, e| acc.wrapping_mul(31).wrapping_add(part(e))),
        Result(l) => l.iter().fold(11u64, |acc, e| acc.wrapping_mul(31).wrapping_add(part(e))),
        Object(o) => {
            let vals = o.vals.borrow();
            o.keys.iter().zip(vals.iter()).fold(13u64, |acc, (k, e)| {
                acc.wrapping_mul(31).wrapping_add(H::text(k)).wrapping_mul(31).wrapping_add(part(e))
            })
        }
        // order independent
        Map(m) => m.table.entries.iter().fold(17u64, |acc, (k, e)| {
            acc.wrapping_add(part(k).wrapping_mul(31).wrapping_add(part(e)))
        }),
        Set(s) => s.table.entries.iter().fold(19u64, |acc, (k, _)| acc.wrapping_add(part(k))),
        Opaque(o) => o.hash().unwrap_or_else(|| v.heap_addr().unwrap_or(0) as u64),
        UObject(o) if !o.cls.mutable => {
            let fields = o.visible();
            if fields.iter().any(|(_, e)| e.is_none()) {
                note_unhashable(v);
                return 0;
            }
            fields.iter().fold(23u64, |acc, (k, e)| {
                acc.wrapping_mul(31)
                    .wrapping_add(H::text(k))
                    .wrapping_mul(31)
                    .wrapping_add(e.as_ref().map_or(0, part))
            })
        }
        _ => (v.heap_addr().unwrap_or(0) as u64).wrapping_mul(0x9E3779B97F4A7C15),
    }
}

/// order of two values; None when they do not compare (different kinds, NaN)
pub fn value_cmp(a: &Value, b: &Value) -> Option<Ordering> {
    cmp_at(a, b, 0, false)
}

/// how cmp_parts compares the parts in turn, until one is not Equal: by recursion, or later (as EqParts)
pub trait CmpParts {
    /// is it for total_cmp
    fn total(&self) -> bool;
    fn pair(&mut self, a: &Value, b: &Value) -> Option<Ordering>;
    /// an order that is there already
    fn known(&mut self, o: Option<Ordering>) -> Option<Ordering>;
}

struct CmpHere {
    depth: u32,
    total: bool,
}
impl CmpParts for CmpHere {
    #[inline]
    fn total(&self) -> bool {
        self.total
    }
    #[inline]
    fn pair(&mut self, a: &Value, b: &Value) -> Option<Ordering> {
        cmp_at(a, b, self.depth, self.total)
    }
    #[inline]
    fn known(&mut self, o: Option<Ordering>) -> Option<Ordering> {
        o
    }
}

/// are a and b ordered by the first difference of their parts
#[inline]
pub fn ordered_by_parts(a: &Value, b: &Value) -> bool {
    use Value::*;
    matches!((a, b), (List(_), List(_)) | (Object(_), Object(_)) | (UObject(_), UObject(_)))
}

/// value_cmp, depth levels down in the values it started with; or if total, of any two values (total_cmp)
pub fn cmp_at(a: &Value, b: &Value, depth: u32, total: bool) -> Option<Ordering> {
    use Value::*;
    if a.is_number() && b.is_number() {
        let o = number::compare(a, b);
        return if total { o.or_else(|| Some(other_cmp(a, b))) } else { o };
    }
    if ordered_by_parts(a, b) {
        // an object of a mutable class can have itself as a part: only deep::cmp sees that
        let mutable = matches!(a, UObject(x) if x.cls.mutable);
        if depth >= DEEP || mutable {
            return deep::cmp(a, b, total);
        }
        return cmp_parts(a, b, &mut CmpHere { depth: depth + 1, total });
    }
    let o = match (a, b) {
        (Str(x), Str(y)) => Some(x.as_str().as_bytes().cmp(y.as_str().as_bytes())),
        (Bool(x), Bool(y)) => Some(x.cmp(y)),
        (Null, Null) => Some(Ordering::Equal),
        (Opaque(x), _) => x.compare(b),
        _ if std::mem::discriminant(a) == std::mem::discriminant(b) => {
            if value_eq(a, b) {
                Some(Ordering::Equal)
            } else {
                Some(a.heap_addr().unwrap_or(0).cmp(&b.heap_addr().unwrap_or(0)))
            }
        }
        _ => None,
    };
    if total { o.or_else(|| Some(other_cmp(a, b))) } else { o }
}

/// the order of two values that are ordered_by_parts
#[inline]
pub fn cmp_parts(a: &Value, b: &Value, parts: &mut impl CmpParts) -> Option<Ordering> {
    use Value::*;
    macro_rules! equal {
        ($o:expr) => {
            match $o? {
                Ordering::Equal => {}
                o => return Some(o),
            }
        };
    }
    match (a, b) {
        (List(x), List(y)) => {
            for (a, b) in x.items.iter().zip(y.items.iter()) {
                equal!(parts.pair(a, b));
            }
            parts.known(Some(x.items.len().cmp(&y.items.len())))
        }
        (Object(x), Object(y)) => {
            let (xv, yv) = (x.vals.borrow(), y.vals.borrow());
            for i in 0..x.keys.len().min(y.keys.len()) {
                equal!(parts.known(Some(x.keys[i].as_str().cmp(y.keys[i].as_str()))));
                equal!(parts.pair(&xv[i], &yv[i]));
            }
            parts.known(Some(x.keys.len().cmp(&y.keys.len())))
        }
        (UObject(x), UObject(y)) => {
            if crate::heap::same(x, y) {
                return Some(Ordering::Equal);
            }
            if !crate::heap::same(&x.cls, &y.cls) {
                return parts.known(Some(crate::heap::addr(&x.cls).cmp(&crate::heap::addr(&y.cls))));
            }
            // the fields in the order they were declared: Point(1, 9) < Point(2, 0)
            let (xf, yf) = (x.fields.borrow(), y.fields.borrow());
            for at in x.seen() {
                match (&xf[at], &yf[at]) {
                    (Some(a), Some(b)) => equal!(parts.pair(a, b)),
                    // one that is not set yet
                    (a, b) if parts.total() => {
                        equal!(parts.pair(a.as_ref().unwrap_or(&Null), b.as_ref().unwrap_or(&Null)))
                    }
                    _ => return parts.known(None),
                }
            }
            if x.cls.mutable {
                return parts.known(Some(crate::heap::addr(x).cmp(&crate::heap::addr(y))));
            }
            Some(Ordering::Equal)
        }
        _ => None,
    }
}

/// the sort index of a kind, for compare() of values that do not compare
pub fn kind_index(v: &Value) -> i32 {
    // the order of the kinds
    match v {
        Value::Null => -1,
        Value::Bool(_) => -2,
        _ if v.is_number() => -3,
        Value::Str(_) => -11,
        _ => 0,
    }
}

/// compare(a, b): -1, 0 or 1, for any two values. A total order: by kind index, the higher first, then
/// kind name; a NaN comes before the other numbers; lists and objects go by their first difference
pub fn total_cmp(l: &Value, r: &Value) -> i64 {
    cmp_at(l, r, 0, true).map_or(0, |o| o as i64)
}

/// the order in total_cmp of two values that do not compare
#[cold]
fn other_cmp(l: &Value, r: &Value) -> Ordering {
    let nan = |v: &Value| v.is_number() && number::compare(v, v).is_none();
    let order = if l.is_number() && r.is_number() { nan(r).cmp(&nan(l)) } else { Ordering::Equal };
    order.then_with(|| kind_index(r).cmp(&kind_index(l))).then_with(|| l.kind_name().cmp(r.kind_name()))
}
