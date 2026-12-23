// Values: what a hotel program computes with.
//
// A Value is a small enum: the immediate values (null, booleans, small ints, floats) inline, all
// others a `Gc` pointer to the heap. Strings and symbols are one type: a symbol is an interned
// String (one per text), compared by identity where the VM uses names (object keys, methods).

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};

use num_bigint::BigInt;

use crate::args::Args;
use crate::code::{Closure, Code, Lazy, Module};
use crate::collections::{List, MList, MMap, MSet, Map, Object, Set};
use crate::env::Env;
use crate::heap::{addr, gc, same, Gc};
use crate::number::Decimal;
use crate::undefined::Undef;
use crate::vm::{Class, Native, Opaque};

// ---- strings and symbols ----

pub struct StrData {
    s: Box<str>,
    chars: usize,
    interned: bool,
    /// a long string past ascii: where every INDEX_STEP'th character starts (see Str::index)
    index: OnceCell<Box<[u32]>>,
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
    static SYMBOLS: RefCell<HashMap<Box<str>, Str>> = RefCell::new(HashMap::new());
    static EMPTY: Str = Str::new_plain("");
}

impl Str {
    fn new_plain(s: &str) -> Str {
        Str(gc(StrData { chars: s.chars().count(), s: s.into(), interned: false, index: OnceCell::new() }))
    }
    pub fn new(s: &str) -> Str {
        Str::new_plain(s)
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
        let chars = s.chars().count();
        Str(gc(StrData { s: s.into_boxed_str(), chars, interned: false, index: OnceCell::new() }))
    }
    pub fn empty() -> Str {
        EMPTY.with(|e| e.clone())
    }
    /// the symbol of a text: the one interned String for it
    pub fn sym(s: &str) -> Sym {
        SYMBOLS.with(|syms| {
            let mut syms = syms.borrow_mut();
            if let Some(v) = syms.get(s) {
                return v.clone();
            }
            let v = Str(gc(StrData { chars: s.chars().count(), s: s.into(), interned: true, index: OnceCell::new() }));
            syms.insert(s.into(), v.clone());
            v
        })
    }
    /// this text as a symbol
    pub fn intern(&self) -> Sym {
        if self.0.interned {
            return self.clone();
        }
        Str::sym(&self.0.s)
    }
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0.s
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
        self.0.s.len()
    }
    #[inline]
    pub fn is_ascii(&self) -> bool {
        self.0.chars == self.0.s.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.s.is_empty()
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
            for (c, (i, _)) in self.0.s.char_indices().enumerate() {
                if c % INDEX_STEP == 0 {
                    index.push(i as u32);
                }
            }
            if self.0.chars % INDEX_STEP == 0 {
                index.push(self.0.s.len() as u32);
            }
            index.into_boxed_slice()
        })
    }
    /// the byte offset of character at (0 based); len() gives the end
    pub fn byte_offset(&self, at: usize) -> usize {
        if self.is_ascii() {
            return at.min(self.0.s.len());
        }
        if at >= self.0.chars {
            return self.0.s.len();
        }
        let (start, skip) = if self.0.s.len() >= INDEX_MIN && at >= INDEX_STEP {
            (self.index()[at / INDEX_STEP] as usize, at % INDEX_STEP)
        } else {
            (0, at)
        };
        match self.0.s[start..].char_indices().nth(skip) {
            Some((i, _)) => start + i,
            None => self.0.s.len(),
        }
    }
    /// the character (0 based) that byte offset byte is in; a character it cuts counts whole, the
    /// end gives len()
    pub fn char_at_byte(&self, byte: usize) -> usize {
        if self.is_ascii() {
            return byte.min(self.0.s.len());
        }
        let (mut c, start) = if self.0.s.len() >= INDEX_MIN {
            let index = self.index();
            // the last indexed character at or before byte
            let k = index.partition_point(|&b| b as usize <= byte).max(1) - 1;
            (k * INDEX_STEP, index[k] as usize)
        } else {
            (0, 0)
        };
        for (i, _) in self.0.s[start..].char_indices() {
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
        Str::new(&self.0.s[a..b])
    }
    /// the code point of the character at (0 based)
    pub fn code_at(&self, at: usize) -> Option<u32> {
        if self.is_ascii() {
            return self.0.s.as_bytes().get(at).map(|b| *b as u32);
        }
        if at >= self.0.chars {
            return None;
        }
        self.0.s[self.byte_offset(at)..].chars().next().map(|c| c as u32)
    }
}

impl PartialEq for Str {
    fn eq(&self, other: &Str) -> bool {
        self.ptr_eq(other) || (!(self.0.interned && other.0.interned) && self.0.s == other.0.s)
    }
}
impl Eq for Str {}
impl Hash for Str {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.0.s.hash(h)
    }
}
impl fmt::Debug for Str {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?}", &*self.0.s)
    }
}
impl fmt::Display for Str {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0.s)
    }
}

pub fn sym(s: &str) -> Sym {
    Str::sym(s)
}

// ---- values ----

#[derive(Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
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
    Opaque(Gc<dyn Opaque>),
    /// a global the linker could not find
    Unknown,
}

impl Value {
    /// can this value never be part of a cycle (see heap.rs)
    #[inline]
    pub fn acyclic(&self) -> bool {
        use crate::heap::Gc as G;
        match self {
            Value::Undef(u) => !G::may_cycle(&u.0),
            Value::List(g) => !G::may_cycle(g),
            Value::Object(g) => !G::may_cycle(g),
            Value::Map(g) => !G::may_cycle(g),
            Value::Set(g) => !G::may_cycle(g),
            Value::MList(g) => !G::may_cycle(g),
            Value::MMap(g) => !G::may_cycle(g),
            Value::MSet(g) => !G::may_cycle(g),
            Value::Args(g) => !G::may_cycle(g),
            Value::Result(g) => !G::may_cycle(g),
            Value::Closure(g) => !G::may_cycle(g),
            Value::Lazy(g) => !G::may_cycle(g),
            Value::LazyData(g) => !G::may_cycle(g),
            Value::Env(g) => !G::may_cycle(g),
            Value::UClass(g) => !G::may_cycle(g),
            Value::UObject(g) => !G::may_cycle(g),
            Value::Opaque(g) => !G::may_cycle(g),
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Big(_)
            | Value::Dec(_) | Value::Native(_) | Value::Class(_) | Value::Code(_) | Value::Module(_)
            | Value::Unknown => true,
        }
    }
}

impl crate::heap::Trace for Value {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        match self {
            Value::Undef(u) => t.gc(&u.0),
            Value::List(g) => t.gc(g),
            Value::Object(g) => t.gc(g),
            Value::Map(g) => t.gc(g),
            Value::Set(g) => t.gc(g),
            Value::MList(g) => t.gc(g),
            Value::MMap(g) => t.gc(g),
            Value::MSet(g) => t.gc(g),
            Value::Args(g) => t.gc(g),
            Value::Result(g) => t.gc(g),
            Value::Closure(g) => t.gc(g),
            Value::Lazy(g) => t.gc(g),
            Value::LazyData(g) => t.gc(g),
            Value::Env(g) => t.gc(g),
            Value::UClass(g) => t.gc(g),
            Value::UObject(g) => t.gc(g),
            Value::Opaque(g) => t.gc(g),
            // never part of a cycle: plain values, and what the VM keeps for good (natives, the
            // built-in classes, code and modules)
            Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Big(_)
            | Value::Dec(_) | Value::Native(_) | Value::Class(_) | Value::Code(_) | Value::Module(_)
            | Value::Unknown => {}
        }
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
        Value::Undef(Undef::new(Some(Str::new(msg))))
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
    #[inline]
    pub fn first(self) -> Value {
        match self {
            Value::Result(r) => r.first().cloned().unwrap_or(Value::Null),
            v => v,
        }
    }
    /// result at (0 based) of multiple results; a plain value is result 0
    #[inline]
    pub fn result(&self, at: usize) -> Value {
        match self {
            Value::Result(r) => r.get(at).cloned().unwrap_or(Value::Null),
            v if at == 0 => v.clone(),
            // `a, b = undefined`: all undefined
            v @ Value::Undef(_) => v.clone(),
            _ => Value::Null,
        }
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

    pub fn heap_addr(&self) -> Option<usize> {
        use Value::*;
        Some(match self {
            Str(s) => s.addr(),
            Big(v) => addr(v),
            Dec(v) => addr(v),
            List(v) => addr(v),
            Object(v) => addr(v),
            Map(v) => addr(v),
            Set(v) => addr(v),
            MList(v) => addr(v),
            MMap(v) => addr(v),
            MSet(v) => addr(v),
            Args(v) => addr(v),
            Result(v) => addr(v),
            Closure(v) => addr(v),
            Lazy(v) => addr(v),
            LazyData(v) => addr(v),
            Native(v) => addr(v),
            Class(v) => addr(v),
            Env(v) => addr(v),
            Code(v) => addr(v),
            Module(v) => addr(v),
            UClass(v) => addr(v),
            UObject(v) => addr(v),
            Opaque(v) => addr(v),
            _ => return None,
        })
    }

    /// a WeakMap or WeakValueMap holds this value weakly (or no longer); false when it cannot be: a
    /// plain value, or one the VM keeps to itself
    pub fn set_weak(&self, on: bool) -> bool {
        match self {
            Value::List(g) => Gc::set_weak(g, on),
            Value::Object(g) => Gc::set_weak(g, on),
            Value::Map(g) => Gc::set_weak(g, on),
            Value::Set(g) => Gc::set_weak(g, on),
            Value::MList(g) => Gc::set_weak(g, on),
            Value::MMap(g) => Gc::set_weak(g, on),
            Value::MSet(g) => Gc::set_weak(g, on),
            Value::Args(g) => Gc::set_weak(g, on),
            Value::Closure(g) => Gc::set_weak(g, on),
            Value::Native(g) => Gc::set_weak(g, on),
            Value::Class(g) => Gc::set_weak(g, on),
            Value::UClass(g) => Gc::set_weak(g, on),
            Value::UObject(g) => Gc::set_weak(g, on),
            Value::Opaque(g) => Gc::set_weak(g, on),
            _ => return false,
        }
        true
    }
    pub fn can_be_weak(&self) -> bool {
        use Value::*;
        matches!(self, List(_) | Object(_) | Map(_) | Set(_) | MList(_) | MMap(_) | MSet(_) | Args(_) | Closure(_) | Native(_) | Class(_) | UClass(_) | UObject(_) | Opaque(_))
    }
    /// see Gc::may_cycle_now
    pub fn may_cycle_now(&self) {
        match self {
            Value::List(g) => Gc::may_cycle_now(g),
            Value::Object(g) => Gc::may_cycle_now(g),
            Value::Map(g) => Gc::may_cycle_now(g),
            Value::Set(g) => Gc::may_cycle_now(g),
            Value::MList(g) => Gc::may_cycle_now(g),
            Value::MMap(g) => Gc::may_cycle_now(g),
            Value::MSet(g) => Gc::may_cycle_now(g),
            Value::Args(g) => Gc::may_cycle_now(g),
            Value::Closure(g) => Gc::may_cycle_now(g),
            Value::Native(g) => Gc::may_cycle_now(g),
            Value::Class(g) => Gc::may_cycle_now(g),
            Value::UClass(g) => Gc::may_cycle_now(g),
            Value::UObject(g) => Gc::may_cycle_now(g),
            Value::Opaque(g) => Gc::may_cycle_now(g),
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
}
