// The String methods not in kinds.rs. Positions count characters (code
// points), from 1.

use crate::args::Args;
use crate::heap::Gc;
use crate::number;
use crate::ops::value_hash;
use crate::print;
use crate::value::{Str, Value};
use crate::vm::{Flow, Vm};

fn target(args: &Args) -> Str {
    match &args.target {
        Some(Value::Str(s)) => s.clone(),
        _ => Str::empty(),
    }
}

fn num_of(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Float(_) | Value::Dec(_) => Some(number::to_i64(v)),
        _ => None,
    }
}

/// at_offset_min: a start position, 0 based; 0 for none
fn offset_min(v: Option<&Value>, size: i64) -> Option<i64> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Some(0) };
    let mut at = num_of(v)?;
    if at < 0 {
        at = size + at + 1;
    }
    Some(if at <= 0 { 0 } else if at > size { size } else { at - 1 })
}

/// at_offset_max: an end position (exclusive), 0 based; size for none
fn offset_max(v: Option<&Value>, size: i64) -> Option<i64> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Some(size) };
    let mut at = num_of(v)?;
    if at < 0 {
        at = size + at + 1;
    }
    Some(if at <= 0 { 0 } else if at > size { size } else { at })
}

pub fn to_sym(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Str(target(args).intern()).into()
}
pub fn is_interned(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(target(args).is_sym()).into()
}
pub fn intern(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target(args);
    if s.byte_len() > 512 {
        return vm.fail("can only intern strings < 512 bytes");
    }
    Value::Str(s.intern()).into()
}
//. String.byteSize: the number of bytes of the #String in utf8, at least its size: `"€".byteSize == 3`
pub fn byte_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target(args).byte_len() as i64).into()
}
//. String.hash: return the hashcode for this #String
pub fn hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int((value_hash(&Value::Str(target(args))) & 0xFFFF_FFFF) as i64).into()
}

//. String.find(s): find #s in #String, returns the position or #null if nothing was found
//. [from] start searching from this position
//. [upto] stop searching when reaching this position
//. [backward] if backward is true, search from the end of the #String
//. when #s is a #String find will return the first occurance of that string
//. when #s is a #Number it finds that code point: `"hello".find(111) == 5`
//. > "hello world".find('o') == 5
//. > "hello world".find("o", backward=true) == 8
/// find(what, from, upto, backward=false): the position of a String or a code point, or null.
/// Searches the bytes (utf8 is self-synchronizing: a match of valid text starts and ends on
/// characters), and turns positions into bytes and back through the string's index (Str::index)
pub fn find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target(args);
    let backward = args.named("backward").map(|b| b.truthy()).unwrap_or(false);
    let size = s.len() as i64;
    let mut at = 1;
    let afrom = args.named("from").cloned().or_else(|| {
        at += 1;
        args.get(1).cloned()
    });
    let aupto = args.named("upto").cloned().or_else(|| args.get(at).cloned());
    let (from, upto) = if backward {
        (offset_max(afrom.as_ref(), size), offset_min(aupto.as_ref(), size))
    } else {
        (offset_min(afrom.as_ref(), size), offset_max(aupto.as_ref(), size))
    };
    let Some(from) = from else {
        return vm.fail(format!("from must be Number, not: {}", print::tl_str(afrom.as_ref().unwrap())));
    };
    let Some(upto) = upto else {
        return vm.fail(format!("upto must be Number, not: {}", print::tl_str(aupto.as_ref().unwrap())));
    };
    let what = args.arg(0);
    let mut buf = [0u8; 4];
    let needle: &str = match &what {
        Value::Str(f) => f.as_str(),
        v => match num_of(v).and_then(|c| u32::try_from(c).ok()).and_then(char::from_u32) {
            Some(c) => c.encode_utf8(&mut buf),
            None if num_of(v).is_some() => return Value::Null.into(),
            None => return vm.fail("expected a String or a Number (a code point)"),
        },
    };
    let n = needle.chars().count() as i64;
    let text = s.as_str();
    if backward {
        // the last match that starts before from, not before upto
        if n == 0 {
            return if from - 1 >= upto { Value::Int(from).into() } else { Value::Null.into() };
        }
        if from - 1 < upto {
            return Value::Null.into();
        }
        let lo = s.byte_offset(upto as usize);
        let hi = s.byte_offset((from - 1 + n).min(size) as usize);
        return match text[lo..hi].rfind(needle) {
            Some(i) => Value::Int(s.char_at_byte(lo + i) as i64 + 1).into(),
            None => Value::Null.into(),
        };
    }
    if n == 0 {
        return Value::Int(from + 1).into();
    }
    if from + n > upto {
        return Value::Null.into();
    }
    let lo = s.byte_offset(from as usize);
    let hi = s.byte_offset(upto as usize);
    match text[lo..hi].find(needle) {
        Some(i) => Value::Int(s.char_at_byte(lo + i) as i64 + 1).into(),
        None => Value::Null.into(),
    }
}

//. String.escape: return a #String that has all special characters escaped by a '\'
pub fn escape(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target(args);
    let cstr = args.get(0).map(|v| v.truthy()).unwrap_or(false);
    Value::string(print::escape(s.as_str(), cstr)).into()
}

pub fn reverse(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(target(args).as_str().chars().rev().collect::<String>()).into()
}

/// upper and lower map one character to one ("ß".upper == "ß")
fn map_chars(s: &str, upper: bool) -> String {
    s.chars()
        .map(|c| {
            let m: Vec<char> = if upper { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
            if m.len() == 1 {
                m[0]
            } else {
                c
            }
        })
        .collect()
}
//. String.upper: the #String in upper case: `"straße".upper == "STRAßE"`; one character becomes one
//. character (unicode's simple case mapping, so ß stays ß)
pub fn upper(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(map_chars(target(args).as_str(), true)).into()
}
//. String.lower: the #String in lower case: `"ÉCOLE".lower == "école"`; one character becomes one
//. character (unicode's simple case mapping)
pub fn lower(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(map_chars(target(args).as_str(), false)).into()
}

/// the operator method: a String and anything as its text
pub fn add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let l = args.get_named(&vm.syms.lhs).cloned().or_else(|| args.target.clone()).unwrap_or(Value::Null);
    let r = args.get_named(&vm.syms.rhs).cloned().or_else(|| args.get(0).cloned()).unwrap_or(Value::Null);
    let mut s = print::text_of(&l).as_str().to_string();
    s.push_str(print::text_of(&r).as_str());
    Value::string(s).into()
}

pub fn mul(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target(args);
    let Some(times) = args.get(0).and_then(num_of) else { return Value::undef().into() };
    if times < 0 {
        return vm.fail("String.* requires a positive number");
    }
    if s.byte_len() > 0 && times > (1024 * 1024 * 1024) / s.byte_len() as i64 {
        return vm.fail("String.* result too large");
    }
    Value::string(s.as_str().repeat(times as usize)).into()
}

/// String.cat(values*): the values as text, together
pub fn cat(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut s = String::new();
    for v in args.positional() {
        s.push_str(print::text_of(&v).as_str());
    }
    Value::string(s).into()
}

//. String.bytes: the utf8 bytes of the #String, as #Bytes: `"€".bytes == Bytes(0xE2, 0x82, 0xAC)`
/// String.bytes: the utf8 of the text as Bytes
pub fn to_bytes(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = match &args.target {
        Some(Value::Str(s)) => s.as_str().as_bytes().to_vec(),
        _ => vec![],
    };
    super::buffers::bytes_value(b).into()
}
