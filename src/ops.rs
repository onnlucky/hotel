// Equality, hashing and ordering of values.
//
// Immutable values compare by value; mutable ones (MutableList, MutableMap, ..., functions,
// objects of a class with var fields) by identity, and hash by identity too.

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use num_traits::ToPrimitive;

use crate::number;
use crate::value::{Str, Value};

// an object that is not fully constructed cannot be hashed; value_hash notes the first one it
// meets, and the VM throws when the native that hashed it returns (take_unhashable)
static UNHASHABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
thread_local! {
    static UNHASHABLE_VALUE: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
}

fn note_unhashable(v: &Value) {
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

pub fn value_eq(a: &Value, b: &Value) -> bool {
    use Value::*;
    match (a, b) {
        (Null, Null) => true,
        (Bool(x), Bool(y)) => x == y,
        (Int(x), Int(y)) => x == y,
        (Str(x), Str(y)) => x == y,
        (Undef(_), Undef(_)) => true,
        (Unknown, Unknown) => true,
        _ if a.is_number() && b.is_number() => number::compare(a, b) == Some(Ordering::Equal),
        (List(x), List(y)) => {
            crate::heap::same(x, y)
                || (x.items.len() == y.items.len() && x.items.iter().zip(y.items.iter()).all(|(a, b)| value_eq(a, b)))
        }
        (Result(x), Result(y)) => {
            crate::heap::same(x, y) || (x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| value_eq(a, b)))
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
                && xv.iter().zip(yv.iter()).all(|(a, b)| value_eq(a, b))
        }
        (Map(x), Map(y)) => {
            crate::heap::same(x, y)
                || (x.table.len() == y.table.len()
                    && x.table.entries.iter().all(|(k, v)| y.table.get(k).is_some_and(|w| value_eq(v, w))))
        }
        (Set(x), Set(y)) => {
            crate::heap::same(x, y)
                || (x.table.len() == y.table.len() && x.table.entries.iter().all(|(k, _)| y.table.has(k)))
        }
        (Opaque(x), Opaque(_)) => a.same(b) || x.equals(b),
        (UObject(x), UObject(y)) => crate::userclass::equals(x, y, &value_eq),
        _ => a.same(b),
    }
}

/// how the hash of a value starts: of whole numbers and text
trait HashOf {
    /// whether a whole Float hashes as the whole number it is, however large (or only up to 9e18)
    const LARGE_FLOATS: bool;
    fn int(i: i64) -> u64;
    fn text(s: &Str) -> u64;
}

/// the hash scripts see (`"a".hash`)
struct Shown;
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
struct Quick;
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
    hash_of::<Shown>(v)
}

/// the hash of a value as the key of a table (collections.rs)
#[inline]
pub fn key_hash(v: &Value) -> u32 {
    let h = hash_of::<Quick>(v).wrapping_mul(SPREAD);
    (h >> 32) as u32
}

/// what hashing v does for a value that cannot be hashed, for a table that does not need the hash
#[inline]
pub fn check_hashable(v: &Value) {
    if matches!(v, Value::List(_) | Value::Result(_) | Value::Object(_) | Value::Map(_) | Value::Set(_) | Value::UObject(_)) {
        check_parts(v);
    }
}
fn check_parts(v: &Value) {
    use Value::*;
    match v {
        List(l) => l.items.iter().for_each(check_hashable),
        Result(l) => l.iter().for_each(check_hashable),
        Object(o) => o.vals.borrow().iter().for_each(check_hashable),
        // the elements and keys were hashed when they were added
        Map(m) => m.table.entries.iter().for_each(|(_, e)| check_hashable(e)),
        UObject(o) if !o.cls.mutable => {
            let fields = o.fields.borrow();
            let visible = || fields.iter().zip(&o.cls.hidden).filter(|(_, hidden)| !**hidden).map(|(f, _)| f);
            if visible().any(|f| f.is_none()) {
                return note_unhashable(v);
            }
            visible().flatten().for_each(check_hashable);
        }
        _ => {}
    }
}

fn hash_of<H: HashOf>(v: &Value) -> u64 {
    use Value::*;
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
                return hash_of::<H>(&number::float_to_number(d));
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
                return hash_of::<H>(&t);
            }
            let f = number::to_f64(&v);
            f.to_bits().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(3)
        }
        Str(s) => H::text(s),
        List(l) => l.items.iter().fold(7u64, |acc, e| acc.wrapping_mul(31).wrapping_add(hash_of::<H>(e))),
        Result(l) => l.iter().fold(11u64, |acc, e| acc.wrapping_mul(31).wrapping_add(hash_of::<H>(e))),
        Object(o) => {
            let vals = o.vals.borrow();
            o.keys.iter().zip(vals.iter()).fold(13u64, |acc, (k, e)| {
                acc.wrapping_mul(31).wrapping_add(H::text(k)).wrapping_mul(31).wrapping_add(hash_of::<H>(e))
            })
        }
        // order independent
        Map(m) => m.table.entries.iter().fold(17u64, |acc, (k, e)| {
            acc.wrapping_add(hash_of::<H>(k).wrapping_mul(31).wrapping_add(hash_of::<H>(e)))
        }),
        Set(s) => s.table.entries.iter().fold(19u64, |acc, (k, _)| acc.wrapping_add(hash_of::<H>(k))),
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
                    .wrapping_add(e.as_ref().map_or(0, hash_of::<H>))
            })
        }
        _ => (v.heap_addr().unwrap_or(0) as u64).wrapping_mul(0x9E3779B97F4A7C15),
    }
}

/// order of two values; None when they do not compare (different kinds, NaN)
pub fn value_cmp(a: &Value, b: &Value) -> Option<Ordering> {
    use Value::*;
    if a.is_number() && b.is_number() {
        return number::compare(a, b);
    }
    match (a, b) {
        (Str(x), Str(y)) => Some(x.as_str().as_bytes().cmp(y.as_str().as_bytes())),
        (Bool(x), Bool(y)) => Some(x.cmp(y)),
        (Null, Null) => Some(Ordering::Equal),
        (List(x), List(y)) => {
            for (a, b) in x.items.iter().zip(y.items.iter()) {
                match value_cmp(a, b)? {
                    Ordering::Equal => continue,
                    o => return Some(o),
                }
            }
            Some(x.items.len().cmp(&y.items.len()))
        }
        (Object(x), Object(y)) => {
            let (xv, yv) = (x.vals.borrow(), y.vals.borrow());
            for i in 0..x.keys.len().min(y.keys.len()) {
                match x.keys[i].as_str().cmp(y.keys[i].as_str()) {
                    Ordering::Equal => {}
                    o => return Some(o),
                }
                match value_cmp(&xv[i], &yv[i])? {
                    Ordering::Equal => {}
                    o => return Some(o),
                }
            }
            Some(x.keys.len().cmp(&y.keys.len()))
        }
        (Opaque(x), _) => x.compare(b),
        (UObject(x), UObject(y)) => {
            if crate::heap::same(x, y) {
                return Some(Ordering::Equal);
            }
            if !crate::heap::same(&x.cls, &y.cls) {
                return Some(crate::heap::addr(&x.cls).cmp(&crate::heap::addr(&y.cls)));
            }
            // the fields in the order they were declared: Point(1, 9) < Point(2, 0)
            for ((_, a), (_, b)) in x.visible().iter().zip(y.visible().iter()) {
                match value_cmp(a.as_ref()?, b.as_ref()?)? {
                    Ordering::Equal => {}
                    o => return Some(o),
                }
            }
            if value_eq(a, b) {
                Some(Ordering::Equal)
            } else {
                Some(crate::heap::addr(x).cmp(&crate::heap::addr(y)))
            }
        }
        _ => {
            if std::mem::discriminant(a) == std::mem::discriminant(b) {
                if value_eq(a, b) {
                    return Some(Ordering::Equal);
                }
                return Some(a.heap_addr().unwrap_or(0).cmp(&b.heap_addr().unwrap_or(0)));
            }
            None
        }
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
    use std::cmp::Ordering::Equal;
    if let Some(o) = value_cmp(l, r) {
        return o as i64;
    }
    // the first of two rows of values that differ, the shorter row first
    fn rows(a: &[&Value], b: &[&Value]) -> i64 {
        let differ = a.iter().zip(b).map(|(a, b)| total_cmp(a, b)).find(|&o| o != 0);
        differ.unwrap_or(a.len().cmp(&b.len()) as i64)
    }
    let order = match (l, r) {
        (a, b) if a.is_number() && b.is_number() => {
            let nan = |v: &Value| value_cmp(v, v).is_none();
            nan(b).cmp(&nan(a))
        }
        (Value::List(a), Value::List(b)) => {
            return rows(&a.items.iter().collect::<Vec<_>>(), &b.items.iter().collect::<Vec<_>>());
        }
        (Value::Object(a), Value::Object(b)) => {
            let (av, bv) = (a.vals.borrow(), b.vals.borrow());
            for i in 0..a.keys.len().min(b.keys.len()) {
                match a.keys[i].as_str().cmp(b.keys[i].as_str()) as i64 {
                    0 => {}
                    o => return o,
                }
                match total_cmp(&av[i], &bv[i]) {
                    0 => {}
                    o => return o,
                }
            }
            a.keys.len().cmp(&b.keys.len())
        }
        (Value::UObject(a), Value::UObject(b)) => {
            let (a, b) = (a.visible(), b.visible());
            let values = |fields: &[_]| -> Vec<Value> {
                fields.iter().map(|(_, v): &(_, Option<Value>)| v.clone().unwrap_or(Value::Null)).collect()
            };
            let (a, b) = (values(&a), values(&b));
            return rows(&a.iter().collect::<Vec<_>>(), &b.iter().collect::<Vec<_>>());
        }
        _ => Equal,
    };
    let order = order.then_with(|| kind_index(r).cmp(&kind_index(l)));
    order.then_with(|| l.kind_name().cmp(r.kind_name())) as i64
}
