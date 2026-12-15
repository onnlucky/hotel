// Equality, hashing and ordering of values (tlHandleEquals, tlHandleHash, tlHandleCompare).
//
// Immutable values compare by value; mutable ones (MutableList, MutableMap, ..., functions,
// objects of a class with var fields) by identity, and hash by identity too.

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use num_traits::ToPrimitive;

use crate::number;
use crate::value::Value;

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
        _ => a.same(b),
    }
}

fn hash_int(i: i64) -> u64 {
    let mut h = DefaultHasher::new();
    i.hash(&mut h);
    h.finish()
}

pub fn value_hash(v: &Value) -> u64 {
    use Value::*;
    match v {
        Null => 1,
        Bool(b) => 2 + *b as u64,
        Undef(_) => 5,
        Unknown => 6,
        Int(i) => hash_int(*i),
        Float(f) => {
            let d = *f;
            if d.is_finite() && d == d.trunc() && d.abs() < 9.0e18 {
                return hash_int(d as i64);
            }
            let d = if d == 0.0 { 0.0 } else { d };
            d.to_bits().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(3)
        }
        Big(b) => match b.to_i64() {
            Some(i) => hash_int(i),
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
                return value_hash(&t);
            }
            let f = number::to_f64(&v);
            f.to_bits().wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(3)
        }
        Str(s) => {
            let mut h = DefaultHasher::new();
            s.as_str().hash(&mut h);
            h.finish()
        }
        List(l) => l.items.iter().fold(7u64, |acc, e| acc.wrapping_mul(31).wrapping_add(value_hash(e))),
        Result(l) => l.iter().fold(11u64, |acc, e| acc.wrapping_mul(31).wrapping_add(value_hash(e))),
        Object(o) => {
            let vals = o.vals.borrow();
            o.keys.iter().zip(vals.iter()).fold(13u64, |acc, (k, e)| {
                acc.wrapping_mul(31).wrapping_add(value_hash(&Value::Str(k.clone()))).wrapping_mul(31).wrapping_add(value_hash(e))
            })
        }
        // order independent
        Map(m) => m.table.entries.iter().fold(17u64, |acc, (k, e)| {
            acc.wrapping_add(value_hash(k).wrapping_mul(31).wrapping_add(value_hash(e)))
        }),
        Set(s) => s.table.entries.iter().fold(19u64, |acc, (k, _)| acc.wrapping_add(value_hash(k))),
        Opaque(o) => o.hash().unwrap_or_else(|| v.heap_addr().unwrap_or(0) as u64),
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

/// the sort index of a kind, for compare() of values that do not compare (C kind->index)
pub fn kind_index(v: &Value) -> i32 {
    // the .index of the C VM's kinds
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
