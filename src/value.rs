// Values: what a hotel program computes with.
//
// A Value is a small enum: the immediate values (null, booleans, small ints, floats) inline, all
// others a `Gc` pointer to the heap. Strings and symbols are one type: a symbol is an interned
// String (one per text), compared by identity where the VM uses names (object keys, methods).

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use num_bigint::BigInt;

use crate::args::Args;
use crate::code::{Closure, Code, Lazy, Module};
use crate::collections::{List, MList, MMap, MSet, Map, Object, Set};
use crate::env::Env;
use crate::heap::{addr, gc, same, AnyOpaque, Gc, Header};
use crate::number::Decimal;
use crate::ops::hash_bytes;
use crate::undefined::{Cause, Kind, Undef};
use crate::vm::{Class, Native};

// ---- strings and symbols ----

/// a String: the text itself is behind this, in the same box (Gc::with_bytes)
pub struct StrData {
    byte_len: usize,
    chars: usize,
    /// the hash of the text, 0 when nothing asked for it yet
    hash: Cell<u32>,
    interned: bool,
    /// a long string past ascii: where every INDEX_STEP'th character starts (see Str::index)
    #[expect(clippy::box_collection, reason = "few strings have one, so it takes one word in all others")]
    index: OnceCell<Box<Vec<u32>>>,
}

// Positions are characters, the text is utf8: a position is found by walking the characters before
// it. A long string past ascii (at least INDEX_MIN bytes) keeps where every INDEX_STEP'th character
// starts, made the first time a position is looked up, so a position takes at most that many steps
// in any order (a loop over a string, like split, would otherwise walk from its start each time)
const INDEX_STEP: usize = 64;
const INDEX_MIN: usize = 256;

#[derive(Clone)]
pub struct Str(Gc<StrData>);

pub type Sym = Str;

thread_local! {
    static SYMBOLS: RefCell<HashMap<u32, SymBucket, BuildHasherDefault<HashKeyHasher>>> = Default::default();
    static EMPTY: Str = Str::new("");
}

/// a non-owning reference to an interned Str in SYMBOLS; StrData::drop removes it when freed
struct SymWeak(ManuallyDrop<Str>);

impl SymWeak {
    fn from_live(s: &Str) -> SymWeak {
        // SAFETY: Str is a single Gc<StrData>; SymWeak is ManuallyDrop and never dropped,
        // and StrData::drop removes this entry by pointer address before the GcBox is freed.
        SymWeak(ManuallyDrop::new(unsafe { std::ptr::read(s) }))
    }
    #[inline]
    fn data_addr(&self) -> usize {
        self.0.0.data_ptr() as usize
    }
    #[inline]
    fn upgrade_if_eq(&self, s: &str) -> Option<Sym> {
        if Gc::strong_count(&self.0.0) > 0 && self.0.as_str() == s {
            Some((*self.0).clone())
        } else {
            None
        }
    }
}

enum SymBucket {
    One(SymWeak),
    Many(Vec<SymWeak>),
}

impl SymBucket {
    fn find(&self, s: &str) -> Option<Sym> {
        match self {
            SymBucket::One(e) => e.upgrade_if_eq(s),
            SymBucket::Many(v) => v.iter().find_map(|e| e.upgrade_if_eq(s)),
        }
    }
    fn push(&mut self, entry: SymWeak) {
        match self {
            SymBucket::Many(v) => v.push(entry),
            SymBucket::One(_) => {
                let SymBucket::One(first) = std::mem::replace(self, SymBucket::Many(Vec::new())) else {
                    unreachable!()
                };
                *self = SymBucket::Many(vec![first, entry]);
            }
        }
    }
    /// remove the entry at addr; returns true if the bucket is now empty
    fn remove(&mut self, addr: usize) -> bool {
        match self {
            SymBucket::One(e) => e.data_addr() == addr,
            SymBucket::Many(v) => {
                if let Some(i) = v.iter().position(|e| e.data_addr() == addr) {
                    v.swap_remove(i);
                }
                v.is_empty()
            }
        }
    }
}

/// identity/mixer hasher for already-hashed u32 symbol keys
#[derive(Default)]
struct HashKeyHasher(u64);
impl Hasher for HashKeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0 ^= hash_bytes(bytes);
    }
    fn write_u32(&mut self, n: u32) {
        let h = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 32);
    }
}

#[inline]
fn sym_hash(s: &str) -> u32 {
    (hash_bytes(s.as_bytes()) as u32).max(1)
}

impl Drop for StrData {
    fn drop(&mut self) {
        if !self.interned {
            return;
        }
        let h = self.hash.get();
        let addr = self as *const StrData as usize;
        let _ = SYMBOLS.try_with(|syms| {
            let mut syms = syms.borrow_mut();
            let empty = syms.get_mut(&h).is_some_and(|b| b.remove(addr));
            if empty {
                syms.remove(&h);
                if syms.capacity() > 1024 && syms.len() * 4 < syms.capacity() {
                    syms.shrink_to_fit();
                }
            }
        });
    }
}

impl Str {
    fn make(s: &str, interned: bool, hash: u32) -> Str {
        let chars = if s.is_ascii() { s.len() } else { s.chars().count() };
        let data = StrData { byte_len: s.len(), chars, hash: Cell::new(hash), interned, index: OnceCell::new() };
        Str(Gc::with_bytes(data, s.as_bytes()))
    }
    pub fn new(s: &str) -> Str {
        Str::make(s, false, 0)
    }
    /// the String of one character; for ascii always the same one
    pub fn of_char(c: char) -> Str {
        thread_local! {
            static ASCII: Vec<Str> = (0..128u8).map(|b| Str::new(std::str::from_utf8(&[b]).unwrap())).collect();
        }
        if c.is_ascii() {
            return ASCII.with(|a| a[c as usize].clone());
        }
        Str::new(c.encode_utf8(&mut [0; 4]))
    }
    pub fn from_string(s: String) -> Str {
        Str::new(&s)
    }
    pub fn empty() -> Str {
        EMPTY.with(|e| e.clone())
    }
    /// the symbol of a text, only if it is already interned (does not allocate or insert)
    pub fn find_sym(&self) -> Option<Sym> {
        if self.0.interned {
            return Some(self.clone());
        }
        let s = self.as_str();
        let h = self.text_hash();
        SYMBOLS.with(|syms| syms.borrow().get(&h).and_then(|b| b.find(s)))
    }
    /// the symbol of a text: the one interned String for it
    pub fn sym(s: &str) -> Sym {
        let h = sym_hash(s);
        SYMBOLS.with(|syms| {
            let mut syms = syms.borrow_mut();
            if let Some(bucket) = syms.get_mut(&h) {
                if let Some(v) = bucket.find(s) {
                    return v;
                }
                let v = Str::make(s, true, h);
                bucket.push(SymWeak::from_live(&v));
                return v;
            }
            let v = Str::make(s, true, h);
            syms.insert(h, SymBucket::One(SymWeak::from_live(&v)));
            v
        })
    }
    /// this text as a symbol
    pub fn intern(&self) -> Sym {
        if self.0.interned {
            return self.clone();
        }
        Str::sym(self.as_str())
    }
    #[inline]
    pub fn as_str(&self) -> &str {
        // make put the bytes of a str there
        unsafe { std::str::from_utf8_unchecked(Gc::bytes(&self.0)) }
    }
    /// the hash of the text (kept, so a key is hashed once)
    #[inline]
    pub fn text_hash(&self) -> u32 {
        match self.0.hash.get() {
            0 => {
                let h = (hash_bytes(self.as_str().as_bytes()) as u32).max(1);
                self.0.hash.set(h);
                h
            }
            h => h,
        }
    }
    #[inline]
    pub fn is_sym(&self) -> bool {
        self.0.interned
    }
    /// size in characters (code points)
    #[inline]
    pub fn len(&self) -> usize {
        self.0.chars
    }
    #[inline]
    pub fn byte_len(&self) -> usize {
        self.0.byte_len
    }
    #[inline]
    pub fn is_ascii(&self) -> bool {
        self.0.chars == self.0.byte_len
    }
    pub fn is_empty(&self) -> bool {
        self.0.byte_len == 0
    }
    #[inline]
    pub fn ptr_eq(&self, other: &Str) -> bool {
        same(&self.0, &other.0)
    }
    pub fn addr(&self) -> usize {
        addr(&self.0)
    }
    /// the byte offsets of characters 0, INDEX_STEP, 2 * INDEX_STEP, ... up to and with the end
    fn index(&self) -> &[u32] {
        self.0.index.get_or_init(|| {
            let mut index = Vec::with_capacity(self.0.chars / INDEX_STEP + 1);
            for (c, (i, _)) in self.as_str().char_indices().enumerate() {
                if c % INDEX_STEP == 0 {
                    index.push(i as u32);
                }
            }
            if self.0.chars.is_multiple_of(INDEX_STEP) {
                index.push(self.0.byte_len as u32);
            }
            Box::new(index)
        })
    }
    /// the byte offset of character at (0 based); len() gives the end
    pub fn byte_offset(&self, at: usize) -> usize {
        if self.is_ascii() {
            return at.min(self.0.byte_len);
        }
        if at >= self.0.chars {
            return self.0.byte_len;
        }
        let (start, skip) = if self.0.byte_len >= INDEX_MIN && at >= INDEX_STEP {
            (self.index()[at / INDEX_STEP] as usize, at % INDEX_STEP)
        } else {
            (0, at)
        };
        match self.as_str()[start..].char_indices().nth(skip) {
            Some((i, _)) => start + i,
            None => self.0.byte_len,
        }
    }
    /// the character (0 based) that byte offset byte is in; a character it cuts counts whole, the
    /// end gives len()
    pub fn char_at_byte(&self, byte: usize) -> usize {
        if self.is_ascii() {
            return byte.min(self.0.byte_len);
        }
        let (mut c, start) = if self.0.byte_len >= INDEX_MIN {
            let index = self.index();
            // the last indexed character at or before byte
            let k = index.partition_point(|&b| b as usize <= byte).max(1) - 1;
            (k * INDEX_STEP, index[k] as usize)
        } else {
            (0, 0)
        };
        for (i, _) in self.as_str()[start..].char_indices() {
            if start + i >= byte {
                break;
            }
            c += 1;
        }
        c
    }
    /// characters from first, count of them (0 based)
    pub fn sub(&self, first: usize, count: usize) -> Str {
        if first == 0 && count >= self.len() {
            return self.clone();
        }
        let a = self.byte_offset(first);
        let b = self.byte_offset(first + count);
        Str::new(&self.as_str()[a..b])
    }
    /// the code point of the character at (0 based)
    pub fn code_at(&self, at: usize) -> Option<u32> {
        if self.is_ascii() {
            return self.as_str().as_bytes().get(at).map(|b| *b as u32);
        }
        if at >= self.0.chars {
            return None;
        }
        self.as_str()[self.byte_offset(at)..].chars().next().map(|c| c as u32)
    }
}

impl PartialEq for Str {
    fn eq(&self, other: &Str) -> bool {
        self.ptr_eq(other) || (!(self.0.interned && other.0.interned) && self.as_str() == other.as_str())
    }
}
impl Eq for Str {}
impl Hash for Str {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u32(self.text_hash())
    }
}
impl fmt::Debug for Str {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}
impl fmt::Display for Str {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn sym(s: &str) -> Sym {
    Str::sym(s)
}

// ---- values ----

// Two words: which kind, and the number or the pointer. The kinds that are not counted come first,
// so whether to count is one comparison. The kind fills its word (u64): as a byte, reading a Value
// whole just after its kind was written makes the processor wait for the write (a fifth of all time).
#[repr(u64)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// a global the linker could not find
    Unknown,
    Undef(Undef),
    Str(Str),
    Big(Gc<BigInt>),
    Dec(Gc<Decimal>),
    List(Gc<List>),
    Object(Gc<Object>),
    Map(Gc<Map>),
    Set(Gc<Set>),
    MList(Gc<MList>),
    MMap(Gc<MMap>),
    MSet(Gc<MSet>),
    Args(Gc<Args>),
    Result(Gc<Vec<Value>>),
    Closure(Gc<Closure>),
    Lazy(Gc<Lazy>),
    LazyData(Gc<Value>),
    Native(Gc<Native>),
    Class(Gc<Class>),
    Env(Gc<Env>),
    Code(Gc<Code>),
    Module(Gc<Module>),
    /// a class of a script, and an object of one
    UClass(Gc<crate::userclass::UserClass>),
    UObject(Gc<crate::userclass::UserObject>),
    /// all other kinds of values: Buffer, StackTrace, ...
    Opaque(AnyOpaque),
}

const _: () = assert!(std::mem::size_of::<Value>() == 16 && std::mem::size_of::<Option<Value>>() == 16);

impl Clone for Value {
    #[inline]
    fn clone(&self) -> Value {
        if let Some(h) = self.header() {
            h.retain();
        }
        // the bits of a Value are its kind and a plain value, or a pointer counted just now
        unsafe { std::ptr::read(self) }
    }
}

impl Value {
    /// raw pointer to the header of its box in the heap, keeping full GcBox provenance; None for a plain value
    #[inline(always)]
    pub fn header_ptr(&self) -> Option<NonNull<Header>> {
        use Value::*;
        Some(match self {
            Null | Bool(_) | Int(_) | Float(_) | Unknown => return None,
            Str(g) => g.0.header_ptr(),
            Undef(g) => g.0.header_ptr(),
            Big(g) => g.header_ptr(),
            Dec(g) => g.header_ptr(),
            List(g) => g.header_ptr(),
            Object(g) => g.header_ptr(),
            Map(g) => g.header_ptr(),
            Set(g) => g.header_ptr(),
            MList(g) => g.header_ptr(),
            MMap(g) => g.header_ptr(),
            MSet(g) => g.header_ptr(),
            Args(g) => g.header_ptr(),
            Result(g) => g.header_ptr(),
            Closure(g) => g.header_ptr(),
            Lazy(g) => g.header_ptr(),
            LazyData(g) => g.header_ptr(),
            Native(g) => g.header_ptr(),
            Class(g) => g.header_ptr(),
            Env(g) => g.header_ptr(),
            Code(g) => g.header_ptr(),
            Module(g) => g.header_ptr(),
            UClass(g) => g.header_ptr(),
            UObject(g) => g.header_ptr(),
            Opaque(g) => g.header_ptr(),
        })
    }

    /// the header of its box in the heap; None for a plain value
    #[inline(always)]
    pub fn header(&self) -> Option<&Header> {
        self.header_ptr().map(|h| unsafe { &*h.as_ptr() })
    }

    /// can this value never be part of a cycle (see heap.rs)
    #[inline]
    pub fn acyclic(&self) -> bool {
        !self.header().is_some_and(|h| h.may_cycle())
    }
}

impl crate::heap::Trace for Value {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.value(self)
    }
}

/// the names of the kinds in kind_slot order (a String and a symbol are one kind: "String")
pub const KIND_SLOTS: [&str; 28] = [
    "Null", "Bool", "Int", "Float", "Undefined", "String", "Num", "Decimal", "List", "Object", "Map", "Set",
    "MutableList", "MutableMap", "MutableSet", "Args", "Result", "Function", "BLazy", "BLazyData", "Native",
    "Class", "Env", "BCode", "BModule", "Unknown", "UserClass", "UserObject",
];

pub const NULL: Value = Value::Null;
pub const TRUE: Value = Value::Bool(true);
pub const FALSE: Value = Value::Bool(false);

impl Value {
    #[inline]
    pub fn str(s: &str) -> Value {
        Value::Str(Str::new(s))
    }
    #[inline]
    pub fn string(s: String) -> Value {
        Value::Str(Str::from_string(s))
    }
    #[inline]
    pub fn sym(s: &str) -> Value {
        Value::Str(Str::sym(s))
    }
    #[inline]
    pub fn bool(b: bool) -> Value {
        Value::Bool(b)
    }
    pub fn list(v: Vec<Value>) -> Value {
        Value::List(gc(List::new(v)))
    }
    pub fn undef() -> Value {
        Value::Undef(Undef::new(None))
    }
    pub fn undef_msg(msg: &str) -> Value {
        Value::undef_cause(Cause::Text(Str::new(msg)))
    }
    /// undefined, and why
    pub fn undef_cause(cause: Cause) -> Value {
        Value::Undef(Undef::new(Some(cause)))
    }
    /// what a lookup of an index gives that something of this size does not have
    pub fn no_index(at: Option<&Value>, size: usize, kind: Kind) -> Value {
        Value::undef_cause(Cause::Index(at.cloned().unwrap_or(Value::Null), size, kind))
    }
    /// what a lookup of a key gives that a map does not have
    pub fn no_key(key: &Value) -> Value {
        Value::undef_cause(Cause::Key(if crate::natives::weakmap::can_be_key(key) { None } else { Some(key.clone()) }))
    }
    /// what the first, last, largest, ... of something without elements gives
    pub fn no_element(kind: Kind) -> Value {
        Value::undef_cause(Cause::Empty(kind))
    }

    #[inline]
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
    #[inline]
    pub fn is_undef(&self) -> bool {
        matches!(self, Value::Undef(_))
    }
    #[inline]
    pub fn is_str(&self) -> bool {
        matches!(self, Value::Str(_))
    }
    #[inline]
    pub fn as_str(&self) -> Option<&Str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_sym(&self) -> Option<Sym> {
        match self {
            Value::Str(s) => Some(s.intern()),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&Gc<List>> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }
    pub fn as_object(&self) -> Option<&Gc<Object>> {
        match self {
            Value::Object(o) => Some(o),
            _ => None,
        }
    }
    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Float(_) | Value::Big(_) | Value::Dec(_))
    }

    /// whether a condition takes this as true: all but null, false and undefined
    #[inline]
    pub fn truthy(&self) -> bool {
        !matches!(self, Value::Null | Value::Bool(false) | Value::Undef(_))
    }

    /// the first of multiple results, or the value itself
    #[inline(always)]
    pub fn first(self) -> Value {
        if let Value::Result(_) = self {
            return self.result(0);
        }
        self
    }
    /// result at (0 based) of multiple results; a plain value is result 0
    #[inline]
    pub fn result(&self, at: usize) -> Value {
        match self {
            Value::Result(r) => r.get(at).cloned().unwrap_or_else(|| self.no_value(at)),
            v if at == 0 => v.clone(),
            // `a, b = undefined`: all undefined
            v @ Value::Undef(_) => v.clone(),
            _ => self.no_value(at),
        }
    }

    /// what a name gets for which there is no value
    #[cold]
    #[inline(never)]
    fn no_value(&self, at: usize) -> Value {
        let (size, list) = match self {
            Value::Result(r) => (r.len(), false),
            v => (1, matches!(v, Value::List(_) | Value::MList(_))),
        };
        Value::undef_cause(Cause::Value(at + 1, size, list))
    }

    /// identity: the same value (equal immediates, the same heap value)
    pub fn same(&self, other: &Value) -> bool {
        use Value::*;
        match (self, other) {
            (Null, Null) | (Unknown, Unknown) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (Float(a), Float(b)) => a.to_bits() == b.to_bits(),
            (Undef(_), Undef(_)) => true,
            (Str(a), Str(b)) => a.ptr_eq(b),
            _ => match (self.heap_addr(), other.heap_addr()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        }
    }

    #[inline]
    pub fn heap_addr(&self) -> Option<usize> {
        self.header().map(|h| h.addr())
    }

    /// a WeakMap or WeakValueMap holds this value weakly (or no longer); false when it cannot be: a
    /// plain value, or one the VM keeps to itself
    pub fn set_weak(&self, on: bool) -> bool {
        match self.header() {
            Some(h) if self.can_be_weak() => h.set_weak(on),
            _ => return false,
        }
        true
    }
    pub fn can_be_weak(&self) -> bool {
        use Value::*;
        matches!(self, List(_) | Object(_) | Map(_) | Set(_) | MList(_) | MMap(_) | MSet(_) | Args(_) | Closure(_) | Native(_) | Class(_) | UClass(_) | UObject(_) | Opaque(_))
    }
    /// see Header::may_cycle_now
    pub fn may_cycle_now(&self) {
        match self.header() {
            Some(h) if self.can_be_weak() => h.may_cycle_now(),
            _ => {}
        }
    }

    /// the slot of the kind of a value in the VM's kind table; None for an Opaque value
    #[inline]
    pub fn kind_slot(&self) -> Option<usize> {
        use Value::*;
        Some(match self {
            Null => 0,
            Bool(_) => 1,
            Int(_) => 2,
            Float(_) => 3,
            Undef(_) => 4,
            Str(_) => 5,
            Big(_) => 6,
            Dec(_) => 7,
            List(_) => 8,
            Object(_) => 9,
            Map(_) => 10,
            Set(_) => 11,
            MList(_) => 12,
            MMap(_) => 13,
            MSet(_) => 14,
            Args(_) => 15,
            Result(_) => 16,
            Closure(_) => 17,
            Lazy(_) => 18,
            LazyData(_) => 19,
            Native(_) => 20,
            Class(_) => 21,
            Env(_) => 22,
            Code(_) => 23,
            Module(_) => 24,
            Unknown => 25,
            UClass(_) => 26,
            UObject(_) => 27,
            Opaque(_) => return None,
        })
    }

    /// the name of the kind of value, as the VM knows it
    pub fn kind_name(&self) -> &'static str {
        use Value::*;
        match self {
            Null => "Null",
            Bool(_) => "Bool",
            Int(_) => "Int",
            Float(_) => "Float",
            Undef(_) => "Undefined",
            Str(s) => {
                if s.is_sym() {
                    "Symbol"
                } else {
                    "String"
                }
            }
            Big(_) => "Num",
            Dec(_) => "Decimal",
            List(_) => "List",
            Object(_) => "Object",
            Map(_) => "Map",
            Set(_) => "Set",
            MList(_) => "MutableList",
            MMap(_) => "MutableMap",
            MSet(_) => "MutableSet",
            Args(_) => "Args",
            Result(_) => "Result",
            Closure(_) => "Function",
            Lazy(_) => "BLazy",
            LazyData(_) => "BLazyData",
            Native(_) => "Native",
            Class(_) => "Class",
            Env(_) => "Env",
            Code(_) => "BCode",
            Module(_) => "BModule",
            UClass(_) => "UserClass",
            UObject(o) => {
                if o.cls.mutable {
                    "MutableUserObject"
                } else {
                    "UserObject"
                }
            }
            Opaque(o) => o.kind_name(),
            Unknown => "Unknown",
        }
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}
impl From<i64> for Value {
    fn from(i: i64) -> Value {
        Value::Int(i)
    }
}
impl From<Str> for Value {
    fn from(s: Str) -> Value {
        Value::Str(s)
    }
}
impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::str(s)
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&crate::print::repr(self))
    }
}

impl crate::heap::Trace for StrData {
    const MAY_CYCLE: bool = false;
    #[inline]
    fn bytes(&self) -> usize {
        self.byte_len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_are_freed_when_dropped() {
        let names: Vec<String> = (0..1000).map(|i| format!("__leak_test_sym_{}", i)).collect();
        let syms: Vec<Sym> = names.iter().map(|s| Str::sym(s)).collect();
        SYMBOLS.with(|t| {
            let t = t.borrow();
            assert!(names.iter().all(|s| t.get(&sym_hash(s)).and_then(|b| b.find(s)).is_some()));
        });
        drop(syms);
        SYMBOLS.with(|t| {
            let t = t.borrow();
            let remaining = names.iter().filter(|s| t.get(&sym_hash(s)).and_then(|b| b.find(s)).is_some()).count();
            assert_eq!(remaining, 0, "{} symbols leaked in SYMBOLS after drop", remaining);
        });
    }
}
