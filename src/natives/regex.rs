//! Regex and Match

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::print;
use crate::regex;
use crate::undefined::Kind;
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
}

pub struct Match {
    string: Str,
    re: Gc<RegexValue>,
    /// byte offsets of the match and its groups; None for a group that matched nothing: the `(a)` of `(a)|b` for "b"
    groups: Vec<Option<(usize, usize)>>,
}
impl Opaque for Match {
    fn kind_name(&self) -> &'static str {
        "Match"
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

fn part(s: &Str, group: Option<(usize, usize)>) -> Value {
    let Some((b, e)) = group else { return Value::Null };
    if e <= b {
        return Value::str("");
    }
    Value::str(&s.as_str()[b..e])
}

//. Regex(pattern, flags): a regular expression, to find and take apart text
//. supports `\d`, `\w`, `\s`, `\b`, `(?:...)`, `(?<name>...)`, lazy quantifiers, lookaround and backreferences
//. [flags] `"i"` ignore case, `"m"` multiline `^`/`$`, `"s"` `.` matches `\n`, `"x"` ignore spaces
//. > Regex("([a-z]+)=([0-9]+)").match("a=1")[2] == "1"
/// Regex(pattern, flags="")
pub fn regex_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(pattern)) = args.get(0) else { return vm.fail("require a pattern") };
    let flags = match args.named("flags").or_else(|| args.get(1)) {
        None | Some(Value::Null) => String::new(),
        Some(v) if v.is_undef() => String::new(),
        Some(Value::Str(s)) => s.as_str().to_string(),
        Some(Value::Int(f)) => {
            let mut s = String::new();
            if *f & regex::ICASE != 0 {
                s.push('i');
            }
            if *f & regex::NEWLINE != 0 {
                s.push('m');
            }
            s
        }
        Some(v) => return vm.fail(format!("Regex flags must be a String, not: {}", print::tl_str(v))),
    };
    match regex::Regex::new(pattern.as_str(), &flags) {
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

//. Regex.find(text, from=1): the first and last index of the first match, as two results, or null if there is none
//. [from] the index to start looking at
//. > first, last = Regex("[^ ]+").find("test more")  #. 1, 4
pub fn regex_find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    let Some(Value::Str(s)) = args.get(0).cloned() else { return vm.fail("require a String") };
    let from = match from_arg(vm, args, &s) {
        Ok(f) => f,
        Err(f) => return f,
    };
    let m = match r.re.exec(s.as_str(), from, false) {
        Ok(Some(m)) => m,
        Ok(None) => return Value::Null.into(),
        Err(e) => return vm.fail(format!("Regex: {}", e)),
    };
    let (b, e) = m[0].unwrap();
    Value::Result(gc(vec![Value::Int(s.char_at_byte(b) as i64 + 1), Value::Int(s.char_at_byte(e) as i64)])).into()
}

//. Regex.match(text): the first match, as a `Match` with what each group matched, or null if there is none
//. > Regex("[^ ]+").match("test more").main == "test"
pub fn regex_match(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    let Some(Value::Str(s)) = args.get(0).cloned() else { return vm.fail("require a String") };
    let from = match from_arg(vm, args, &s) {
        Ok(f) => f,
        Err(f) => return f,
    };
    let m = match r.re.exec(s.as_str(), from, true) {
        Ok(Some(m)) => m,
        Ok(None) => return Value::Null.into(),
        Err(e) => return vm.fail(format!("Regex: {}", e)),
    };
    Value::Opaque(crate::heap::gc_opaque(Match { string: s, re: r, groups: m })).into()
}

//. Regex.pattern: the pattern as a string
pub fn regex_pattern(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    Value::Str(r.pattern.clone()).into()
}

//. Regex.size: how many groups, parts in `( )`, the pattern has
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

//. Regex.toString(width): the regex as text, like `<Regex(2) "([a-z]+) (.+)">`: how many groups it has, and the pattern
//. [width] cut the pattern to make the text fit in this many characters
pub fn regex_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = regex_of(args) else { return vm.fail("expected a Regex") };
    cut_text("Regex", r.re.nsub, quoted(r.pattern.as_str()), width_arg(args)).into()
}

//. Match.main: all of the text that matched
pub fn match_main(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    part(&m.string, m.groups[0]).into()
}

//. Match.size: how many groups the regex has
pub fn match_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    Value::Int(m.groups.len() as i64 - 1).into()
}

//. Match.get(index): what group `index`, a part of the pattern in `( )`, matched; `match[index]` does the same;
//. null for a group that had no part in the match, like the first of `(a)|(b)` for "b"
//. > m = Regex("([a-z]+)=([0-9]+)").match("a=1"); m[1] == "a" and m[2] == "1"
pub fn match_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    if let Some(Value::Str(name)) = args.get(0) {
        return match m.re.re.group_index(name.as_str()) {
            Some(at) => part(&m.string, m.groups[at]).into(),
            None => Value::no_key(&Value::Str(name.clone())).into(),
        };
    }
    let Some(at) = super::kinds::at_offset(args.get(0), m.groups.len() - 1) else { return Value::no_index(args.get(0), m.groups.len() - 1, Kind::Match).into() };
    part(&m.string, m.groups[at + 1]).into()
}

//. Match.group(index): the first and last index of what a group matched, as two results; group 0 is the whole match
//. > m = Regex("([a-z]+)=([0-9]+)").match("abc=12"); first, last = m.group(2)  #. 5, 6
pub fn match_group(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    let at = if let Some(Value::Int(0)) = args.get(0) {
        0
    } else if let Some(Value::Str(name)) = args.get(0) {
        match m.re.re.group_index(name.as_str()) {
            Some(at) => at,
            None => return Value::no_key(&Value::Str(name.clone())).into(),
        }
    } else {
        match super::kinds::at_offset(args.get(0), m.groups.len() - 1) {
            Some(at) => at + 1,
            None => return Value::no_index(args.get(0), m.groups.len() - 1, Kind::Match).into(),
        }
    };
    let Some((b, e)) = m.groups[at] else { return Value::Null.into() };
    Value::Result(gc(vec![Value::Int(m.string.char_at_byte(b) as i64 + 1), Value::Int(m.string.char_at_byte(e) as i64)])).into()
}

//. Match.toString(width): the match as text, like `<Match(2) ["x", "hello"]>`: how many groups, and what they matched
//. [width] cut what they matched to make the text fit in this many characters
pub fn match_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = match_of(args) else { return vm.fail("expected a Match") };
    let size = m.groups.len() - 1;
    let text_of = |g: Option<(usize, usize)>| match part(&m.string, g) {
        Value::Str(s) => quoted(s.as_str()),
        _ => "null".into(),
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
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.re);
    }
    const MAY_CYCLE: bool = false;
}
