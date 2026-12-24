// Equality, hashing and ordering of values.
//
// Immutable values compare by value; mutable ones (MutableList, MutableMap, ..., functions,
// objects of a class with var fields) by identity, and hash by identity too.

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use num_traits::ToPrimitive;

use crate::number;
use crate::value::Value;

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
                    && x.table.entries.iter().all(|(k, v)| y.table.get(k).map_or(false, |w| value_eq(v, w))))
        }
        (Set(x), Set(y)) => {
            crate::heap::same(x, y)
                || (x.table.len() == y.table.len() && x.table.entries.iter().all(|(k, _)| y.table.has(k)))
        }
        (Opaque(x), Opaque(y)) => crate::heap::same(x, y) || x.equals(b),
        (UObject(x), UObject(y)) => crate::userclass::equals(x, y, &value_eq),
        _ => a.same(b),
    }
}

/// every bit of x changes about half of the bits (murmur3's finalizer): the hashes of the elements of
/// a list are only added up, they must be mixed well or [1, 2] and [2, 1] and all their like collide
#[inline]
fn mix(mut x: u64) -> u64 {
    x = (x ^ x >> 33).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x = (x ^ x >> 33).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^ x >> 33
}

fn sip<T: Hash + ?Sized>(x: &T) -> u64 {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

fn hash_int<const SHOWN: bool>(i: i64) -> u64 {
    if SHOWN {
        return sip(&i);
    }
    mix((i as u64).wrapping_add(0x9E37_79B9_7F4A_7C15))
}

/// the hash of a text, a word at a time. Like the SipHash with a fixed key it was, it does not stop
/// someone who picks keys that collide; it takes a fraction of the time for short text
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = bytes.len() as u64;
    let mut add = |w: u64| {
        h = (h ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15);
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

fn hash_text<const SHOWN: bool>(s: &str) -> u64 {
    match SHOWN {
        true => sip(s),
        false => hash_bytes(s.as_bytes()),
    }
}

/// the hash scripts see (`"a".hash`), the same for values that are ==
pub fn value_hash(v: &Value) -> u64 {
    hash_of::<true>(v)
}

/// the hash of a key in a table: quicker, and never shown, so how it is made can change
pub fn key_hash(v: &Value) -> u64 {
    hash_of::<false>(v)
}

fn hash_of<const SHOWN: bool>(v: &Value) -> u64 {
    use Value::*;
    match v {
        Null => 1,
        Bool(b) => 2 + *b as u64,
        Undef(_) => 5,
        Unknown => 6,
        Int(i) => hash_int::<SHOWN>(*i),
        Float(f) => {
            let d = *f;
            if d.is_finite() && d == d.trunc() && d.abs() < 9.0e18 {
                return hash_int::<SHOWN>(d as i64);
            }
            let d = if d == 0.0 { 0.0 } else { d };
            d.to_bits().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(3)
        }
        Big(b) => match b.to_i64() {
            Some(i) => hash_int::<SHOWN>(i),
            None if SHOWN => sip(&**b),
            None => hash_bytes(&b.to_signed_bytes_le()),
        },
        Dec(d) => {
            let v = Dec(d.clone());
            let t = number::trunc(&v);
            if number::compare(&t, &v) == Some(Ordering::Equal) {
                return hash_of::<SHOWN>(&t);
            }
            let f = number::to_f64(&v);
            f.to_bits().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(3)
        }
        Str(s) => hash_text::<SHOWN>(s.as_str()),
        List(l) => l.items.iter().fold(7u64, |acc, e| acc.wrapping_mul(31).wrapping_add(hash_of::<SHOWN>(e))),
        Result(l) => l.iter().fold(11u64, |acc, e| acc.wrapping_mul(31).wrapping_add(hash_of::<SHOWN>(e))),
        Object(o) => {
            let vals = o.vals.borrow();
            o.keys.iter().zip(vals.iter()).fold(13u64, |acc, (k, e)| {
                acc.wrapping_mul(31).wrapping_add(hash_text::<SHOWN>(k.as_str())).wrapping_mul(31).wrapping_add(hash_of::<SHOWN>(e))
            })
        }
        // order independent
        Map(m) => m.table.entries.iter().fold(17u64, |acc, (k, e)| {
            acc.wrapping_add(hash_of::<SHOWN>(k).wrapping_mul(31).wrapping_add(hash_of::<SHOWN>(e)))
        }),
        Set(s) => s.table.entries.iter().fold(19u64, |acc, (k, _)| acc.wrapping_add(hash_of::<SHOWN>(k))),
        Opaque(o) => o.hash().unwrap_or_else(|| v.heap_addr().unwrap_or(0) as u64),
        UObject(o) if !o.cls.mutable => {
            let fields = o.visible();
            if fields.iter().any(|(_, e)| e.is_none()) {
                note_unhashable(v);
                return 0;
            }
            fields.iter().fold(23u64, |acc, (k, e)| {
                acc.wrapping_mul(31)
                    .wrapping_add(hash_text::<SHOWN>(k.as_str()))
                    .wrapping_mul(31)
                    .wrapping_add(e.as_ref().map_or(0, hash_of::<SHOWN>))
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
        Value::Int(_) => -3,
        Value::Float(_) => -4,
        Value::Big(_) => -5,
        Value::Str(_) => -11,
        _ => 0,
    }
}

/// compare(a, b): -1, 0 or 1, for any two values. A total order: by kind index, the higher first, then
/// kind name; values of one kind that do not compare give 1
pub fn total_cmp(l: &Value, r: &Value) -> i64 {
    if let Some(o) = value_cmp(l, r) {
        return o as i64;
    }
    let (a, b) = (kind_index(l), kind_index(r));
    if a != b {
        return if b < a { -1 } else { 1 };
    }
    if l.kind_name() < r.kind_name() {
        -1
    } else {
        1
    }
}
