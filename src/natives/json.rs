// Reading and writing plain json at once. Both leave what is not plain to what they stand in front of:
// the parser of tools/parser/json.tlg (which takes more than json, and has the errors), and
// modules/json.tl (values that are locked, circular, or have a toString of their own).

use crate::args::Args;
use crate::collections::Object;
use crate::heap::Gc;
use crate::number;
use crate::print;
use crate::value::{Str, Value};
use crate::vm::{Flow, Vm};

/// lists and objects deeper than this are rejected
const MAX_DEPTH: usize = 500;

pub enum Read {
    Ok(Value),
    Fallback,
    Err(&'static str),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    err: Option<&'static str>,
}

impl Reader<'_> {
    fn peek(&self) -> u8 {
        self.text.as_bytes().get(self.at).copied().unwrap_or(0)
    }
    fn space(&mut self) {
        while matches!(self.peek(), b' ' | b'\t' | b'\r' | b'\n') {
            self.at += 1;
        }
    }
    fn word(&mut self, word: &str, value: Value) -> Option<Value> {
        self.text.as_bytes()[self.at..].starts_with(word.as_bytes()).then(|| {
            self.at += word.len();
            value
        })
    }
    fn digits(&mut self) -> Option<()> {
        let from = self.at;
        while self.peek().is_ascii_digit() {
            self.at += 1;
        }
        (self.at > from).then_some(())
    }
    fn number(&mut self) -> Option<Value> {
        let from = self.at;
        let neg = self.peek() == b'-';
        if neg {
            self.at += 1;
        }
        let dstart = self.at;
        self.digits()?;
        if !matches!(self.peek(), b'.' | b'e' | b'E' | b'_') {
            if let Ok(i) = self.text[from..self.at].parse::<i64>() {
                return Some(Value::Int(i));
            }
            let raw = &self.text.as_bytes()[dstart..self.at];
            let trimmed = match raw.iter().position(|&b| b != b'0') {
                Some(i) => &raw[i..],
                None => return Some(Value::Int(0)),
            };
            // ~301,030 decimal digits ≈ MAX_BIG_BITS (1,000,000 bits)
            if trimmed.len() > 301_030 {
                self.err = Some("parse error: number is too large");
                return None;
            }
            let mut n = number::parse_big_radix(trimmed, 10)?;
            if n.bits() > number::MAX_BIG_BITS {
                self.err = Some("parse error: number is too large");
                return None;
            }
            if neg {
                n = -n;
            }
            return Some(number::int_from_big(n));
        }
        if self.peek() != b'.' {
            return None;
        }
        self.at += 1;
        self.digits()?;
        if matches!(self.peek(), b'e' | b'E' | b'_') {
            return None;
        }
        number::parse_decimal(&self.text[from..self.at])
    }
    fn string(&mut self) -> Option<Str> {
        self.at += 1;
        let from = self.at;
        // up to the first escape it is a part of the text
        let mut done = from;
        let mut res = String::new();
        loop {
            match self.text.as_bytes().get(self.at)? {
                b'"' => break,
                b'\\' => {
                    res.push_str(&self.text[done..self.at]);
                    let c = match self.text.as_bytes().get(self.at + 1)? {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let hex = self.text.get(self.at + 2..self.at + 6)?;
                            if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                                return None;
                            }
                            self.at += 4;
                            // half of a pair is no character
                            char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
                        }
                        _ => return None,
                    };
                    res.push(c);
                    self.at += 2;
                    done = self.at;
                }
                _ => self.at += 1,
            }
        }
        let last = &self.text[done..self.at];
        self.at += 1;
        if done == from {
            return Some(Str::new(last));
        }
        res.push_str(last);
        Some(Str::from_string(res))
    }
    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            self.err = Some("parse error: less nesting, this is too deep");
            return None;
        }
        self.space();
        match self.peek() {
            b'"' => self.string().map(Value::Str),
            b'-' | b'0'..=b'9' => self.number(),
            b'n' => self.word("null", Value::Null),
            b't' => self.word("true", Value::Bool(true)),
            b'f' => self.word("false", Value::Bool(false)),
            b'[' => {
                let mut items = vec![];
                self.parts(b']', |r| {
                    items.push(r.value(depth + 1)?);
                    Some(())
                })?;
                Some(Value::list(items))
            }
            b'{' => {
                let mut pairs = vec![];
                self.parts(b'}', |r| {
                    if r.peek() != b'"' {
                        return None;
                    }
                    let key = r.string()?.intern();
                    r.space();
                    if r.peek() != b':' {
                        return None;
                    }
                    r.at += 1;
                    pairs.push((key, r.value(depth + 1)?));
                    Some(())
                })?;
                Some(Value::Object(Object::from_pairs(pairs)))
            }
            _ => None,
        }
    }
    /// what is between the brackets of a list or object, with a `,` between each
    fn parts(&mut self, end: u8, mut part: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        self.at += 1;
        self.space();
        if self.peek() == end {
            self.at += 1;
            return Some(());
        }
        loop {
            self.space();
            part(self)?;
            self.space();
            let c = self.peek();
            self.at += 1;
            if c == end {
                return Some(());
            }
            if c != b',' {
                return None;
            }
        }
    }
}

/// the value of a plain json text; Fallback for anything else, Err for hard limits (depth/size)
pub fn read(text: &str) -> Read {
    // a zero byte is the end for the parser
    if text.as_bytes().contains(&0) {
        return Read::Fallback;
    }
    let mut r = Reader { text, at: 0, err: None };
    match r.value(0) {
        Some(v) => {
            r.space();
            if r.at == text.len() { Read::Ok(v) } else { Read::Fallback }
        }
        None => match r.err {
            Some(e) => Read::Err(e),
            None => Read::Fallback,
        },
    }
}

/// _json_number(text): the number a text holds, else null
pub fn json_number(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    let v = v.as_str().and_then(|s| match read(s.as_str()) {
        Read::Ok(v) => Some(v),
        Read::Err(_) => None,
        Read::Fallback => crate::parser::parse_json(s.as_str()).ok(),
    });
    v.filter(|v| v.is_number()).unwrap_or(Value::Null).into()
}

fn write_text(out: &mut String, text: &str) {
    out.push('"');
    if text.bytes().any(|c| c < 32 || matches!(c, b'"' | b'\\' | 127)) {
        out.push_str(&print::escape(text, true));
    } else {
        out.push_str(text);
    }
    out.push('"');
}

fn write_entries<'a>(out: &mut String, entries: impl Iterator<Item = (&'a Value, Option<&'a Value>)>, depth: usize, left: &mut usize) -> bool {
    out.push('{');
    for (i, (k, v)) in entries.enumerate() {
        if i > 0 {
            out.push(',');
        }
        match k {
            Value::Str(s) => write_text(out, s.as_str()),
            k if super::boot::is_plain(k) => write_text(out, &print::tl_str(k)),
            _ => return false,
        }
        out.push(':');
        // the elements of a set are true
        if !write(out, v.unwrap_or(&Value::Bool(true)), depth, left) {
            return false;
        }
    }
    out.push('}');
    true
}

/// write v as json; false when something in it is not plain, or there are more than left elements in it
fn write(out: &mut String, v: &Value, depth: usize, left: &mut usize) -> bool {
    if depth > MAX_DEPTH || *left == 0 || out.len() > super::strings::MOST_TEXT {
        return false;
    }
    *left -= 1;
    match v {
        Value::Null | Value::Undef(_) => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Str(s) => write_text(out, s.as_str()),
        v if v.is_number() => out.push_str(&print::tl_str(v)),
        Value::List(l) => {
            out.push('[');
            for (i, v) in l.items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !write(out, v, depth + 1, left) {
                    return false;
                }
            }
            out.push(']');
        }
        Value::Object(o) => {
            out.push('{');
            for (i, k) in o.keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_text(out, k.as_str());
                out.push(':');
                if !write(out, &o.vals.borrow()[i], depth + 1, left) {
                    return false;
                }
            }
            out.push('}');
        }
        Value::Map(m) => return write_entries(out, m.table.iter().map(|(k, v)| (k, Some(v))), depth + 1, left),
        Value::Set(s) => return write_entries(out, s.table.iter().map(|(k, _)| (k, None)), depth + 1, left),
        _ => return false,
    }
    true
}

/// _json_text(value, most=100_000): a plain value as json; null for any other, or one that is too large to
/// do at once
pub fn json_text(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut out = String::new();
    match write(&mut out, &args.arg(0), 0, &mut super::iterate::budget(args, 1)) {
        true => Value::string(out).into(),
        false => Value::Null.into(),
    }
}
