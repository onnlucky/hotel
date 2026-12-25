// The String methods not in kinds.rs. Positions count characters (code
// points), from 1.

use crate::args::Args;
use crate::heap::Gc;
use crate::number;
use crate::ops::value_hash;
use crate::print;
use crate::value::{Str, Value};
use crate::vm::{Flow, Step, Vm};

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
//. String.byteSize: how many bytes the string is in utf8
//. > "€".size == 1 and "€".byteSize == 3
pub fn byte_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target(args).byte_len() as i64).into()
}
//. String.hash: a number made from the text, the same for equal strings
pub fn hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int((value_hash(&Value::Str(target(args))) & 0xFFFF_FFFF) as i64).into()
}

//. String.find(text, from=1, upto, backward=false): the index where `text` first occurs, or null
//. [text] a string, or the number (unicode code point) of a character
//. [from] [upto] the index to start and stop looking at
//. [backward] true to look from the end, for where it occurs last
//. > "hello world".find("o") == 5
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
            return if from > upto { Value::Int(from).into() } else { Value::Null.into() };
        }
        if from <= upto {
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

//. String.escape: the string as it is written in code, with a `\` before quotes, and `\n` for a new line
pub fn escape(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target(args);
    let cstr = args.get(0).map(|v| v.truthy()).unwrap_or(false);
    Value::string(print::escape(s.as_str(), cstr)).into()
}

//. String.reverse: a string with the characters in the opposite order
pub fn reverse(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(target(args).as_str().chars().rev().collect::<String>()).into()
}

/// the most bytes a String is made of at once by times and join
const MAX_BYTES: usize = 1 << 30;

//. String.times(n): a string that repeats this one `n` times
//. > "ab".times(3) == "ababab"
pub fn times(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target(args);
    let n = match args.get(0) {
        Some(Value::Int(n)) => (*n).max(0) as usize,
        _ => return vm.fail("times: expected a whole number"),
    };
    if s.as_str().len().checked_mul(n).is_none_or(|size| size > MAX_BYTES) {
        return vm.fail("times: the string would be larger than 1 GB");
    }
    Value::string(s.as_str().repeat(n)).into()
}

/// _join_text(elements, separator): the elements as text with the separator between them, or null when
/// one of them needs hotel's toString
pub fn join_text(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let items = match args.get(0) {
        Some(v) => super::iterate::elements(vm, v),
        None => vec![],
    };
    let Some(Value::Str(sep)) = args.get(1) else { return vm.fail("join: expected a String") };
    join_items(vm, &items, sep.as_str()).unwrap_or(Value::Null.into())
}
/// the texts of items with sep between them; None when one has a toString in hotel
fn join_items(vm: &mut Vm, items: &[Value], sep: &str) -> Option<Flow> {
    if !items.iter().all(super::boot::is_plain) {
        return None;
    }
    let mut res = String::new();
    for (i, v) in items.iter().enumerate() {
        if i > 0 {
            res.push_str(sep);
        }
        match v {
            Value::Str(s) => res.push_str(s.as_str()),
            v => res.push_str(&print::tl_str(v)),
        }
        if res.len() > MAX_BYTES {
            return Some(vm.fail("join: the string would be larger than 1 GB"));
        }
    }
    Some(Value::string(res).into())
}
//. List.join(separator=""): all elements as text in one string, with `separator` between them
//. > ["hello", "world"].join(" ") == "hello world"
pub fn join(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = super::iterate::refused(vm, args, &["sep"]) {
        return error;
    }
    let items = args.target.as_ref().map(|v| super::iterate::elements(vm, v)).unwrap_or_default();
    let sep = match args.get(0).or_else(|| args.named("sep")) {
        Some(Value::Str(s)) => s.as_str(),
        None | Some(Value::Null) => "",
        _ => return super::iterate::hotel(vm, args, "_join_any"),
    };
    join_items(vm, &items, sep).unwrap_or_else(|| super::iterate::hotel(vm, args, "_join_any"))
}

//. String.split(on=" ", trim=false, keepempty=true, limit): a list of the parts between each `on`
//. [on] a string or `Regex`; "" gives all characters
//. [trim] true to remove the spaces around each part, or a string of the characters to remove
//. [keepempty] false to leave out empty parts
//. [limit] make at most this many parts; the last one has the rest of the string
//. > "a, b,, c".split(",", trim=true, keepempty=false) == ["a", "b", "c"]
//. > "a=b=c".split("=", limit=2) == ["a", "b=c"]
pub fn split(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = super::iterate::refused(vm, args, &["on"]) {
        return error;
    }
    let on = args.get(0).or_else(|| args.named("on"));
    let on = match on {
        Some(Value::Str(s)) => s.as_str(),
        None | Some(Value::Null) => " ",
        _ => return super::iterate::hotel(vm, args, "_split_any"),
    };
    let trim = match args.named("trim") {
        Some(Value::Str(s)) => Some(Some(s.as_str())),
        Some(Value::Bool(true)) => Some(None),
        None | Some(Value::Null | Value::Undef(_) | Value::Bool(false)) => None,
        _ => return super::iterate::hotel(vm, args, "_split_any"),
    };
    let limit = match args.named("limit") {
        Some(Value::Int(n)) => *n,
        None | Some(Value::Null | Value::Undef(_)) => i64::MAX,
        _ => return super::iterate::hotel(vm, args, "_split_any"),
    };
    let empty = args.named("keepempty").is_none_or(|v| v.truthy());
    let s = target(args);
    let text = s.as_str();
    let mut res: Vec<Value> = vec![];
    let add = |res: &mut Vec<Value>, part: &str| {
        let part = match trim {
            Some(chars) => super::kinds::trimmed(part, chars),
            None => part,
        };
        if empty || !part.is_empty() {
            let mut chars = part.chars();
            res.push(Value::Str(match (chars.next(), chars.next()) {
                (Some(c), None) => Str::of_char(c),
                _ => Str::new(part),
            }));
        }
    };
    if on.is_empty() {
        for (at, c) in text.char_indices() {
            if res.len() as i64 >= limit.saturating_sub(1) {
                add(&mut res, &text[at..]);
                break;
            }
            add(&mut res, &text[at..at + c.len_utf8()]);
        }
        return Value::list(res).into();
    }
    let mut rest = text;
    while let Some(at) = rest.find(on) {
        add(&mut res, &rest[..at]);
        rest = &rest[at + on.len()..];
        if res.len() as i64 >= limit.saturating_sub(1) {
            break;
        }
    }
    add(&mut res, rest);
    Value::list(res).into()
}

//. String.replace(from, to): a new string with every `from` replaced by the string `to`
//. [from] a string or `Regex`
//. > "a-b-c".replace("-", "+") == "a+b+c"
//. > "a1b22".replace(Regex("[0-9]+"), "#") == "a#b#"
pub fn replace(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = super::iterate::refused(vm, args, &["from", "to"]) {
        return error;
    }
    if let (Some(Value::Str(from)), Some(Value::Str(to)), None) = (args.get(0), args.get(1), &args.names) {
        let s = target(args);
        let (from, to) = (from.as_str(), to.as_str());
        let found = if from.is_empty() { 0 } else { s.as_str().matches(from).count() };
        if found == 0 {
            return Value::Str(s).into();
        }
        if s.byte_len().saturating_add(found.saturating_mul(to.len())) <= MAX_BYTES {
            return Value::string(s.as_str().replace(from, to)).into();
        }
    }
    super::iterate::hotel(vm, args, "_replace_any")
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
//. String.upper: the string in upper case; `ß` stays as it is, as it has no single capital
pub fn upper(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(map_chars(target(args).as_str(), true)).into()
}
//. String.lower: the string in lower case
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

//. String.toBytes: the bytes of the string in utf8, as `Bytes`
//. > "€".toBytes == Bytes(0xE2, 0x82, 0xAC)
//
//. String.bytes: the same as `toBytes`
pub fn to_bytes(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let b = match &args.target {
        Some(Value::Str(s)) => s.as_str().as_bytes().to_vec(),
        _ => vec![],
    };
    super::buffers::bytes_value(b).into()
}

/// what is between `begin` and `end`, with ", " between the parts
fn write_parts<T>(out: &mut String, begin: &str, parts: impl Iterator<Item = T>, end: &str, mut write: impl FnMut(&mut String, T) -> bool) -> bool {
    out.push_str(begin);
    for (i, part) in parts.enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if !write(out, part) {
            return false;
        }
    }
    out.push_str(end);
    true
}

/// the most text made of a collection at once, the last element may make it longer
pub const MOST_TEXT: usize = 1 << 20;

/// a value as hotel code, as ValueText writes it, for most values quicker; open: the collections around it.
/// False when something in it is not plain: circular, locked by another task, or with a toString of its own;
/// or when there are more than left elements in it, or too much text
fn write_code(vm: &Vm, out: &mut String, v: &Value, open: &mut Vec<Value>, left: &mut usize) -> bool {
    if *left == 0 || out.len() > MOST_TEXT {
        return false;
    }
    *left -= 1;
    let key = |vm: &Vm, out: &mut String, k: &Value, open: &mut Vec<Value>, left: &mut usize| match key_name(k) {
        Some(name) => {
            out.push_str(name);
            true
        }
        None => write_code(vm, out, k, open, left),
    };
    if write_simple(out, v) {
        return true;
    }
    match v {
        Value::List(_) | Value::MList(_) | Value::Set(_) | Value::MSet(_) | Value::Map(_) | Value::MMap(_) | Value::Object(_) => {
            if locked(vm, v) || open.len() > 200 || open.iter().any(|o| o.same(v)) {
                return false;
            }
            open.push(v.clone());
            let entry = |out: &mut String, (k, v): &(Value, Value), open: &mut Vec<Value>, left: &mut usize| {
                key(vm, out, k, open, left) && {
                    out.push('=');
                    write_code(vm, out, v, open, left)
                }
            };
            let done = match v {
                Value::List(l) => write_parts(out, "[", l.items.iter(), "]", |out, v| write_code(vm, out, v, open, left)),
                Value::MList(l) => write_parts(out, "[", l.items.borrow().iter(), "]", |out, v| write_code(vm, out, v, open, left)),
                Value::Set(s) => write_parts(out, "[|", s.table.entries.iter(), "|]", |out, e| write_code(vm, out, &e.0, open, left)),
                Value::MSet(s) => {
                    write_parts(out, "[|", s.table.borrow().entries.iter(), "|]", |out, e| write_code(vm, out, &e.0, open, left))
                }
                Value::Map(m) if !m.table.is_empty() => {
                    write_parts(out, "[", m.table.entries.iter(), "]", |out, e| entry(out, e, open, left))
                }
                Value::MMap(m) if !m.table.borrow().is_empty() => {
                    write_parts(out, "[", m.table.borrow().entries.iter(), "]", |out, e| entry(out, e, open, left))
                }
                Value::Map(_) | Value::MMap(_) => {
                    out.push_str("[=]");
                    true
                }
                Value::Object(o) => {
                    !has_own_text(o)
                        && write_parts(out, "{", o.pairs().into_iter(), "}", |out, (k, v)| {
                            entry(out, &(Value::Str(k), v), open, left)
                        })
                }
                _ => false,
            };
            open.pop();
            done
        }
        _ => false,
    }
}

/// a key that is written as it is in `[name=1]`
fn key_name(k: &Value) -> Option<&str> {
    match k {
        // `@` can be in a name, but not in one that is written so
        Value::Str(s) if print::is_name(s.as_str()) && !s.as_str().starts_with('$') && !s.as_str().contains('@') => {
            Some(s.as_str())
        }
        _ => None,
    }
}
/// write a value that has no parts, and no toString in hotel
fn write_simple(out: &mut String, v: &Value) -> bool {
    match v {
        Value::Null | Value::Str(_) | Value::Float(_) => out.push_str(&print::repr(v)),
        Value::Bool(_) | Value::Int(_) | Value::Big(_) | Value::Dec(_) => out.push_str(&print::tl_str(v)),
        _ => return false,
    }
    true
}
/// is another task in v, so that this one has to wait (unless it may look at locked values)
fn locked(vm: &Vm, v: &Value) -> bool {
    !vm.task.peeks.get() && crate::task::lock_of(v).is_some_and(|l| !l.is_free() && !l.owned_by(&vm.task))
}
/// may an object have a toString: one with a class, a getter or a toString is asked for its text
fn has_own_text(o: &crate::collections::Object) -> bool {
    o.keys.iter().any(|k| matches!(k.as_str(), "class" | "toString" | "_get"))
}

/// what ValueText still has to write
enum Todo {
    Value(Value),
    Text(&'static str),
    /// the parts of a value from here on, and whether one was written
    Parts(Value, usize, bool),
}

/// writes any value as hotel code, however deep it is nested: with a toString of its own as that gives it
struct ValueText {
    out: String,
    /// the last one is first
    todo: Vec<Todo>,
    /// the addresses of the values that are being written
    open: std::collections::HashSet<usize>,
    /// the value whose toString was called
    asked: Option<Value>,
}

/// how many values it writes before it lets the limits and other tasks have their turn
const PAUSE: usize = 10_000;
/// how many of those count as one call
const PER_CALL: usize = 100;

impl ValueText {
    /// write v, or its start when it has parts; false if its toString is to be called first
    fn start(&mut self, vm: &mut Vm, v: Value) -> bool {
        if write_simple(&mut self.out, &v) {
            return true;
        }
        let address = v.heap_addr().unwrap_or(0);
        let ask = match &v {
            Value::List(_) | Value::MList(_) | Value::Set(_) | Value::MSet(_) | Value::Map(_) | Value::MMap(_) => {
                !self.open.contains(&address) && locked(vm, &v)
            }
            Value::Object(o) => !self.open.contains(&address) && has_own_text(o),
            _ => vm.resolve(&v, &Str::sym("toString")).is_some() || locked(vm, &v),
        };
        if ask {
            self.asked = Some(v);
            return false;
        }
        self.parts(vm, v);
        true
    }
    /// write v, that has no toString of its own
    fn parts(&mut self, vm: &mut Vm, v: Value) {
        let begin = match &v {
            Value::List(_) | Value::MList(_) => "[",
            Value::Set(_) | Value::MSet(_) => "[|",
            Value::Map(m) if m.table.is_empty() => return self.out.push_str("[=]"),
            Value::MMap(m) if m.table.borrow().is_empty() => return self.out.push_str("[=]"),
            Value::Map(_) | Value::MMap(_) => "[",
            Value::Object(_) => "{",
            Value::UObject(_) if vm.resolve(&v, &Str::sym("toString")).is_none() => "",
            v => return self.out.push_str(&print::repr(v)),
        };
        if !self.open.insert(v.heap_addr().unwrap_or(0)) {
            return self.out.push_str("<circular>");
        }
        self.out.push_str(begin);
        if let Value::UObject(o) = &v {
            self.out.push_str(if o.cls.mutable { "*" } else { "" });
            self.out.push_str(o.cls.name.as_str());
            self.out.push('(');
        }
        self.todo.push(Todo::Parts(v, 0, false));
    }
    /// write part at of v, and what is around it
    fn part(&mut self, v: Value, mut at: usize, some: bool) {
        let entry = |e: &(Value, Value)| (Some(e.0.clone()), e.1.clone());
        let part = match &v {
            Value::List(l) => l.items.get(at).map(|v| (None, v.clone())),
            Value::MList(l) => l.items.borrow().get(at).map(|v| (None, v.clone())),
            Value::Set(s) => s.table.entries.get(at).map(|e| (None, e.0.clone())),
            Value::MSet(s) => s.table.borrow().entries.get(at).map(|e| (None, e.0.clone())),
            Value::Map(m) => m.table.entries.get(at).map(entry),
            Value::MMap(m) => m.table.borrow().entries.get(at).map(entry),
            Value::Object(o) => {
                at += o.keys.get(at).is_some_and(|k| k.as_str() == "class") as usize;
                o.keys.get(at).map(|k| (Some(Value::Str(k.clone())), o.value_at(at)))
            }
            Value::UObject(o) => {
                at += o.cls.hidden[at..].iter().take_while(|hidden| **hidden).count();
                o.cls.order.get(at).map(|k| (Some(Value::Str(k.clone())), o.get(at).unwrap_or_else(Value::undef)))
            }
            _ => None,
        };
        let Some((key, value)) = part else {
            self.open.remove(&v.heap_addr().unwrap_or(0));
            return self.out.push_str(match &v {
                Value::Set(_) | Value::MSet(_) => "|]",
                Value::Object(_) => "}",
                Value::UObject(_) => ")",
                _ => "]",
            });
        };
        if some {
            self.out.push_str(", ");
        }
        self.todo.push(Todo::Parts(v, at + 1, true));
        self.todo.push(Todo::Value(value));
        if let Some(key) = key {
            match key_name(&key) {
                Some(name) => {
                    self.out.push_str(name);
                    self.out.push('=');
                }
                None => {
                    self.todo.push(Todo::Text("="));
                    self.todo.push(Todo::Value(key));
                }
            }
        }
    }
}
impl crate::vm::NativeFrame for ValueText {
    fn name(&self) -> &str {
        "toString"
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if let Some(v) = self.asked.take() {
            match value.first() {
                Value::Str(s) => self.out.push_str(s.as_str()),
                _ => self.parts(vm, v),
            }
        }
        // a long text counts too
        let most = self.out.len() + PAUSE * 100;
        for _ in 0..PAUSE {
            if self.out.len() > MAX_BYTES {
                return Step::Throw(vm.error("toString: the string would be larger than 1 GB"));
            }
            match self.todo.pop() {
                None => return Step::Done(Value::string(std::mem::take(&mut self.out))),
                Some(Todo::Text(s)) => self.out.push_str(s),
                Some(Todo::Parts(v, at, some)) => self.part(v, at, some),
                Some(Todo::Value(v)) => {
                    if !self.start(vm, v) {
                        let v = self.asked.clone().unwrap_or(Value::Null);
                        let own = !matches!(v, Value::UObject(_)) || vm.resolve(&v, &Str::sym("toString")).is_some();
                        let f = vm.get_global(if own { "_own_text" } else { "_locked_text" }).unwrap_or(Value::Null);
                        return Step::Call(vm.args_for(f, [v]));
                    }
                }
            }
            if self.out.len() > most {
                break;
            }
        }
        vm.spend((PAUSE / PER_CALL) as i64);
        let f = vm.get_global("identity").unwrap_or(Value::Null);
        Step::Call(vm.args_for(f, [Value::Null]))
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.values(self.todo.iter().filter_map(|todo| match todo {
            Todo::Value(v) | Todo::Parts(v, ..) => Some(v),
            Todo::Text(_) => None,
        }));
        t.values(&self.asked);
    }
}

/// _value_text(value): its text as hotel code, for one that _plain_text does not do
pub fn value_text(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let todo = vec![Todo::Value(args.arg(0))];
    Flow::Push(Box::new(ValueText { out: String::new(), todo, open: Default::default(), asked: None }))
}

/// _plain_text(value, most=100_000): its text as hotel code, or null when hotel has to work it out, as for one
/// that is too large to do at once
pub fn plain_text(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut out = String::new();
    match write_code(vm, &mut out, &args.arg(0), &mut vec![], &mut super::iterate::budget(args, 1)) {
        true => Value::string(out).into(),
        false => Value::Null.into(),
    }
}
