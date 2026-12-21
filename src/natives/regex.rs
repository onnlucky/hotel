//! Regex and Match

use std::any::Any;

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::print;
use crate::regex;
use crate::value::{Str, Value};
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

pub struct RegexValue {
    pattern: Str,
    re: regex::Regex,
}
impl Opaque for RegexValue {
    fn kind_name(&self) -> &'static str {
        "Regex"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub struct Match {
    string: Str,
    /// byte offsets of the match and its subexpressions, up to the first that is not set
    groups: Vec<(usize, usize)>,
}
impl Opaque for Match {
    fn kind_name(&self) -> &'static str {
        "Match"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn regex_of(args: &Args) -> Option<Gc<RegexValue>> {
    match &args.target {
        Some(Value::Opaque(o)) => downcast_opaque::<RegexValue>(o),
        _ => None,
    }
}
fn match_of(args: &Args) -> Option<Gc<Match>> {
    match &args.target {
        Some(Value::Opaque(o)) => downcast_opaque::<Match>(o),
        _ => None,
    }
}

/// the character a byte offset is in (a character it cuts counts whole)
fn char_for_byte(s: &str, byte: usize) -> usize {
    if s.is_ascii() {
        return byte;
    }
    s.char_indices().take_while(|(i, _)| *i < byte).count()
}

fn part(s: &Str, (b, e): (usize, usize)) -> Value {
    if e <= b {
        return Value::str("");
    }
    Value::str(&String::from_utf8_lossy(&s.as_str().as_bytes()[b..e]))
}

//. Regex.call(pattern): create a regex using #pattern
//. > Regex("[^ ]+")
/// Regex(pattern, flags=0)
pub fn regex_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(pattern)) = args.get(0) else { return vm.fail("require a pattern") };
    let flags = match args.get(1) {
        Some(Value::Int(f)) => *f,
        _ => 0,
    };
    match regex::Regex::new(pattern.as_str().as_bytes(), flags) {
        Ok(re) => Value::Opaque(crate::heap::gc_opaque(RegexValue { pattern: pattern.clone(), re })).into(),
        Err(e) => vm.fail(format!("Regex: {}", e)),
    }
}

/// the from of find and match, as a byte offset (at_offset_min), or an error
fn from_arg(vm: &mut Vm, args: &Args, s: &Str) -> Result<usize, Flow> {
    let v = args.named("from").or_else(|| args.get(1)).cloned().unwrap_or(Value::Null);
    let size = s.len() as i64;
    let at = match &v {
        Value::Null => return Ok(0),
        v if v.is_undef() => return Ok(0),
        Value::Int(i) => *i,
        v @ (Value::Float(_) | Value::Dec(_)) => crate::number::to_i64(v),
        v => return Err(vm.fail(format!("from must be Number, not: {}", print::tl_str(v)))),
    };
    let at = if at < 0 { size + at + 1 } else { at };
    let at = if at <= 0 { 0 } else if at > size { size } else { at - 1 };
    Ok(s.byte_offset(at as usize))
}

//. Regex.find(input): match a regex against #input and return the begin position and end position of the pattern, or null if not found
//. > s, e = Regex("[^ ]+").find("test more")
//. > assert s == 1 and e == 4
pub fn regex_find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    let Some(Value::Str(s)) = args.get(0).cloned() else { return vm.fail("require a String") };
    let from = match from_arg(vm, args, &s) {
        Ok(f) => f,
        Err(f) => return f,
    };
    let Some(m) = r.re.exec(s.as_str().as_bytes(), from, false) else { return Value::Null.into() };
    let (b, e) = m[0].unwrap();
    let text = s.as_str();
    Value::Result(gc(vec![Value::Int(char_for_byte(text, b) as i64 + 1), Value::Int(char_for_byte(text, e) as i64)])).into()
}

//. Regex.match(string): match a regex against an input returns a #Match object or null if not a match
//. > Regex("[^ ]+").match("test more").main == "test"
pub fn regex_match(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    let Some(Value::Str(s)) = args.get(0).cloned() else { return vm.fail("require a String") };
    let from = match from_arg(vm, args, &s) {
        Ok(f) => f,
        Err(f) => return f,
    };
    let Some(m) = r.re.exec(s.as_str().as_bytes(), from, true) else { return Value::Null.into() };
    let groups = m.into_iter().map_while(|g| g).collect();
    Value::Opaque(crate::heap::gc_opaque(Match { string: s, groups })).into()
}

//. Regex.pattern: the #String the regex was made from
pub fn regex_pattern(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    Value::Str(r.pattern.clone()).into()
}

//. Regex.size: how many subexpressions (groups) the regex has, the size of its matches
pub fn regex_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    Value::Int(r.re.nsub as i64).into()
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", print::escape(s, false))
}

/// the width of a toString(width), or None
fn width_arg(args: &Args) -> Option<i64> {
    match args.named("width").or_else(|| args.get(0)) {
        Some(Value::Int(w)) => Some(*w),
        Some(v @ (Value::Float(_) | Value::Dec(_))) => Some(crate::number::to_i64(v)),
        _ => None,
    }
}

/// <Kind(n) text>, the text cut to fit in width characters, but never to less than 10 (cutText)
fn cut_text(kind: &str, n: usize, text: String, width: Option<i64>) -> Value {
    let prefix = format!("<{}({}) ", kind, n);
    let chars = text.chars().count() as i64;
    let mut text = text;
    let mut end = ">";
    if let Some(width) = width.filter(|w| *w >= 0) {
        if prefix.len() as i64 + chars + 1 > width {
            let room = (width - prefix.len() as i64 - 4).max(10);
            if chars > room {
                text = text.chars().take(room as usize).collect();
                end = "...>";
            }
        }
    }
    Value::str(&format!("{}{}{}", prefix, text, end))
}

//. Regex.toString(width): the regex as `<Regex(2) "([a-z]+) (.+)">`: how many subexpressions it has and
//. its pattern; with #width the pattern is cut to fit in #width characters, but never to less than 10
pub fn regex_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    cut_text("Regex", r.re.nsub, quoted(r.pattern.as_str()), width_arg(args)).into()
}

//. Match.main: the main result of the match, the part of the input string that actually matched the #Regex
pub fn match_main(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    part(&m.string, m.groups[0]).into()
}

//. Match.size: the amount of regex subexpressions matched
pub fn match_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    Value::Int(m.groups.len() as i64 - 1).into()
}

//. Match.get(at): get a subexpression
//. > m = Regex("\\[([^]]+)\\]\s*(.*)").match("[2014-01-01] hello world")
//. > m[1] == "2014-01-01"
//. > m[2] == "hello world"
pub fn match_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    let Some(at) = super::kinds::at_offset(args.get(0), m.groups.len() - 1) else { return Value::undef().into() };
    part(&m.string, m.groups[at + 1]).into()
}

//. Match.group(at): get begin and end of a subexpression, group(0) will return the begin and end of the whole (main) match
//. > m = Regex("\\[([^]]+)\\]\s*(.*)").match("[2014-01-01] hello world")
//. > b, e = m.group(1)
//. > assert b == 2 and e == 11
pub fn match_group(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    let at = if let Some(Value::Int(0)) = args.get(0) {
        0
    } else {
        match super::kinds::at_offset(args.get(0), m.groups.len() - 1) {
            Some(at) => at + 1,
            None => return Value::undef().into(),
        }
    };
    let (b, e) = m.groups[at];
    let text = m.string.as_str();
    Value::Result(gc(vec![Value::Int(char_for_byte(text, b) as i64 + 1), Value::Int(char_for_byte(text, e) as i64)])).into()
}

//. Match.toString(width): the match as `<Match(2) ["x", "hello"]>`: how many subexpressions matched and
//. what they matched (the main match when there are none); with #width, what they matched is cut
//. to fit the text in #width characters, but never to less than 10: `<Match(2) ["x", "hello...>`
pub fn match_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    let size = m.groups.len() - 1;
    let text_of = |g: (usize, usize)| match part(&m.string, g) {
        Value::Str(s) => quoted(s.as_str()),
        _ => String::new(),
    };
    if size == 0 {
        return cut_text("Match", 0, text_of(m.groups[0]), width_arg(args)).into();
    }
    let parts: Vec<String> = m.groups[1..].iter().map(|g| text_of(*g)).collect();
    cut_text("Match", size, format!("[{}]", parts.join(", ")), width_arg(args)).into()
}

impl crate::heap::Trace for RegexValue {
    const MAY_CYCLE: bool = false;
}
impl crate::heap::Trace for Match {
    const MAY_CYCLE: bool = false;
}
