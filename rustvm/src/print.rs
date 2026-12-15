// How the VM writes values itself (tl_str, tl_repr in the C VM); hotel's own toString, written in
// modules/init.tl, takes over for `print` and string interpolation once the boot script runs.

use crate::number;
use crate::value::{Str, Value};

pub fn addr_text(v: &Value) -> String {
    format!("0x{:x}", v.heap_addr().unwrap_or(0))
}

/// the text of a value as its kind writes it (tl_str)
pub fn tl_str(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(true) => "true".into(),
        Value::Bool(false) => "false".into(),
        Value::Undef(_) => "undefined".into(),
        Value::Unknown => "<unknown>".into(),
        Value::Int(_) | Value::Float(_) | Value::Big(_) | Value::Dec(_) => number::to_string(v),
        Value::Str(s) => s.as_str().to_string(),
        Value::Map(m) => format!("<Map@{} {}>", addr_text(v), m.table.len()),
        Value::Object(o) => format!("<Object@{} {}>", addr_text(v), o.len()),
        Value::Args(a) => format!("<Args@{} {} {}>", addr_text(v), a.size(), a.named_size()),
        Value::Closure(c) => {
            format!("<Function@{} {}>", addr_text(v), c.code.name().map(|s| s.as_str()).unwrap_or(""))
        }
        Value::Class(c) => format!("<Class@{} {}>", addr_text(v), c.name),
        Value::UClass(c) => format!("<Class@{} {}{}>", addr_text(v), if c.mutable { "*" } else { "" }, c.name),
        Value::UObject(o) => format!("<{}{}@{}>", if o.cls.mutable { "*" } else { "" }, o.cls.name, addr_text(v)),
        Value::Native(n) => format!("<Native@{} {}>", addr_text(v), n.name),
        Value::Opaque(o) => o.to_text(v),
        _ => format!("<{}@{}>", v.kind_name(), addr_text(v)),
    }
}

/// escape a string, valid in JSON (and in hotel, but for \u00XX); cstr: leave `$` alone
pub fn escape(s: &str, cstr: bool) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '$' if !cstr => out.push_str("\\$"),
            c if (c as u32) < 32 || c as u32 == 127 => out.push_str(&format!("\\u00{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// true if s can be written as a name, like the key of a map literal [name=1]
pub fn is_name(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.bytes().enumerate().all(|(i, c)| {
        c.is_ascii_alphabetic() || c == b'_' || c == b'$' || c == b'@' || (i > 0 && c.is_ascii_digit())
    })
}

/// write a value as data (pprint in vm/serialize.c); print: as repr shows it
pub fn pprint(out: &mut String, v: &Value, askey: bool, print: bool, depth: usize) -> bool {
    if depth > 20 {
        return false;
    }
    if let Value::Str(s) = v {
        if askey && s.is_sym() {
            out.push_str(s.as_str());
            return true;
        }
        out.push('"');
        out.push_str(&escape(s.as_str(), true));
        out.push('"');
        return true;
    }
    if askey {
        return false;
    }
    match v {
        Value::List(l) => {
            out.push('[');
            for (i, e) in l.items.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                pprint(out, e, false, print, depth + 1);
            }
            out.push(']');
        }
        Value::Set(s) => {
            out.push_str("[|");
            for (i, (e, _)) in s.table.entries.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                pprint(out, e, false, print, depth + 1);
            }
            out.push_str("|]");
        }
        Value::Map(m) => {
            if m.table.len() == 0 {
                out.push_str("[=]");
                return false;
            }
            out.push('[');
            for (i, (k, e)) in m.table.entries.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                match k {
                    Value::Str(s) if is_name(s.as_str()) => out.push_str(s.as_str()),
                    k => {
                        pprint(out, k, false, print, depth + 1);
                    }
                }
                out.push('=');
                pprint(out, e, false, print, depth + 1);
            }
            out.push(']');
        }
        Value::Object(o) => {
            out.push('{');
            let mut written = false;
            for (k, e) in o.pairs() {
                if pprint(out, &Value::Str(k), true, print, depth + 1) {
                    out.push('=');
                    pprint(out, &e, false, print, depth + 1);
                    out.push(',');
                    written = true;
                }
            }
            if written {
                out.pop();
            }
            out.push('}');
        }
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Undef(_) => out.push_str(if print { "undefined" } else { "null" }),
        Value::Int(_) | Value::Big(_) | Value::Dec(_) => out.push_str(&number::to_string(v)),
        Value::Float(f) => {
            if print {
                out.push_str(&number::float_code(*f))
            } else {
                out.push_str(&number::format_float(*f));
                out.push('f');
            }
        }
        _ => {
            if print {
                out.push_str(&tl_str(v))
            } else {
                out.push_str("null")
            }
        }
    }
    false
}

/// the VM's own text of a value, as code where it can (tl_repr)
pub fn repr(v: &Value) -> String {
    let mut out = String::new();
    pprint(&mut out, v, false, true, 0);
    out
}

pub fn to_repr(v: &Value) -> String {
    let mut out = String::new();
    pprint(&mut out, v, false, false, 0);
    out
}

/// what out and the main result print: a String itself, else tl_str
pub fn text_of(v: &Value) -> Str {
    match v {
        Value::Str(s) => s.clone(),
        v => Str::from_string(tl_str(v)),
    }
}
