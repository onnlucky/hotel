// Buffer, and Bytes: immutable bytes compared by value.

use std::any::Any;
use std::cmp::Ordering;

use crate::args::Args;
use crate::heap::Gc;
use crate::number;
use crate::print;
use crate::value::Value;
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

use super::kinds::Buffer;

// ---- Bytes ----

pub struct Bytes(pub Box<[u8]>);

impl Opaque for Bytes {
    fn kind_name(&self) -> &'static str {
        "Bytes"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn to_text(&self, _v: &Value) -> String {
        bytes_code(&self.0)
    }
    fn equals(&self, other: &Value) -> bool {
        bytes_of(other).map_or(false, |o| o.0 == self.0)
    }
    fn hash(&self) -> Option<u64> {
        let mut h: u64 = 0xb17e5;
        for b in self.0.iter() {
            h = h.wrapping_mul(31).wrapping_add(*b as u64);
        }
        Some(h)
    }
    fn compare(&self, other: &Value) -> Option<Ordering> {
        bytes_of(other).map(|o| self.0.cmp(&o.0))
    }
}

pub fn bytes_value(b: Vec<u8>) -> Value {
    Value::Opaque(crate::heap::gc_opaque(Bytes(b.into_boxed_slice())))
}

pub fn bytes_of(v: &Value) -> Option<Gc<Bytes>> {
    match v {
        Value::Opaque(o) => downcast_opaque::<Bytes>(o),
        _ => None,
    }
}

fn is_text_byte(c: u8) -> bool {
    (0x20..0x7f).contains(&c) || c == b'\n' || c == b'\t' || c == b'\r'
}

/// bytes written as hotel code, `Bytes(0x01, "text\n", 0xFF)`: a run of 4 or more printable ascii
/// characters is written as text, as are all bytes when all are; past max characters it ends with
/// `...)`
pub fn bytes_code_max(d: &[u8], max: usize) -> String {
    let mut out = String::from("Bytes(");
    let mut i = 0;
    while i < d.len() {
        if out.len() > max {
            out.push_str("...");
            break;
        }
        if i > 0 {
            out.push_str(", ");
        }
        let mut j = i;
        while j < d.len() && is_text_byte(d[j]) {
            j += 1;
        }
        if j - i >= 4 || (i == 0 && j == d.len()) {
            out.push('"');
            for &c in &d[i..j] {
                if out.len() > max {
                    break;
                }
                match c {
                    b'"' => out.push_str("\\\""),
                    b'\\' => out.push_str("\\\\"),
                    b'$' => out.push_str("\\$"),
                    b'\n' => out.push_str("\\n"),
                    b'\t' => out.push_str("\\t"),
                    b'\r' => out.push_str("\\r"),
                    c => out.push(c as char),
                }
            }
            out.push('"');
            i = j;
            continue;
        }
        out.push_str(&format!("0x{:02X}", d[i]));
        i += 1;
    }
    out.push(')');
    out
}
pub fn bytes_code(d: &[u8]) -> String {
    bytes_code_max(d, i32::MAX as usize)
}

// ---- MutableBytes ----

pub struct MutableBytes {
    pub data: std::cell::RefCell<Vec<u8>>,
    pub version: std::cell::Cell<i64>,
    pub epoch: std::cell::Cell<i64>, // see journal.rs
    pub lock: crate::task::Lock,
}
impl MutableBytes {
    pub fn new(data: Vec<u8>) -> MutableBytes {
        MutableBytes {
            data: std::cell::RefCell::new(data),
            version: std::cell::Cell::new(0),
            epoch: std::cell::Cell::new(crate::journal::epoch_now()),
            lock: Default::default(),
        }
    }
}
impl Opaque for MutableBytes {
    fn kind_name(&self) -> &'static str {
        "MutableBytes"
    }
    fn lock(&self) -> Option<&crate::task::Lock> {
        Some(&self.lock)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn to_text(&self, _v: &Value) -> String {
        bytes_code(&self.data.borrow())
    }
}
pub fn mutable_bytes_value(b: Vec<u8>) -> Value {
    Value::Opaque(crate::heap::gc_opaque(MutableBytes::new(b)))
}
pub fn mutable_bytes_of(v: &Value) -> Option<Gc<MutableBytes>> {
    match v {
        Value::Opaque(o) => downcast_opaque::<MutableBytes>(o),
        _ => None,
    }
}

/// the bytes of a Bytes or MutableBytes
pub fn bytes_data(v: &Value) -> Option<Vec<u8>> {
    if let Some(b) = bytes_of(v) {
        return Some(b.0.to_vec());
    }
    mutable_bytes_of(v).map(|m| m.data.borrow().clone())
}

/// what read gives for the bytes of a Bytes or MutableBytes, without a copy of them
fn with_bytes<T>(v: &Value, read: impl FnOnce(&[u8]) -> T) -> Option<T> {
    if let Some(b) = bytes_of(v) {
        return Some(read(&b.0));
    }
    mutable_bytes_of(v).map(|m| read(&m.data.borrow()))
}

/// the byte a number is, or None when it is no whole number from 0 to 255
pub fn byte_of(v: &Value) -> Option<u8> {
    match v {
        Value::Int(n) => (0..=255).contains(n).then_some(*n as u8),
        v if v.is_number() => {
            let d = number::to_f64(v);
            (d >= 0.0 && d <= 255.0 && d == d.trunc()).then_some(d as u8)
        }
        _ => None,
    }
}

/// a list whose elements are being collected
enum Items {
    List(Gc<crate::collections::List>),
    Copy(Vec<Value>),
}
struct Level {
    items: Items,
    at: usize,
    /// the address of the MutableList these are the elements of, in `open` meanwhile
    mutable: Option<usize>,
}

/// the bytes of a value as Bytes(v) takes them: a byte, Bytes, a String (utf8), a Buffer (read),
/// null (nothing), or Lists of these. All that takes bytes goes through here: Bytes, MutableBytes,
/// `+`, Buffer and the hashes.
///
/// Lists are walked with a stack of our own, however deep they are nested. Only a MutableList can
/// hold itself, so those we are inside of are kept in `open`; one that is there twice, but not
/// inside itself, is fine.
pub fn write_object(out: &mut Vec<u8>, v: &Value) -> Result<(), String> {
    let mut levels: Vec<Level> = vec![];
    let mut open = std::collections::HashSet::new();
    let mut v = v.clone();
    loop {
        match &v {
            Value::List(l) => levels.push(Level { items: Items::List(l.clone()), at: 0, mutable: None }),
            Value::MList(l) => {
                let address = crate::heap::addr(l);
                if !open.insert(address) {
                    return Err("a MutableList that contains itself has no bytes".into());
                }
                let items = Items::Copy(l.items.borrow().clone());
                levels.push(Level { items, at: 0, mutable: Some(address) });
            }
            Value::Args(a) => levels.push(Level { items: Items::Copy(a.positional()), at: 0, mutable: None }),
            v => write_one(out, v)?,
        }
        // the next element, of the innermost list that has one
        v = loop {
            let Some(level) = levels.last_mut() else { return Ok(()) };
            let next = match &level.items {
                Items::List(l) => l.items.get(level.at).cloned(),
                Items::Copy(items) => items.get(level.at).cloned(),
            };
            level.at += 1;
            if let Some(next) = next {
                break next;
            }
            if let Some(address) = level.mutable {
                open.remove(&address);
            }
            levels.pop();
        };
    }
}

/// the bytes of a value that is no list
fn write_one(out: &mut Vec<u8>, v: &Value) -> Result<(), String> {
    match v {
        Value::Null => return Ok(()),
        v if v.is_number() => {
            let Some(b) = byte_of(v) else {
                return Err(format!("a byte is a whole number from 0 to 255, not {}", crate::preview::preview(v)));
            };
            out.push(b);
            return Ok(());
        }
        Value::Str(s) => {
            out.extend_from_slice(s.as_str().as_bytes());
            return Ok(());
        }
        Value::Opaque(o) => {
            if let Some(b) = downcast_opaque::<Bytes>(o) {
                out.extend_from_slice(&b.0);
                return Ok(());
            }
            if let Some(m) = downcast_opaque::<MutableBytes>(o) {
                out.extend_from_slice(&m.data.borrow());
                return Ok(());
            }
            if let Some(from) = downcast_opaque::<Buffer>(o) {
                out.extend_from_slice(&from.bytes());
                from.did_read(from.size());
                return Ok(());
            }
        }
        _ => {}
    }
    Err(format!(
        "expected bytes (numbers from 0 to 255), a String, Bytes or Buffer, or a list of those, not {}",
        crate::preview::preview(v)
    ))
}

/// l + r when either is a Bytes or MutableBytes, else None: Bytes(l, r)
pub fn add(vm: &Vm, l: &Value, r: &Value) -> Option<Flow> {
    let is_bytes = |v: &Value| matches!(v, Value::Opaque(_)) && (bytes_of(v).is_some() || mutable_bytes_of(v).is_some());
    if !is_bytes(l) && !is_bytes(r) {
        return None;
    }
    let mut out = vec![];
    Some(match write_object(&mut out, l).and_then(|_| write_object(&mut out, r)) {
        Ok(()) => bytes_value(out).into(),
        Err(e) => vm.fail(format!("{} + {}: {}", vm.preview(l), vm.preview(r), e)),
    })
}

fn bytes_of_args(vm: &mut Vm, args: &[Value], name: &str) -> Result<Vec<u8>, Flow> {
    let mut out = vec![];
    for v in args {
        if let Err(e) = write_object(&mut out, v) {
            return Err(vm.fail(format!("{}: {}", name, e)));
        }
    }
    Ok(out)
}

/// Bytes(*values)
pub fn bytes_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match bytes_of_args(vm, &args.positional(), "Bytes") {
        Ok(b) => bytes_value(b).into(),
        Err(f) => f,
    }
}
//. List.toBytes: the elements as `Bytes`: numbers from 0 to 255, strings (as utf8) and lists of those
//. > [104, "i"].toBytes == Bytes("hi")
pub fn list_to_bytes(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let list = args.target.clone().unwrap_or(Value::Null);
    match bytes_of_args(vm, &[list], "toBytes") {
        Ok(b) => bytes_value(b).into(),
        Err(f) => f,
    }
}
/// Bytes.mutable(*values)
pub fn bytes_mutable_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match bytes_of_args(vm, &args.positional(), "Bytes.mutable") {
        Ok(b) => mutable_bytes_value(b).into(),
        Err(f) => f,
    }
}
/// _bytes_text(bytes): the bytes read as utf8, each invalid part as U+FFFD
pub fn bytes_text(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(d) = args.get(0).and_then(bytes_data) else { return vm.fail("expected Bytes") };
    Value::string(String::from_utf8_lossy(&d).into_owned()).into()
}
fn target_bytes(args: &Args) -> Option<Gc<Bytes>> {
    args.target.as_ref().and_then(bytes_of)
}
fn not_bytes(vm: &mut Vm, args: &Args) -> Flow {
    let t = args.target.clone().unwrap_or(Value::Null);
    vm.fail(format!("expected Bytes, not {}", crate::preview::preview(&t)))
}
macro_rules! target_data {
    ($vm:expr, $args:expr) => {
        match $args.target.as_ref().and_then(bytes_data) {
            Some(d) => d,
            None => return not_bytes($vm, $args),
        }
    };
}
//. Bytes.size: how many bytes there are
pub fn bytes_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(m) = args.target.as_ref().and_then(mutable_bytes_of) {
        return Value::Int(m.data.borrow().len() as i64).into();
    }
    let Some(b) = target_bytes(args) else { return vm.fail("expected Bytes") };
    Value::Int(b.0.len() as i64).into()
}
//. Bytes.get(index, default=undefined): the byte at `index`, a number from 0 to 255; `bytes[index]` does the same
//. [index] counts from 1, or from the end when negative: -1 is the last byte
//. [default] what to give when `index` is past the end
pub fn bytes_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let at = |d: &[u8]| super::kinds::at_offset(args.get(0), d.len()).map(|at| d[at]);
    match args.target.as_ref().and_then(|v| with_bytes(v, at)) {
        None => not_bytes(vm, args),
        Some(Some(b)) => Value::Int(b as i64).into(),
        Some(None) => {
            if args.size() > 1 {
                return args.get(1).cloned().unwrap_or_else(Value::undef).into();
            }
            Value::undef().into()
        }
    }
}
//. Bytes.slice(first, last): the bytes from index `first` up to and including `last`; `bytes[2:4]` does the same
//. > Bytes(1, 2, 3)[2:] == Bytes(2, 3)
pub fn bytes_slice(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let first = int_or(args.get(0), 1);
    let last = int_or(args.get(1), -1);
    let part = |d: &[u8]| {
        let (offset, n) = super::kinds::sub_offset(first, last, d.len());
        d[offset..offset + n].to_vec()
    };
    match args.target.as_ref().and_then(|v| with_bytes(v, part)) {
        Some(d) => bytes_value(d).into(),
        None => not_bytes(vm, args),
    }
}
/// the bytes to look for: a byte, or the bytes of a String, Bytes or MutableBytes
fn needle_of(v: Option<&Value>) -> Option<Vec<u8>> {
    let v = v?;
    if let Some(b) = byte_of(v) {
        return Some(vec![b]);
    }
    if let Value::Str(s) = v {
        return Some(s.as_str().as_bytes().to_vec());
    }
    bytes_data(v)
}
//. Bytes.find(bytes, from=1): the index where `bytes` first occurs, or null
//. [bytes] a byte, string or `Bytes` to look for
//. [from] the index to start looking at
//. > Bytes("a\r\nb").find("\r\n") == 2
pub fn bytes_find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = target_data!(vm, args);
    let Some(needle) = needle_of(args.get(0)) else {
        let v = args.get(0).cloned().unwrap_or(Value::undef());
        return vm.fail(format!("find: expected a byte (0 to 255), String or Bytes, not {}", crate::preview::preview(&v)));
    };
    let from = offset_min(args.named("from").or_else(|| args.get(1)), d.len()).unwrap_or(0);
    let mut at = from;
    while at + needle.len() <= d.len() {
        if d[at..at + needle.len()] == needle[..] {
            return Value::Int(at as i64 + 1).into();
        }
        at += 1;
    }
    Value::Null.into()
}
//. Bytes.startsWith(bytes): true if these bytes begin with `bytes`: a byte, string or `Bytes`
pub fn bytes_starts_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = target_data!(vm, args);
    let Some(n) = needle_of(args.get(0)) else { return vm.fail("startsWith: expected a byte, String or Bytes") };
    Value::Bool(d.starts_with(&n)).into()
}
//. Bytes.endsWith(bytes): true if these bytes end with `bytes`: a byte, string or `Bytes`
pub fn bytes_ends_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = target_data!(vm, args);
    let Some(n) = needle_of(args.get(0)) else { return vm.fail("endsWith: expected a byte, String or Bytes") };
    Value::Bool(d.ends_with(&n)).into()
}
//. Bytes.reverse: new `Bytes` in the opposite order
pub fn bytes_reverse(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut d = target_data!(vm, args);
    d.reverse();
    bytes_value(d).into()
}
//. Bytes.toList: a list of the bytes as numbers
pub fn bytes_to_list(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = target_data!(vm, args);
    Value::list(d.iter().map(|x| Value::Int(*x as i64)).collect()).into()
}
//. Bytes.toBytes: the same bytes as immutable `Bytes`
pub fn bytes_to_bytes(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(t) = args.target.as_ref().filter(|t| bytes_of(t).is_some()) {
        return t.clone().into();
    }
    let d = target_data!(vm, args);
    bytes_value(d).into()
}
//. Bytes.mutable(*values): new `MutableBytes` with the bytes of the values; `bytes.mutable` makes a mutable copy
//. > Bytes.mutable(1, 2).add(3).toList == [1, 2, 3]
pub fn bytes_mutable(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = target_data!(vm, args);
    mutable_bytes_value(d).into()
}
//. Bytes.toHex: the bytes as a string of hexadecimal digits, two for each byte
//. > Bytes(1, 255).toHex == "01ff"
pub fn bytes_to_hex(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = target_data!(vm, args);
    Value::string(d.iter().map(|b| format!("{:02x}", b)).collect::<String>()).into()
}

// ---- MutableBytes methods ----

macro_rules! target_mb {
    ($vm:expr, $args:expr) => {
        match $args.target.as_ref().and_then(mutable_bytes_of) {
            Some(m) => m,
            None => return $vm.fail("expected MutableBytes"),
        }
    };
}
/// a position from 1 that may be past the end (at_offset_raw), else as at_offset
fn mb_at(v: Option<&Value>, size: usize) -> Option<usize> {
    if let Some(Value::Int(i)) = v {
        if *i > 0 {
            return Some(*i as usize - 1);
        }
    }
    super::kinds::at_offset(v, size)
}
//. MutableBytes.set(index, byte): replace the byte at `index`; `bytes[index] = byte` does the same
//. past the end the bytes in between become 0
pub fn mb_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    let size = m.data.borrow().len();
    let Some(at) = mb_at(args.get(0), size) else {
        let v = args.get(0).cloned().unwrap_or(Value::undef());
        return vm.fail(format!("set: no position {} in {} bytes", crate::preview::preview(&v), size));
    };
    let v = args.get(1).cloned().unwrap_or(Value::undef());
    let Some(byte) = byte_of(&v) else {
        return vm.fail(format!("set: a byte is a whole number from 0 to 255, not {}", crate::preview::preview(&v)));
    };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    let mut d = m.data.borrow_mut();
    if at >= d.len() {
        d.resize(at + 1, 0);
    }
    d[at] = byte;
    drop(d);
    args.target.clone().unwrap().into()
}
//. MutableBytes.add(*values): add the bytes of the values at the end; returns these `MutableBytes`
//. [values] numbers from 0 to 255, strings (as utf8), `Bytes`, or lists of those
//. > Bytes.mutable().add(104, "i").toBytes == Bytes("hi")
pub fn mb_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    let b = match bytes_of_args(vm, &args.positional(), "add") {
        Ok(b) => b,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.data.borrow_mut().extend_from_slice(&b);
    args.target.clone().unwrap().into()
}
//. MutableBytes.insert(index, *values): insert the bytes of the values before `index`; returns these `MutableBytes`
pub fn mb_insert(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    let size = m.data.borrow().len();
    let Some(at) = mb_at(args.get(0), size) else {
        let v = args.get(0).cloned().unwrap_or(Value::undef());
        return vm.fail(format!("insert: no position {} in {} bytes", crate::preview::preview(&v), size));
    };
    let at = at.min(size);
    let b = match bytes_of_args(vm, &args.positional()[1.min(args.size())..], "insert") {
        Ok(b) => b,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.data.borrow_mut().splice(at..at, b);
    args.target.clone().unwrap().into()
}
//. MutableBytes.remove(index): remove the byte at `index` and return it, or undefined if there is none
pub fn mb_remove(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    if args.get(0).is_none() {
        return vm.fail("remove(at) needs a position");
    }
    let size = m.data.borrow().len();
    let Some(at) = super::kinds::at_offset(args.get(0), size) else { return Value::undef().into() };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    let b = m.data.borrow_mut().remove(at);
    Value::Int(b as i64).into()
}
//. MutableBytes.splice(first, last, *values): replace the bytes from index `first` up to and including `last`
//. [values] the bytes to put there; without any, the old ones are only removed
//. > b = Bytes.mutable("hello"); b.splice(2, 4, "ipp"); String(b) == "hippo"
pub fn mb_splice(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    let size = m.data.borrow().len();
    let Some(mut from) = offset_min(args.get(0), size) else { return vm.fail("splice: expected a position from") };
    let Some(mut to) = offset_max(args.get(1), size) else { return vm.fail("splice: expected a position to") };
    if from > to {
        std::mem::swap(&mut from, &mut to);
    }
    let b = match bytes_of_args(vm, &args.positional()[2.min(args.size())..], "splice") {
        Ok(b) => b,
        Err(f) => return f,
    };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.data.borrow_mut().splice(from..to, b);
    args.target.clone().unwrap().into()
}
//. MutableBytes.pop: remove the last byte and return it, or undefined if there is none
pub fn mb_pop(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    if let Some(f) = vm.change(&m) {
        return f;
    }
    let v = m.data.borrow_mut().pop();
    match v {
        Some(b) => Value::Int(b as i64).into(),
        None => Value::undef().into(),
    }
}
//. MutableBytes.clear: remove all bytes; returns these `MutableBytes`
pub fn mb_clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.data.borrow_mut().clear();
    args.target.clone().unwrap().into()
}
//. MutableBytes.reverseInPlace: put the bytes in the opposite order; returns these `MutableBytes`
pub fn mb_reverse_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let m = target_mb!(vm, args);
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.data.borrow_mut().reverse();
    args.target.clone().unwrap().into()
}
pub fn bytes_hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let h = target_bytes(args).and_then(|b| b.hash()).unwrap_or(0);
    Value::Int((h & 0xFFFF_FFFF) as i64).into()
}

// ---- Buffer ----

impl Buffer {
    pub fn size(&self) -> usize {
        self.data.borrow().len() - *self.read.borrow()
    }
    pub fn did_read(&self, n: usize) {
        *self.read.borrow_mut() += n;
    }
    /// writing drops what was read (it can no longer be rewound)
    pub fn write(&self, b: &[u8]) {
        self.compact();
        self.data.borrow_mut().extend_from_slice(b);
    }
    pub fn compact(&self) {
        let r = std::mem::take(&mut *self.read.borrow_mut());
        self.data.borrow_mut().drain(..r);
    }
    /// take at most max bytes from the front
    pub fn take(&self, max: usize) -> Vec<u8> {
        let n = max.min(self.size());
        let r = *self.read.borrow();
        let b = self.data.borrow()[r..r + n].to_vec();
        self.did_read(n);
        b
    }
}

pub fn buffer_value(b: Buffer) -> Value {
    Value::Opaque(crate::heap::gc_opaque(b))
}

fn target(vm: &mut Vm, args: &Args) -> Result<Gc<Buffer>, Flow> {
    match args.target.as_ref() {
        Some(Value::Opaque(o)) => downcast_opaque::<Buffer>(o).ok_or_else(|| vm.fail("expected a Buffer")),
        _ => Err(vm.fail("expected a Buffer")),
    }
}
macro_rules! buf {
    ($vm:expr, $args:expr) => {
        match target($vm, $args) {
            Ok(b) => b,
            Err(f) => return f,
        }
    };
}

fn int_or(v: Option<&Value>, d: i64) -> i64 {
    match v {
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Dec(_))) => number::to_i64(v),
        _ => d,
    }
}

/// like at_offset, but 0 for null or missing, and clamped (at_offset_min); None for no number
fn offset_min(v: Option<&Value>, size: usize) -> Option<usize> {
    let size = size as i64;
    let at = match v {
        None | Some(Value::Null) => return Some(0),
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Dec(_))) => number::to_i64(v),
        _ => return None,
    };
    let at = if at < 0 { size + at + 1 } else { at };
    Some(if at <= 0 { 0 } else if at > size { size as usize } else { (at - 1) as usize })
}
/// like at_offset, but size for null or missing, and clamped (at_offset_max)
fn offset_max(v: Option<&Value>, size: usize) -> Option<usize> {
    let size = size as i64;
    let at = match v {
        None | Some(Value::Null) => return Some(size as usize),
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Dec(_))) => number::to_i64(v),
        _ => return None,
    };
    let at = if at < 0 { size + at + 1 } else { at };
    Some(if at <= 0 { 0 } else if at > size { size as usize } else { at as usize })
}

//. Buffer.new(*values): a new buffer holding the bytes of the values, as `write` takes them
pub fn buffer_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut out = vec![];
    for v in args.positional() {
        if let Err(e) = write_object(&mut out, &v) {
            return vm.fail(e);
        }
    }
    buffer_value(Buffer::from_bytes(out)).into()
}
//. Buffer.compact: forget the bytes already read, to free their memory; `rewind` cannot bring them back
pub fn compact(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    b.compact();
    args.target.clone().unwrap().into()
}
//. Buffer.clear: remove all bytes, read or not
pub fn clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    b.data.borrow_mut().clear();
    *b.read.borrow_mut() = 0;
    args.target.clone().unwrap().into()
}
//. Buffer.rewind: make the bytes already read available again; not possible after a `write`
pub fn rewind(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    *b.read.borrow_mut() = 0;
    args.target.clone().unwrap().into()
}
//. Buffer.read(max): remove at most `max` bytes from the front and return them as `Bytes`; without `max` all of them
pub fn read(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    let max = b.size() as i64;
    let len = int_or(args.get(0), max).clamp(0, max);
    bytes_value(b.take(len as usize)).into()
}
//. Buffer.readString(max): like `read`, but returns a string, reading the bytes as utf8
//. a character cut short at the end stays in the buffer; any other invalid bytes become U+FFFD
/// readString(len): bytes that are no valid utf8 become U+FFFD; a character cut short at the end
/// stays unread, the rest of it may come later
pub fn read_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    let max = b.size() as i64;
    let len = int_or(args.get(0), max).clamp(0, max) as usize;
    let r = *b.read.borrow();
    let bytes = b.data.borrow()[r..r + len].to_vec();
    let mut keep = bytes.len();
    // a character cut short at the end: an incomplete but so far valid sequence
    if let Err(e) = std::str::from_utf8(&bytes) {
        if e.error_len().is_none() {
            keep = e.valid_up_to();
            let tail = &bytes[keep..];
            if tail.is_empty() {
                keep = bytes.len();
            }
        }
    }
    let s = String::from_utf8_lossy(&bytes[..keep]).into_owned();
    b.did_read(keep);
    Value::string(s).into()
}
//. Buffer.readByte: remove the first byte and return it as a number, or null if the buffer is empty
pub fn read_byte(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    if b.size() == 0 {
        return Value::Null.into();
    }
    Value::Int(b.take(1)[0] as i64).into()
}
//. Buffer.write(*values): add the bytes of the values at the end; returns how many bytes that were
//. [values] numbers from 0 to 255, strings (as utf8), `Bytes`, buffers (which are read), or lists of those
pub fn write(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    let mut out = vec![];
    for v in args.positional() {
        // a Buffer writing itself would read and write at once
        if let Value::Opaque(o) = &v {
            if let Some(from) = downcast_opaque::<Buffer>(o) {
                if Gc::ptr_eq(&from, &b) {
                    return vm.fail("cannot write a Buffer to itself");
                }
            }
        }
        if let Err(e) = write_object(&mut out, &v) {
            b.write(&out);
            return vm.fail(e);
        }
    }
    b.write(&out);
    Value::Int(out.len() as i64).into()
}
//. Buffer.find(bytes, from=1, upto): the index where `bytes` first occurs in what is not read yet, or null
//. [bytes] a byte, string or `Bytes` to look for
//. [from] [upto] the index to start and stop looking at
pub fn find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    let size = b.size();
    let Some(what) = args.get(0).cloned() else { return vm.fail("expected a String or Number") };
    let mut at = 1;
    let afrom = args.named("from").cloned().or_else(|| {
        at += 1;
        args.get(1).cloned()
    });
    let Some(from) = offset_min(afrom.as_ref(), size) else {
        return vm.fail(format!("from must be Number, not: {}", print::tl_str(afrom.as_ref().unwrap())));
    };
    let aupto = args.named("upto").cloned().or_else(|| args.get(at).cloned());
    let Some(upto) = offset_max(aupto.as_ref(), size) else {
        return vm.fail(format!("upto must be Number, not: {}", print::tl_str(aupto.as_ref().unwrap())));
    };
    if from >= upto {
        return Value::Null.into();
    }
    let data = b.bytes();
    let hay = &data[from..upto];
    let needle: Vec<u8> = match &what {
        Value::Str(s) => s.as_str().as_bytes().to_vec(),
        Value::Opaque(o) if downcast_opaque::<Bytes>(o).is_some() => downcast_opaque::<Bytes>(o).unwrap().0.to_vec(),
        Value::Opaque(o) if downcast_opaque::<Buffer>(o).is_some() => downcast_opaque::<Buffer>(o).unwrap().bytes(),
        Value::Int(_) | Value::Float(_) | Value::Dec(_) => vec![(number::to_i64(&what) & 0xFF) as u8],
        _ => return vm.fail("expected a String or Number"),
    };
    if needle.is_empty() {
        return Value::Int(from as i64 + 1).into();
    }
    match hay.windows(needle.len()).position(|w| w == needle.as_slice()) {
        Some(i) => Value::Int((from + i + 1) as i64).into(),
        None => Value::Null.into(),
    }
}
//. Buffer.startsWith(bytes): true if what is not read yet begins with `bytes`: a byte, string or `Bytes`
pub fn starts_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    let Some(Value::Str(start)) = args.get(0) else { return vm.fail("arg must be a String") };
    let size = b.size();
    let from = match args.get(1) {
        None | Some(Value::Null) => 0,
        v => match super::kinds::at_offset(v, size) {
            Some(at) => at,
            None => return Value::Bool(false).into(),
        },
    };
    let s = start.as_str().as_bytes();
    let data = b.bytes();
    Value::Bool(size - from >= s.len() && &data[from..from + s.len()] == s).into()
}
//. Bytes.toString: the bytes written as code, like `Bytes(0x01, "text")`; use `String(bytes)` to read them as text
pub fn bytes_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = target_data!(vm, args);
    Value::string(bytes_code(&d)).into()
}

impl crate::heap::Trace for Bytes {
    const MAY_CYCLE: bool = false;
}
impl crate::heap::Trace for MutableBytes {
    const MAY_CYCLE: bool = false;
}
