// Buffer (buffer.c of the C VM) and a first Bytes (bin.c): immutable bytes compared by value.

use std::any::Any;
use std::cmp::Ordering;

use crate::args::Args;
use crate::heap::{gc, Gc};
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
    Value::Opaque(gc(Bytes(b.into_boxed_slice())))
}

pub fn bytes_of(v: &Value) -> Option<Gc<Bytes>> {
    match v {
        Value::Opaque(o) => downcast_opaque::<Bytes>(o),
        _ => None,
    }
}

/// Bytes as code: `Bytes(0x01, "text")`, printable runs as text
pub fn bytes_code(b: &[u8]) -> String {
    let mut parts: Vec<String> = vec![];
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && (0x20..0x7f).contains(&b[i]) {
            i += 1;
        }
        if i > start {
            let s = std::str::from_utf8(&b[start..i]).unwrap();
            parts.push(format!("\"{}\"", print::escape(s, false)));
            continue;
        }
        parts.push(format!("0x{:02X}", b[i]));
        i += 1;
    }
    format!("Bytes({})", parts.join(", "))
}

/// the bytes of a value as buffer_write_object writes them: a byte, Bytes, a String (utf8), a
/// Buffer (read), null (nothing), or Lists of these
pub fn write_object(out: &mut Vec<u8>, v: &Value) -> Result<(), String> {
    match v {
        Value::Null => {}
        Value::Int(_) | Value::Float(_) | Value::Dec(_) | Value::Big(_) => {
            let n = number::to_i64(v);
            let whole = !matches!(v, Value::Float(f) if f.fract() != 0.0) && !matches!(v, Value::Big(_));
            if !whole || !(0..=255).contains(&n) {
                return Err(format!("a byte is a whole number from 0 to 255, not {}", crate::preview::preview(v)));
            }
            out.push(n as u8);
        }
        Value::Str(s) => out.extend_from_slice(s.as_str().as_bytes()),
        Value::List(l) => {
            for v in &l.items {
                write_object(out, v)?;
            }
        }
        Value::MList(l) => {
            for v in l.items.borrow().iter() {
                write_object(out, v)?;
            }
        }
        Value::Opaque(o) => {
            if let Some(b) = downcast_opaque::<Bytes>(o) {
                out.extend_from_slice(&b.0);
            } else if let Some(from) = downcast_opaque::<Buffer>(o) {
                out.extend_from_slice(&from.bytes());
                from.did_read(from.size());
            } else {
                return Err(format!("cannot write {} to a Buffer", crate::preview::preview(v)));
            }
        }
        v => return Err(format!("cannot write {} to a Buffer", crate::preview::preview(v))),
    }
    Ok(())
}

/// Bytes(*values)
pub fn bytes_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut out = vec![];
    for v in args.positional() {
        if let Err(e) = write_object(&mut out, &v) {
            return vm.fail(e);
        }
    }
    bytes_value(out).into()
}
fn target_bytes(args: &Args) -> Option<Gc<Bytes>> {
    args.target.as_ref().and_then(bytes_of)
}
pub fn bytes_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_bytes(args).map_or(0, |b| b.0.len()) as i64).into()
}
pub fn bytes_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(b) = target_bytes(args) else { return Value::undef().into() };
    match super::kinds::at_offset(args.get(0), b.0.len()) {
        Some(at) => Value::Int(b.0[at] as i64).into(),
        None => args.get(1).cloned().unwrap_or_else(Value::undef).into(),
    }
}
pub fn bytes_to_list(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let items = target_bytes(args).map(|b| b.0.iter().map(|x| Value::Int(*x as i64)).collect()).unwrap_or_default();
    Value::list(items).into()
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
    pub fn write(&self, b: &[u8]) {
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
    Value::Opaque(gc(b))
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

/// Buffer.new(*values)
pub fn buffer_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut out = vec![];
    for v in args.positional() {
        if let Err(e) = write_object(&mut out, &v) {
            return vm.fail(e);
        }
    }
    buffer_value(Buffer::from_bytes(out)).into()
}
pub fn compact(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    b.compact();
    args.target.clone().unwrap().into()
}
pub fn clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    b.data.borrow_mut().clear();
    *b.read.borrow_mut() = 0;
    args.target.clone().unwrap().into()
}
pub fn rewind(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    *b.read.borrow_mut() = 0;
    args.target.clone().unwrap().into()
}
pub fn read(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    let max = b.size() as i64;
    let len = int_or(args.get(0), max).clamp(0, max);
    bytes_value(b.take(len as usize)).into()
}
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
pub fn read_byte(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = buf!(vm, args);
    if b.size() == 0 {
        return Value::Null.into();
    }
    Value::Int(b.take(1)[0] as i64).into()
}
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
pub fn bytes_to_string(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(target_bytes(args).map(|b| bytes_code(&b.0)).unwrap_or_default()).into()
}
