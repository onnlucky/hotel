// Equality, hashing and ordering of values.
//
// Immutable values compare by value; mutable ones (MutableList, MutableMap, ..., functions,
// objects of a class with var fields) by identity, and hash by identity too.

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use num_traits::ToPrimitive;

use crate::deep::{self, DEEP};

/// container visits in ops.rs before switching to heap-allocated memoized traversal in deep.rs
const STEP_LIMIT: u32 = 256;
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

struct EqHere<'a, const KEYS: bool>(u32, &'a mut u32);
impl<const KEYS: bool> EqParts for EqHere<'_, KEYS> {
    #[inline]
    fn pair(&mut self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            // most parts, without a call
            (Value::Int(x), Value::Int(y)) => x == y,
            (Value::Str(x), Value::Str(y)) => x == y,
            _ => eq_at_step::<KEYS>(a, b, self.0, self.1),
        }
    }
    fn tables(&mut self, a: &Value, b: &Value) -> bool {
        let (x, y, values) = match (a, b) {
            (Value::Map(x), Value::Map(y)) => (&x.table, &y.table, true),
            (Value::Set(x), Value::Set(y)) => (&x.table, &y.table, false),
            _ => return false,
        };
        let depth = self.0;
        if !y.has_index() {
            for e in x.iter() {
                let found = match &e.0 {
                    Value::Str(s) => y.iter().find(|f| matches!(&f.0, Value::Str(t) if s == t)),
                    k => y.iter().find(|f| eq_at_step::<true>(k, &f.0, depth, self.1)),
                };
                match found {
                    Some(f) if !values || self.pair(&e.1, &f.1) => {}
                    _ => return false,
                }
            }
            return true;
        }
        let find = |k: &Value, hash: u32, steps: &mut u32| {
            let mut cursor = 0;
            while let Some(at) = y.next_like(hash, &mut cursor) {
                if eq_at_step::<true>(k, &y.entry_at(at).0, depth, steps) {
                    return Some(at);
                }
            }
            None
        };
        // the index of x knows the hashes, but goes through its entries in a random order: that only pays
        // for keys with parts
        if x.has_index() && x.first().is_some_and(|e| has_parts(&e.0)) {
            for (at, hash) in x.places() {
                let e = x.entry_at(at);
                let Some(found) = find(&e.0, hash.unwrap_or(0), self.1) else { return false };
                if values && !self.pair(&e.1, &y.entry_at(found).1) {
                    return false;
                }
            }
            return true;
        }
        for e in x.iter() {
            let Some(found) = find(&e.0, key_hash(&e.0), self.1) else { return false };
            if values && !self.pair(&e.1, &y.entry_at(found).1) {
                return false;
            }
        }
        true
    }
}

/// value_eq, depth levels down in the values it started with, or same_key when KEYS
pub fn eq_at<const KEYS: bool>(a: &Value, b: &Value, depth: u32) -> bool {
    let mut steps = 0;
    eq_at_step::<KEYS>(a, b, depth, &mut steps)
}

fn eq_at_step<const KEYS: bool>(a: &Value, b: &Value, depth: u32, steps: &mut u32) -> bool {
    use Value::*;
    match (a, b) {
        (Null, Null) => true,
        (Bool(x), Bool(y)) => x == y,
        (Int(x), Int(y)) => x == y,
        (Str(x), Str(y)) => x == y,
        (Undef(_), Undef(_)) => true,
        (Unknown, Unknown) => true,
        _ if has_parts(a) => {
            *steps += 1;
            if depth >= DEEP || *steps >= STEP_LIMIT {
                deep::eq(a, b, KEYS)
            } else {
                eq_parts(a, b, &mut EqHere::<KEYS>(depth + 1, steps))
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

/// per-process 128-bit secret keys for internal hash tables (HashDoS protection)
#[inline]
fn hash_keys() -> (u64, u64) {
    static KEYS: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    *KEYS.get_or_init(|| {
        use std::collections::hash_map::RandomState;
        use std::hash::BuildHasher;
        let rs = RandomState::new();
        let mut h0 = rs.build_hasher();
        h0.write_u64(0x736f_6d65_7073_6575);
        let k0 = h0.finish();
        let mut h1 = rs.build_hasher();
        h1.write_u64(0x646f_7261_6e64_6f6d);
        let k1 = h1.finish();
        (k0, k1)
    })
}

/// how the hash of a value starts: of whole numbers, floats, bigints, text, and composite folds
pub trait HashOf {
    /// whether a whole Float hashes as the whole number it is, however large (or only up to 9e18)
    const LARGE_FLOATS: bool;
    fn int(i: i64) -> u64;
    fn text(s: &Str) -> u64;
    fn mix_bits(bits: u64) -> u64;
    fn big(b: &num_bigint::BigInt) -> u64;
    fn step(acc: u64, h: u64) -> u64;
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
    fn mix_bits(bits: u64) -> u64 {
        bits.wrapping_mul(SPREAD).wrapping_add(3)
    }
    fn big(b: &num_bigint::BigInt) -> u64 {
        let mut h = DefaultHasher::new();
        b.hash(&mut h);
        h.finish()
    }
    #[inline]
    fn step(acc: u64, h: u64) -> u64 {
        acc.wrapping_mul(31).wrapping_add(h)
    }
}

/// the hash of keys in a table: keyed per process, quick, and not shown to scripts
pub struct Quick;
impl HashOf for Quick {
    const LARGE_FLOATS: bool = true;
    #[inline]
    fn int(i: i64) -> u64 {
        let (k0, k1) = hash_keys();
        mix(((i as u64) ^ k0).wrapping_mul(k1 | 1)) ^ k1
    }
    #[inline]
    fn text(s: &Str) -> u64 {
        s.text_hash() as u64
    }
    #[inline]
    fn mix_bits(bits: u64) -> u64 {
        let (k0, k1) = hash_keys();
        mix((bits ^ k0).wrapping_mul(k1 | 1)) ^ k1
    }
    fn big(b: &num_bigint::BigInt) -> u64 {
        let (sign, bytes) = b.to_bytes_le();
        let h = hash_bytes(&bytes);
        let tag = match sign {
            num_bigint::Sign::Minus => 1u64,
            num_bigint::Sign::NoSign => 2u64,
            num_bigint::Sign::Plus => 3u64,
        };
        Self::step(tag, h)
    }
    #[inline]
    fn step(acc: u64, h: u64) -> u64 {
        let (_, k1) = hash_keys();
        acc.wrapping_mul(k1 | 1).wrapping_add(h) ^ (acc >> 32)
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

#[inline(always)]
fn sipround(v0: &mut u64, v1: &mut u64, v2: &mut u64, v3: &mut u64) {
    *v0 = v0.wrapping_add(*v1);
    *v1 = v1.rotate_left(13);
    *v1 ^= *v0;
    *v0 = v0.rotate_left(32);
    *v2 = v2.wrapping_add(*v3);
    *v3 = v3.rotate_left(16);
    *v3 ^= *v2;
    *v0 = v0.wrapping_add(*v3);
    *v3 = v3.rotate_left(21);
    *v3 ^= *v0;
    *v2 = v2.wrapping_add(*v1);
    *v1 = v1.rotate_left(17);
    *v1 ^= *v2;
    *v2 = v2.rotate_left(32);
}

/// Keyed SipHash-1-3 with a per-process 128-bit secret: resists HashDoS collisions.
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let (k0, k1) = hash_keys();
    let mut v0 = k0 ^ 0x736f_6d65_7073_6575;
    let mut v1 = k1 ^ 0x646f_7261_6e64_6f6d;
    let mut v2 = k0 ^ 0x6c79_6765_6e65_7261;
    let mut v3 = k1 ^ 0x7465_6462_7974_6573;

    let (words, rest) = bytes.as_chunks::<8>();
    for w in words {
        let m = u64::from_le_bytes(*w);
        v3 ^= m;
        sipround(&mut v0, &mut v1, &mut v2, &mut v3);
        v0 ^= m;
    }
    let mut tail = ((bytes.len() as u64) & 0xff) << 56;
    for (i, &b) in rest.iter().enumerate() {
        tail |= (b as u64) << (i * 8);
    }
    v3 ^= tail;
    sipround(&mut v0, &mut v1, &mut v2, &mut v3);
    v0 ^= tail;

    v2 ^= 0xff;
    sipround(&mut v0, &mut v1, &mut v2, &mut v3);
    sipround(&mut v0, &mut v1, &mut v2, &mut v3);
    sipround(&mut v0, &mut v1, &mut v2, &mut v3);
    v0 ^ v1 ^ v2 ^ v3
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
        let mut steps = 0;
        check_parts(v, 0, &mut steps);
    }
}
fn check_parts(v: &Value, depth: u32, steps: &mut u32) {
    *steps += 1;
    if depth >= DEEP || *steps >= STEP_LIMIT {
        return deep::check(v);
    }
    parts_to_check(v, |p| {
        if has_parts(p) {
            check_parts(p, depth + 1, steps);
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
        Map(m) => m.table.iter().map(|(_, e)| e).for_each(each),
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
    let mut steps = 0;
    hash_at_step::<H>(v, depth, &mut steps)
}

fn hash_at_step<H: HashOf>(v: &Value, depth: u32, steps: &mut u32) -> u64 {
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
                return hash_at_step::<H>(&number::float_to_number(d), depth + 1, steps);
            }
            let d = if d == 0.0 { 0.0 } else { d };
            H::mix_bits(d.to_bits())
        }
        Big(b) => match b.to_i64() {
            Some(i) => H::int(i),
            None => H::big(b),
        },
        Dec(d) => {
            let v = Dec(d.clone());
            let t = number::trunc(&v);
            if number::compare(&t, &v) == Some(Ordering::Equal) {
                return hash_at_step::<H>(&t, depth + 1, steps);
            }
            let f = number::to_f64(&v);
            H::mix_bits(f.to_bits())
        }
        Str(s) => H::text(s),
        _ if has_parts(v) && { *steps += 1; depth >= DEEP || *steps >= STEP_LIMIT } => deep::hash::<H>(v),
        List(l) => l.items.iter().fold(7u64, |acc, e| H::step(acc, hash_at_step::<H>(e, depth + 1, steps))),
        Result(l) => l.iter().fold(11u64, |acc, e| H::step(acc, hash_at_step::<H>(e, depth + 1, steps))),
        Object(o) => {
            let vals = o.vals.borrow();
            o.keys.iter().zip(vals.iter()).fold(13u64, |acc, (k, e)| {
                H::step(H::step(acc, H::text(k)), hash_at_step::<H>(e, depth + 1, steps))
            })
        }
        // order independent
        Map(m) => m.table.iter().fold(17u64, |acc, (k, e)| {
            let kh = hash_at_step::<H>(k, depth + 1, steps);
            let vh = hash_at_step::<H>(e, depth + 1, steps);
            acc.wrapping_add(H::step(kh, vh))
        }),
        Set(s) => s.table.iter().fold(19u64, |acc, (k, _)| acc.wrapping_add(hash_at_step::<H>(k, depth + 1, steps))),
        Opaque(o) => o.hash().unwrap_or_else(|| H::mix_bits(v.heap_addr().unwrap_or(0) as u64)),
        UObject(o) if !o.cls.mutable => {
            let fields = o.visible();
            if fields.iter().any(|(_, e)| e.is_none()) {
                note_unhashable(v);
                return 0;
            }
            fields.iter().fold(23u64, |acc, (k, e)| {
                let vh = e.as_ref().map_or(0, |v| hash_at_step::<H>(v, depth + 1, steps));
                H::step(H::step(acc, H::text(k)), vh)
            })
        }
        _ => H::mix_bits(v.heap_addr().unwrap_or(0) as u64),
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

struct CmpHere<'a> {
    depth: u32,
    total: bool,
    steps: &'a mut u32,
}
impl CmpParts for CmpHere<'_> {
    #[inline]
    fn total(&self) -> bool {
        self.total
    }
    #[inline]
    fn pair(&mut self, a: &Value, b: &Value) -> Option<Ordering> {
        cmp_at_step(a, b, self.depth, self.total, self.steps)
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
    let mut steps = 0;
    cmp_at_step(a, b, depth, total, &mut steps)
}

fn cmp_at_step(a: &Value, b: &Value, depth: u32, total: bool, steps: &mut u32) -> Option<Ordering> {
    use Value::*;
    if a.is_number() && b.is_number() {
        let o = number::compare(a, b);
        return if total { o.or_else(|| Some(other_cmp(a, b))) } else { o };
    }
    if ordered_by_parts(a, b) {
        // an object of a mutable class can have itself as a part: only deep::cmp sees that
        let mutable = matches!(a, UObject(x) if x.cls.mutable);
        *steps += 1;
        if depth >= DEEP || mutable || *steps >= STEP_LIMIT {
            return deep::cmp(a, b, total);
        }
        return cmp_parts(a, b, &mut CmpHere { depth: depth + 1, total, steps });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::{Map, Set, Table};
    use crate::heap::gc;
    use std::collections::HashSet;

    fn inv_odd(c: u64) -> u64 {
        let mut inv = 1u64;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(c.wrapping_mul(inv)));
        }
        inv
    }

    #[test]
    fn forged_string_collisions_do_not_collapse_to_one_hash() {
        // Forge 2,000 distinct 16-byte inputs whose blocks cancel out under the old unseeded hash_bytes.
        let mut hashes = HashSet::new();
        for i in 0..2_000u64 {
            let w0 = i;
            let mut h = (16u64 ^ w0).wrapping_mul(SPREAD);
            h ^= h >> 32;
            let w1 = h;
            let mut buf = [0u8; 16];
            buf[..8].copy_from_slice(&w0.to_le_bytes());
            buf[8..].copy_from_slice(&w1.to_le_bytes());
            hashes.insert(hash_bytes(&buf));
        }
        assert!(
            hashes.len() > 1_900,
            "hash_bytes is vulnerable to forged HashDoS collisions: 2000 distinct inputs produced only {} unique hashes",
            hashes.len()
        );
    }

    #[test]
    fn forged_int_collisions_do_not_collapse_to_one_bucket() {
        // Invert the old unseeded key_hash(Int) = (mix(i + SPREAD) * SPREAD) >> 32 to force key_hash == 0.
        let inv_spread = inv_odd(SPREAD);
        let inv_m2 = inv_odd(0xC4CE_B9FE_1A85_EC53);
        let inv_m1 = inv_odd(0xFF51_AFD7_ED55_8CCD);
        let mut hashes = HashSet::new();
        for t in 0..1_000u64 {
            let m = t.wrapping_mul(inv_spread);
            let mut x = m ^ (m >> 33);
            x = x.wrapping_mul(inv_m2);
            x ^= x >> 33;
            x = x.wrapping_mul(inv_m1);
            x ^= x >> 33;
            let i = x.wrapping_sub(SPREAD) as i64;
            hashes.insert(key_hash(&Value::Int(i)));
        }
        assert!(
            hashes.len() > 900,
            "key_hash(Int) is predictable/unseeded: 1000 forged ints produced only {} unique hashes",
            hashes.len()
        );
    }

    #[test]
    fn equal_values_share_quick_and_shown_hash() {
        let dec = crate::number::parse_decimal("1.0").unwrap();
        let nums = [Value::Int(1), Value::Float(1.0), dec];
        for a in &nums {
            for b in &nums {
                assert!(value_eq(a, b));
                assert_eq!(key_hash(a), key_hash(b));
                assert_eq!(value_hash(a), value_hash(b));
            }
        }
        assert_eq!(key_hash(&Value::Float(0.0)), key_hash(&Value::Float(-0.0)));
        assert_eq!(key_hash(&Value::Int(0)), key_hash(&Value::Float(-0.0)));

        let mut t1 = Table::new();
        t1.set(Value::str("a"), Value::Int(1));
        t1.set(Value::str("b"), Value::Int(2));
        let mut t2 = Table::new();
        t2.set(Value::str("b"), Value::Int(2));
        t2.set(Value::str("a"), Value::Int(1));
        let m1 = Value::Map(gc(Map { table: t1.clone() }));
        let m2 = Value::Map(gc(Map { table: t2.clone() }));
        assert_eq!(key_hash(&m1), key_hash(&m2));
        assert_eq!(value_hash(&m1), value_hash(&m2));

        let s1 = Value::Set(gc(Set { table: t1 }));
        let s2 = Value::Set(gc(Set { table: t2 }));
        assert_eq!(key_hash(&s1), key_hash(&s2));
        assert_eq!(value_hash(&s1), value_hash(&s2));
    }
}
