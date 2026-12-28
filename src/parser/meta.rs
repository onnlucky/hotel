// The runtime of the parsers tlmeta generates (tools/parser/rustabstract.tl): the parser state, its
// memo, error tracking, the primitive rules, and the functions the actions of a grammar call
// (`m_` and the name in the grammar: `process_expr(l, rs)` in hotel.tlg is m_process_expr here).
//
// Positions are byte offsets in the text; a value of `pos` is one too.

#![allow(non_snake_case)]

use std::cell::RefCell;

use crate::collections::{Keys, Object};
use crate::heap::{gc, Gc};
use crate::number;
use crate::value::{Str, Sym, Value};

#[derive(Clone)]
pub struct State {
    pub ok: bool,
    pub pos: usize,
    pub value: Value,
}

pub fn state_fail(pos: usize) -> State {
    State { ok: false, pos, value: Value::Null }
}
pub fn state_ok(pos: usize, value: Value) -> State {
    State { ok: true, pos, value }
}

pub struct Parser {
    input: Vec<u8>,
    pub len: usize,
    pub upto: usize,
    pub backtracking: bool,
    pub anchor: Option<&'static str>,
    pub indent: i64,
    pub last_rule: Option<&'static str>,
    pub last_step: usize,
    memo: Memo,
    /// where each line after the first starts, and where the tabs are: for parser_indent, which would
    /// take longer the longer a line is if it looked for the start of it
    lines: Vec<usize>,
    tabs: Vec<usize>,
    /// the lines a text in """ or ''' can end at (see closing_lines): each line of the text asks for the next
    closing_double: Vec<(usize, usize)>,
    closing_single: Vec<(usize, usize)>,
    pub value: Value,
    pub error_line: usize,
    pub error_char: usize,
    pub error_pos_begin: usize,
    pub error_pos_end: usize,
    pub error_line_begin: usize,
    pub error_line_end: usize,
    pub error_rule: Option<&'static str>,
    pub error_msg: Option<String>,
    /// where the host stack was when parsing started
    stack: usize,
    /// how much of it the text may take
    pub most_stack: usize,
    /// current nesting depth of cached recursive rules
    pub depth: usize,
    /// maximum nesting depth of cached recursive rules
    pub max_depth: usize,
}

/// how much of the host stack a text may take; kept <= 512 KiB so 1–2 MiB worker/Windows stacks
/// never overflow before too_deep triggers
const MAX_STACK: usize = 512 << 10;
/// the same for json. In wasm this sees only the stack in its memory; the calls are on that of the
/// JavaScript engine (about 1 MB), and the rules of json take more of that one
pub const MAX_STACK_JSON: usize = if cfg!(target_arch = "wasm32") { 192 << 10 } else { MAX_STACK };
/// maximum nesting depth of recursive rules in hotel and json
pub const MAX_DEPTH: usize = 1500;
pub const MAX_DEPTH_JSON: usize = 500;

/// about where the host stack is
#[inline(always)]
fn stack_here() -> usize {
    let here = 0u8;
    std::hint::black_box(&here) as *const u8 as usize
}

/// is the text nested so deep that there is no stack left to parse it: then that is the error
#[inline]
pub fn too_deep(p: &mut Parser, pos: usize) -> bool {
    if p.error_line == 0 && (p.depth > p.max_depth || p.stack.abs_diff(stack_here()) > p.most_stack) {
        p.error_msg = Some("less nesting, this is too deep".into());
        (p.error_pos_begin, p.error_pos_end) = (pos, pos);
        p.process_error();
    }
    p.error_line != 0
}

/// what the rules with a token gave at a position
struct Memo {
    /// for each position the number (from 1) of its newest result, 0 when there is none
    newest: Vec<u32>,
    /// token and indentation around it, result, and the number of the result before it at that position
    results: Vec<((u32, i64), State, u32)>,
}

impl Memo {
    fn add(&mut self, pos: usize, token: (u32, i64), state: State) {
        self.results.push((token, state, self.newest[pos]));
        self.newest[pos] = self.results.len() as u32;
    }
    fn get(&self, pos: usize, token: (u32, i64)) -> Option<&State> {
        let mut at = *self.newest.get(pos)?;
        while at > 0 {
            let (of, state, before) = &self.results[at as usize - 1];
            if *of == token {
                return Some(state);
            }
            at = *before;
        }
        None
    }
}

impl Parser {
    pub fn new(text: &str) -> Parser {
        let mut input = text.as_bytes().to_vec();
        input.push(0);
        let all = |c: u8| input.iter().enumerate().filter(move |(_, b)| **b == c).map(|(at, _)| at);
        let lines = all(b'\n').map(|at| at + 1).collect();
        let tabs = all(b'\t').collect();
        Parser {
            lines,
            tabs,
            closing_double: closing_lines(&input, b'"'),
            closing_single: closing_lines(&input, b'\''),
            len: text.len(),
            input,
            upto: 0,
            backtracking: false,
            anchor: None,
            indent: -1,
            last_rule: None,
            last_step: 0,
            memo: Memo { newest: vec![0; text.len() + 1], results: vec![] },
            value: Value::Null,
            error_line: 0,
            error_char: 0,
            error_pos_begin: 0,
            error_pos_end: 0,
            error_line_begin: 0,
            error_line_end: 0,
            error_rule: None,
            error_msg: None,
            stack: stack_here(),
            most_stack: MAX_STACK,
            depth: 0,
            max_depth: MAX_DEPTH,
        }
    }

    /// the byte at pos, 0 at (and past) the end
    #[inline]
    pub fn at(&self, pos: usize) -> u8 {
        *self.input.get(pos).unwrap_or(&0)
    }

    pub fn text(&self, from: usize, to: usize) -> &[u8] {
        &self.input[from.min(self.len)..to.min(self.len)]
    }

    fn line_char(&self, pos: usize) -> (usize, usize) {
        let (mut l, mut c) = (0, 0);
        for &b in &self.input[..pos.min(self.len)] {
            if b == b'\n' {
                l += 1;
                c = 0;
            } else {
                c += 1;
            }
        }
        (l + 1, c + 1)
    }

    fn process_error(&mut self) {
        let (l, c) = self.line_char(self.error_pos_end);
        self.error_line = l;
        self.error_char = c;
        let mut begin = self.error_pos_begin;
        let mut end = self.error_pos_end;
        while begin > 0 && self.at(begin) != b'\n' {
            begin -= 1;
        }
        while end < self.len && self.at(end) != b'\n' {
            end += 1;
        }
        if begin != 0 && begin < end {
            begin += 1;
        }
        self.error_line_begin = begin;
        self.error_line_end = end;
    }

    /// an error at pos for which the grammar has no words (no anchor, `@"a value"`)
    fn stuck_at(&mut self, pos: usize) {
        let (msg, pos) = self.stuck(pos);
        self.error_msg = Some(msg);
        self.error_pos_begin = pos;
        self.error_pos_end = pos;
        self.process_error();
    }

    /// what to say of the text at pos, where the parser got no further, and the place of that: at the
    /// end of the text, right after the last thing in it
    fn stuck(&self, pos: usize) -> (String, usize) {
        let text = std::str::from_utf8(&self.input[..self.len]).unwrap_or("");
        let pos = (0..=pos.min(text.len())).rev().find(|p| text.is_char_boundary(*p)).unwrap_or(0);
        let word_char = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        // halfway a word: all of it
        let pos = match text[pos..].starts_with(word_char) {
            true => text[..pos].trim_end_matches(word_char).len(),
            false => pos,
        };
        let before = text[..pos].trim_end();
        let after = text[pos..].trim_start();
        // the word or character before and after it
        let word = &before[before.trim_end_matches(word_char).len()..];
        let wants_value = matches!(word, "not" | "and" | "or" | "xor" | "isa")
            || before.ends_with(|c: char| "+-*/%=<>!&|^~,([{:".contains(c));
        if after.is_empty() {
            let msg = if wants_value {
                "a value".into()
            } else if word.is_empty() {
                "unexpected end".into()
            } else {
                format!("expected more after `{}`", word)
            };
            return (msg, before.len());
        }
        let at = text.len() - after.len();
        // a value is there, so it is the operator before it that does not fit: `1 +* 2`
        if wants_value && word.is_empty() && after.starts_with(word_char) {
            let op = before.chars().next_back().map_or(0, char::len_utf8);
            let begin = before.len() - op;
            return (format!("unexpected `{}`", &before[begin..]), begin);
        }
        if wants_value && !after.starts_with([')', ']', '}']) {
            return ("a value".into(), at);
        }
        let first = after.chars().next().map_or(0, char::len_utf8);
        let next = after.len() - after.trim_start_matches(word_char).len();
        (format!("unexpected `{}`", &after[..next.max(first)]), at)
    }

    /// run the start rule: true when it parsed all of the text, its value in self.value
    pub fn parse(&mut self, rule: fn(&mut Parser) -> State) -> bool {
        let s = rule(self);
        if !s.ok {
            if self.error_msg.is_none() {
                self.error_rule = self.last_rule;
                self.stuck_at(self.upto);
            }
            return false;
        }
        if s.pos < self.len {
            self.stuck_at(s.pos);
            return false;
        }
        self.value = s.value;
        true
    }
}

/// how deep pos is on its line: a character is 1, a tab a lot more
pub fn parser_indent(p: &Parser, pos: usize) -> i64 {
    // on a new line itself it is 0
    if p.at(pos) == b'\n' {
        return 0;
    }
    let line = p.lines.partition_point(|at| *at <= pos);
    let begin = if line == 0 { 0 } else { p.lines[line - 1] };
    let tabs = p.tabs.partition_point(|at| *at < pos) - p.tabs.partition_point(|at| *at < begin);
    (pos - begin) as i64 + tabs as i64 * ((1 << 16) - 1)
}

pub fn parser_set_anchor(p: &mut Parser, anchor: Option<&'static str>) -> Option<&'static str> {
    std::mem::replace(&mut p.anchor, anchor)
}

pub fn parser_error(p: &mut Parser, name: &'static str, begin: usize, end: usize) -> State {
    let pos = end;
    if p.error_msg.is_some() {
        return state_fail(pos);
    }
    let end = end.max(begin);
    p.error_rule = Some(name);
    p.error_msg = Some(p.anchor.map_or_else(|| p.stuck(end).0, str::to_string));
    p.error_pos_begin = begin;
    p.error_pos_end = end;
    p.process_error();
    state_fail(pos)
}

pub fn parser_fail(p: &mut Parser, pos: usize) -> State {
    p.backtracking = true;
    state_fail(pos)
}

pub fn parser_commit(p: &mut Parser, pos: usize, name: &'static str, step: usize) {
    if pos > p.upto {
        p.backtracking = false;
    }
    if !p.backtracking && pos >= p.upto {
        p.upto = pos;
        p.last_rule = Some(name);
        p.last_step = step;
    }
}

pub fn parser_pass(p: &mut Parser, start: usize, state: State, token: u32) -> State {
    if token == 0 {
        return state;
    }
    p.memo.add(start, (token, p.indent), state.clone());
    state
}

/// what a rule gave at pos before, under the same indentation: where a body ends depends on that, and
/// the alternatives of `( )` try the same text with and without it
pub fn cached(p: &mut Parser, pos: usize, token: u32) -> Option<State> {
    let s = p.memo.get(pos, (token, p.indent)).cloned()?;
    p.backtracking |= !s.ok;
    Some(s)
}

/// keep that a rule failed at pos (parser_pass keeps what it gave), but not when that was an error, as that
/// ends the parse. Without this a mistake inside many `(` takes forever: each `(` is tried in all the ways it
/// can be meant, and in each of those the next one is again
pub fn failed(p: &mut Parser, pos: usize, token: u32, state: State) -> State {
    if !state.ok && p.error_line == 0 {
        p.memo.add(pos, (token, p.indent), state.clone());
    }
    state
}

/// what a rule gave at pos before, failed or not (token tells which rule, and if its value was ignored)
pub fn kept(p: &Parser, pos: usize, token: u32) -> Option<State> {
    p.memo.get(pos, (token, 0)).cloned()
}
/// keep what a rule gave at pos, but not when it failed with an error, as that ends the parse
pub fn keep(p: &mut Parser, pos: usize, token: u32, state: State) -> State {
    if state.ok || p.error_msg.is_none() {
        p.memo.add(pos, (token, 0), state.clone());
    }
    state
}

/// a list of the values of a star or plus, or null when it was ignored
pub fn list_of(arr: Option<Vec<Value>>) -> Value {
    match arr {
        Some(a) => Value::list(a),
        None => Value::Null,
    }
}

/// the keys of the objects that have the same names: sorted, and for each the value it gets
struct Shape {
    names: Vec<&'static str>,
    keys: Gc<Keys>,
    order: Vec<usize>,
}

/// an object of the named values of a rule
pub fn object_of<const N: usize>(mut pairs: [(&'static str, Value); N]) -> Value {
    const SIZE: usize = 256;
    thread_local! {
        static SHAPES: RefCell<Vec<Option<Shape>>> = RefCell::new((0..SIZE).map(|_| None).collect());
    }
    let mut hash = 0usize;
    for (name, _) in &pairs {
        hash = hash.wrapping_mul(31).wrapping_add(name.as_ptr() as usize);
    }
    SHAPES.with(|shapes| {
        let slot = &mut shapes.borrow_mut()[(hash ^ hash >> 8) % SIZE];
        let same = |s: &Shape| s.names.len() == N && s.names.iter().zip(&pairs).all(|(n, p)| std::ptr::eq(*n, p.0));
        if !slot.as_ref().is_some_and(same) {
            let mut order: Vec<usize> = (0..N).collect();
            order.sort_by_key(|i| pairs[*i].0);
            let keys: Vec<Sym> = order.iter().map(|i| Str::sym(pairs[*i].0)).collect();
            *slot = Some(Shape { names: pairs.iter().map(|p| p.0).collect(), keys: Keys::new(keys), order });
        }
        let shape = slot.as_ref().unwrap();
        let vals = shape.order.iter().map(|i| std::mem::replace(&mut pairs[*i].1, Value::Null)).collect();
        Value::Object(gc(Object::from_sorted(shape.keys.clone(), vals)))
    })
}

// ---- primitive rules ----

/// a byte as a signed char, as the grammars' actions expect
fn byte_value(c: u8) -> Value {
    Value::Int(c as i8 as i64)
}

pub fn prim_pos(_p: &mut Parser, pos: usize, _ignored: bool) -> State {
    state_ok(pos, Value::Int(pos as i64))
}

pub fn prim_end(p: &mut Parser, pos: usize, _ignored: bool) -> State {
    if p.at(pos) != 0 {
        return state_fail(pos);
    }
    state_ok(pos, Value::Null)
}

pub fn prim_any(p: &mut Parser, pos: usize, _ignored: bool) -> State {
    let c = p.at(pos);
    if c == 0 {
        return state_fail(pos);
    }
    state_ok(pos + 1, byte_value(c))
}

pub fn prim_ws(p: &mut Parser, mut pos: usize, _ignored: bool) -> State {
    loop {
        let c = p.at(pos);
        if c == 0 || (c as i8) > 32 || c == b'\r' || c == b'\n' {
            break;
        }
        pos += 1;
    }
    state_ok(pos, Value::Null)
}

pub fn prim_wsnl(p: &mut Parser, mut pos: usize, _ignored: bool) -> State {
    loop {
        let c = p.at(pos);
        if c == 0 || (c as i8) > 32 {
            break;
        }
        pos += 1;
    }
    state_ok(pos, Value::Null)
}

/// `linestart`: matches nothing, where only spaces and tabs come before pos on its line
pub fn prim_linestart(p: &mut Parser, pos: usize, _ignored: bool) -> State {
    let mut i = pos;
    while i > 0 {
        let c = p.at(i - 1);
        if c == b'\n' || c == b'\r' {
            break;
        }
        if c != b' ' && c != b'\t' {
            return parser_fail(p, pos);
        }
        i -= 1;
    }
    state_ok(pos, Value::Null)
}

/// the lines that start with delim (three quotes) after spaces and tabs: where each begins, and its indentation
fn closing_lines(input: &[u8], delim: u8) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let mut line = 0;
    // up to the 0 that ends the text
    while input[line] != 0 {
        let mut at = line;
        while input[at] == b' ' || input[at] == b'\t' {
            at += 1;
        }
        if input[at..].starts_with(&[delim; 3]) {
            found.push((line, at - line));
        }
        while !matches!(input[at], 0 | b'\n' | b'\r') {
            at += 1;
        }
        if input[at] == b'\r' && input[at + 1] == b'\n' {
            at += 1;
        }
        if input[at] != 0 {
            at += 1;
        }
        line = at;
    }
    found
}

/// the indentation of the closing delimiter of a text of several lines: of the first line from
/// pos (where a line begins) that starts with it after spaces and tabs, with where that line begins
fn ml_close_indent(p: &Parser, pos: usize, delim: &[u8]) -> Option<(usize, usize)> {
    let closing = if delim[0] == b'\'' { &p.closing_single } else { &p.closing_double };
    let (line, indent) = *closing.get(closing.partition_point(|(line, _)| *line < pos))?;
    Some((indent, line))
}

fn ml_indent(p: &mut Parser, pos: usize, delim: &[u8], name: &'static str) -> State {
    let Some((indent, begin)) = ml_close_indent(p, pos, delim) else { return parser_fail(p, pos) };
    if (0..indent).all(|i| p.at(pos + i) == p.at(begin + i)) {
        return state_ok(pos + indent, Value::Null);
    }
    let mut at = pos;
    while p.at(at) == b' ' || p.at(at) == b'\t' {
        at += 1;
    }
    let c = p.at(at);
    if c == b'\n' || c == b'\r' || c == 0 {
        return state_ok(at, Value::Null);
    }
    let prev = parser_set_anchor(
        p,
        Some(if delim[0] == b'\'' {
            "a line indented at least as deep as the closing ''' below"
        } else {
            "a line indented at least as deep as the closing \"\"\" below"
        }),
    );
    let s = parser_error(p, name, at, at);
    parser_set_anchor(p, prev);
    s
}

pub fn prim_mlindent(p: &mut Parser, pos: usize, _ignored: bool) -> State {
    ml_indent(p, pos, b"\"\"\"", "mlindent")
}
pub fn prim_rlindent(p: &mut Parser, pos: usize, _ignored: bool) -> State {
    ml_indent(p, pos, b"'''", "rlindent")
}

fn hexdigit(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

fn code_string(c: u32) -> Value {
    Value::string(char::from_u32(c).unwrap_or('\u{FFFD}').to_string())
}

/// `ucode`: `\u{1F600}` (1 to 6 hex digits) or `€` (4) as the String of that code point
pub fn prim_ucode(p: &mut Parser, pos: usize, ignored: bool) -> State {
    if p.at(pos) != b'\\' || p.at(pos + 1) != b'u' {
        return parser_fail(p, pos);
    }
    let (mut c, mut n): (u32, usize) = (0, 0);
    let end = if p.at(pos + 2) == b'{' {
        while n < 7 {
            let Some(d) = hexdigit(p.at(pos + 3 + n)) else { break };
            c = c.wrapping_mul(16).wrapping_add(d);
            n += 1;
        }
        if n == 0 || n > 6 || p.at(pos + 3 + n) != b'}' {
            let prev = parser_set_anchor(p, Some("1 to 6 hex digits and a '}' after '\\u{'"));
            let s = parser_error(p, "ucode", pos + 3 + n, pos + 3 + n);
            parser_set_anchor(p, prev);
            return s;
        }
        pos + 4 + n
    } else {
        while n < 4 {
            let Some(d) = hexdigit(p.at(pos + 2 + n)) else { return parser_fail(p, pos) };
            c = c * 16 + d;
            n += 1;
        }
        pos + 6
    };
    if c > 0x10FFFF || (0xD800..=0xDFFF).contains(&c) {
        let prev = parser_set_anchor(p, Some("a code point: 0 to 10FFFF, but no surrogate (D800 to DFFF)"));
        let s = parser_error(p, "ucode", pos, end);
        parser_set_anchor(p, prev);
        return s;
    }
    state_ok(end, if ignored { Value::Null } else { code_string(c) })
}

fn hex4escape(p: &Parser, at: usize) -> Option<u32> {
    if p.at(at) != b'\\' || p.at(at + 1) != b'u' {
        return None;
    }
    let mut c = 0;
    for n in 0..4 {
        c = c * 16 + hexdigit(p.at(at + 2 + n))?;
    }
    Some(c)
}

/// `jucode`: JSON's `€`, a surrogate pair as one character, a lone surrogate as U+FFFD
pub fn prim_jucode(p: &mut Parser, pos: usize, ignored: bool) -> State {
    let Some(mut c) = hex4escape(p, pos) else { return parser_fail(p, pos) };
    let mut end = pos + 6;
    if (0xD800..=0xDBFF).contains(&c) {
        match hex4escape(p, pos + 6) {
            Some(low) if (0xDC00..=0xDFFF).contains(&low) => {
                c = 0x10000 + ((c - 0xD800) << 10) + (low - 0xDC00);
                end += 6;
            }
            _ => c = 0xFFFD,
        }
    } else if (0xDC00..=0xDFFF).contains(&c) {
        c = 0xFFFD;
    }
    state_ok(end, if ignored { Value::Null } else { code_string(c) })
}

pub fn prim_char(p: &mut Parser, pos: usize, chars: &str, _ignored: bool) -> State {
    let c = p.at(pos);
    if c == 0 {
        return state_fail(pos);
    }
    if chars.as_bytes().contains(&c) {
        return state_ok(pos + 1, byte_value(c));
    }
    state_fail(pos)
}

pub fn prim_text(p: &mut Parser, pos: usize, text: &str, ignored: bool) -> State {
    let t = text.as_bytes();
    for (i, b) in t.iter().enumerate() {
        let c = p.at(pos + i);
        if c == 0 || c != *b {
            return state_fail(pos);
        }
    }
    let end = pos + t.len();
    if ignored {
        return state_ok(end, Value::Null);
    }
    state_ok(end, Value::Str(if t.len() == 1 && t[0] < 128 { Str::of_char(t[0] as char) } else { Str::new(text) }))
}

// ---- the functions of the actions ----

fn sym(s: &'static str) -> Value {
    Value::Str(Str::sym(s))
}
fn obj<const N: usize>(pairs: [(&'static str, Value); N]) -> Value {
    object_of(pairs)
}
/// the elements of a list, taken out of it when nothing else has it
fn items(v: Value) -> Vec<Value> {
    match v {
        Value::List(mut l) => match Gc::get_mut_acyclic(&mut l) {
            Some(l) => std::mem::take(&mut l.items),
            None => l.items.clone(),
        },
        _ => vec![],
    }
}
fn get(o: &Value, key: &'static str) -> Option<Value> {
    match o {
        Value::Object(o) => o.get(&Str::sym(key)),
        _ => None,
    }
}
/// a field of an object that is not used after: taken out when nothing else has the object
fn take(o: &mut Value, key: &'static str) -> Option<Value> {
    let Value::Object(o) = o else { return None };
    let at = o.index(&Str::sym(key))?;
    match Gc::get_mut_acyclic(o) {
        Some(o) => Some(std::mem::replace(&mut o.vals.get_mut()[at], Value::Null)),
        None => Some(o.value_at(at)),
    }
}
/// o with key set to v, in place when nothing else has the object
fn set(o: Value, key: &'static str, v: Value) -> Value {
    let Value::Object(mut o) = o else { return o };
    let key = Str::sym(key);
    if let Some(at) = o.index(&key) {
        if let Some(o) = Gc::get_mut_acyclic(&mut o) {
            o.vals.get_mut()[at] = v;
        } else {
            return Value::Object(o.set(&key, v));
        }
        return Value::Object(o);
    }
    Value::Object(o.set(&key, v))
}
fn int_of(v: &Value) -> i64 {
    match v {
        Value::Int(i) => *i,
        _ => 0,
    }
}

pub fn m_tlINT(v: Value) -> Value {
    v
}
pub fn m_tlListEmpty() -> Value {
    Value::list(vec![])
}
pub fn m_tlStringEmpty() -> Value {
    Value::str("")
}
pub fn m_tlListFrom1(v: Value) -> Value {
    Value::list(vec![v])
}

/// add an element to the front of a list
pub fn m_prepend(list: Value, element: Value) -> Value {
    let mut l = items(list);
    l.insert(0, element);
    Value::list(l)
}

/// a part of a pattern, with its default if it has one: {type="optional", part, d, pos}
pub fn m_optional(part: Value, d: Value, pos: Value) -> Value {
    if d.is_null() {
        return part;
    }
    obj([("type", sym("optional")), ("part", part), ("d", d), ("pos", pos)])
}

/// two lists as one
pub fn m_concat(a: Value, b: Value) -> Value {
    let mut l = items(a);
    l.extend(items(b));
    Value::list(l)
}

/// a list of lists as one list
pub fn m_flatten(list: Value) -> Value {
    Value::list(items(list).into_iter().flat_map(items).collect())
}

/// a String of a list of bytes and Strings (a `\u{...}` escape)
pub fn m_String(list: Value) -> Value {
    let mut buf: Vec<u8> = vec![];
    for v in items(list) {
        match &v {
            Value::Str(s) => buf.extend_from_slice(s.as_str().as_bytes()),
            v => buf.push(int_of(v) as u8),
        }
    }
    Value::string(String::from_utf8_lossy(&buf).into_owned())
}

/// an Object of a list of {k, v} objects
pub fn m_Object(kvlist: Value) -> Value {
    let mut pairs: Vec<(Str, Value)> = vec![];
    for mut kv in items(kvlist) {
        let Some(k) = take(&mut kv, "k") else { continue };
        let v = take(&mut kv, "v").unwrap_or(Value::Null);
        let Value::Str(k) = k else { continue };
        pairs.push((k.intern(), v));
    }
    Value::Object(Object::from_pairs(pairs))
}

fn digits(v: &Value) -> String {
    match v {
        Value::List(l) => l.items.iter().map(|d| int_of(d) as u8 as char).collect(),
        _ => String::new(),
    }
}
fn is_negative(s: &Value) -> bool {
    matches!(s, Value::Int(i) if *i < 0)
}

fn decimal_text(s: &Value, whole: &Value, frac: &Value) -> String {
    let w = digits(whole);
    format!("{}{}.{}", if is_negative(s) { "-" } else { "" }, if w.is_empty() { "0" } else { &w }, digits(frac))
}

fn number_error(p: &mut Parser, msg: &str) -> Value {
    if p.error_msg.is_none() {
        p.error_msg = Some(msg.into());
        (p.error_pos_begin, p.error_pos_end) = (p.upto, p.upto);
        p.process_error();
    }
    Value::Null
}

/// a Decimal of a sign, whole digits and the digits after the point: `0.10` keeps 2
pub fn m_DecimalLit(s: Value, whole: Value, frac: Value, p: &mut Parser) -> Value {
    match number::parse_decimal(&decimal_text(&s, &whole, &frac)) {
        Some(v) => v,
        None => number_error(p, "number is too large"),
    }
}

/// a Decimal of a sign, whole digits, the digits after the point and an exponent (JSON)
pub fn m_FloatExp(s: Value, whole: Value, frac: Value, exp: Value, p: &mut Parser) -> Value {
    let mut t = decimal_text(&s, &whole, &frac);
    match exp {
        Value::Null | Value::Undef(_) => {}
        Value::Int(e) => t.push_str(&format!("e{}", e)),
        _ => return number_error(p, "number is too large"),
    }
    match number::parse_decimal(&t) {
        Some(v) => v,
        None => number_error(p, "number is too large"),
    }
}

/// a Float of a sign, whole digits and the digits after the point: `1.1f`, `1f`
pub fn m_FloatLit(s: Value, whole: Value, frac: Value) -> Value {
    Value::Float(decimal_text(&s, &whole, &frac).parse::<f64>().unwrap_or(0.0))
}

/// a number of a sign and digits in a radix; as mp_read_radix, it stops at the first digit that is
/// not one of the radix
pub fn m_Number(s: Value, whole: Value, radix: Value, p: &mut Parser) -> Value {
    let radix = int_of(&radix) as u32;
    if !(2..=36).contains(&radix) {
        return Value::Int(0);
    }
    let mut buf: Vec<u8> = Vec::new();
    if let Value::List(l) = &whole {
        buf.reserve(l.items.len());
        for d in &l.items {
            let b = int_of(d) as u8;
            if (b as char).to_digit(radix).is_none() {
                break;
            }
            buf.push(b);
        }
    }
    let trimmed = match buf.iter().position(|&b| b != b'0') {
        Some(i) => &buf[i..],
        None => return Value::Int(0),
    };
    let max_digits = (number::MAX_BIG_BITS as f64 / (radix as f64).log2()).ceil() as usize + 1;
    if trimmed.len() > max_digits {
        return number_error(p, "number is too large");
    }
    let Some(mut n) = number::parse_big_radix(trimmed, radix) else {
        return number_error(p, "number is too large");
    };
    if n.bits() > number::MAX_BIG_BITS {
        return number_error(p, "number is too large");
    }
    if is_negative(&s) {
        n = -n;
    }
    number::int_from_big(n)
}

pub fn m_process_tail(value: Value, mut tail: Value) -> Value {
    if tail.is_null() {
        return value;
    }
    let target = take(&mut tail, "target").unwrap_or(Value::Null);
    set(tail, "target", m_process_tail(value, target))
}

pub fn m_process_assert(args: Value, tail: Value, pos: Value, begin: Value, end: Value, p: &Parser) -> Value {
    let (b, e) = (int_of(&begin) as usize, int_of(&end) as usize);
    let data = Value::string(String::from_utf8_lossy(p.text(b, e)).into_owned());
    let text = obj([("n", sym("string")), ("v", obj([("type", sym("string")), ("data", data)]))]);
    let mut args = items(args);
    args.push(text);
    let target = obj([("type", sym("ref")), ("name", sym("assert")), ("pos", pos)]);
    let value = obj([("target", target), ("args", Value::list(args)), ("type", sym("call")), ("pos", begin), ("endpos", end)]);
    m_process_tail(value, tail)
}

pub fn m_process_if(cond: Value, block: Value, els: Value, pos: Value) -> Value {
    let target = obj([("type", sym("ref")), ("name", sym("if")), ("pos", pos.clone())]);
    let mut args = vec![obj([("v", cond)])];
    if !els.is_null() {
        args.push(obj([("n", sym("else")), ("v", els)]));
    }
    obj([("target", target), ("args", Value::list(args)), ("type", sym("call")), ("block", block), ("pos", pos)])
}

pub fn m_process_while(cond: Value, block: Value, pos: Value) -> Value {
    let target = obj([("type", sym("ref")), ("name", sym("while")), ("pos", pos.clone())]);
    let args = Value::list(vec![obj([("v", cond)])]);
    obj([("target", target), ("args", args), ("type", sym("call")), ("block", block), ("pos", pos)])
}

/// does the expression return (or goto) from where it is, not from a function or scope inside it
fn has_return(h: &Value) -> bool {
    match h {
        Value::List(l) => l.items.iter().any(has_return),
        Value::Object(o) => {
            let ty = o.get(&Str::sym("type"));
            let ty = ty.as_ref().and_then(|t| if let Value::Str(s) = t { Some(s.as_str()) } else { None });
            if ty == Some("function") || ty == Some("scope") {
                return false;
            }
            if ty == Some("ref") {
                let name = o.get(&Str::sym("name"));
                return matches!(&name, Some(Value::Str(s)) if s.as_str() == "return" || s.as_str() == "goto");
            }
            (0..o.len()).any(|i| has_return(&o.value_at(i)))
        }
        _ => false,
    }
}

/// `(e)` is e, but a scope when a return is in it: return ends the ( )
pub fn m_process_paren(e: Value, pos: Value) -> Value {
    if !has_return(&e) {
        return e;
    }
    obj([("pos", pos), ("body", Value::list(vec![e])), ("type", Value::str("scope"))])
}

/// guards alone in ( ), as process_paren
pub fn m_process_paren_guards(guards: Value, pos: Value) -> Value {
    m_process_paren(obj([("pos", pos.clone()), ("guards", guards), ("type", Value::str("guards"))]), pos)
}

/// `else if c: b` is a block holding the if
pub fn m_process_elif(cond: Value, block: Value, els: Value, pos: Value) -> Value {
    let elif = m_process_if(cond, block, els, pos.clone());
    obj([("pos", pos), ("body", Value::list(vec![elif])), ("type", Value::str("block"))])
}

pub fn m_process_postif(cond: Value, expr: Value, pos: Value) -> Value {
    let target = obj([("type", sym("ref")), ("name", sym("if")), ("pos", pos.clone())]);
    let args = Value::list(vec![obj([("v", cond)]), obj([("v", expr)])]);
    obj([("target", target), ("args", args), ("type", sym("call")), ("pos", pos)])
}

pub fn m_process_unless(cond: Value, expr: Value, pos: Value) -> Value {
    let target = obj([("type", sym("ref")), ("name", sym("if")), ("pos", pos.clone())]);
    let not_target = obj([("type", sym("ref")), ("name", sym("not")), ("pos", pos.clone())]);
    let cond = obj([
        ("target", not_target),
        ("args", Value::list(vec![obj([("v", cond)])])),
        ("type", sym("call")),
        ("pos", pos.clone()),
    ]);
    let args = Value::list(vec![obj([("v", cond)]), obj([("v", expr)])]);
    obj([("target", target), ("args", args), ("type", sym("call")), ("pos", pos)])
}

/// the lines of a `"""` or `'''` text as one node: a "string" without any `$`, else a
/// "stringlist"
pub fn m_process_mltext(lines: Value, pos: Value) -> Value {
    let mut out: Vec<Value> = vec![];
    let mut cur: Option<String> = None;
    for (i, line) in items(lines).into_iter().enumerate() {
        if i > 0 {
            cur.get_or_insert_with(String::new).push('\n');
        }
        for v in items(line) {
            match &v {
                Value::Str(s) => cur.get_or_insert_with(String::new).push_str(s.as_str()),
                _ => {
                    if let Some(c) = cur.take() {
                        out.push(Value::string(c));
                    }
                    out.push(v);
                }
            }
        }
    }
    if cur.is_some() || out.is_empty() {
        out.push(Value::string(cur.unwrap_or_default()));
    }
    if out.len() == 1 && matches!(out[0], Value::Str(_)) {
        return obj([("data", out.pop().unwrap()), ("type", Value::str("string"))]);
    }
    obj([("pos", pos), ("data", Value::list(out)), ("type", Value::str("stringlist"))])
}

pub fn m_process_call(args: Value, tail: Value, pos: Value) -> Value {
    let value = obj([("target", Value::Null), ("args", args), ("type", sym("call")), ("pos", pos)]);
    m_process_tail(value, tail)
}

pub fn m_process_method(ty: Value, method: Value, args: Value, tail: Value, pos: Value) -> Value {
    let t = match &ty {
        Value::Str(s) if s.as_str() == "::" => "classmethod",
        Value::Str(s) if s.as_str() == "?" => "safemethod",
        Value::Str(s) if s.as_str() == "!" => "asyncmethod",
        _ => "method",
    };
    let value = obj([("target", Value::Null), ("args", args), ("method", method), ("type", sym(t)), ("pos", pos)]);
    m_process_tail(value, tail)
}

pub fn m_process_set_field(field: Value, value: Value, pos: Value) -> Value {
    let f = obj([("v", obj([("type", sym("string")), ("data", field)]))]);
    obj([
        ("target", Value::Null),
        ("args", Value::list(vec![f, value])),
        ("method", sym("_set")),
        ("type", sym("method")),
        ("pos", pos),
    ])
}

pub fn m_process_setop_field(field: Value, value: Value, pos: Value, op: Value) -> Value {
    obj([("target", Value::Null), ("type", sym("setfieldop")), ("field", field), ("rhs", value), ("pos", pos), ("op", op)])
}

pub fn m_process_get(key: Value, tail: Value, pos: Value) -> Value {
    let value = obj([
        ("target", Value::Null),
        ("args", Value::list(vec![key])),
        ("method", sym("get")),
        ("type", sym("method")),
        ("pos", pos),
    ]);
    m_process_tail(value, tail)
}

/// `x[k] = v` (index=true: not `x.set(k, v)`, see the compiler)
pub fn m_process_set(key: Value, value: Value, pos: Value) -> Value {
    obj([
        ("target", Value::Null),
        ("args", Value::list(vec![key, value])),
        ("method", sym("set")),
        ("type", sym("method")),
        ("pos", pos),
        ("index", Value::Bool(true)),
    ])
}

pub fn m_process_setop(key: Value, value: Value, pos: Value, op: Value) -> Value {
    obj([("target", Value::Null), ("type", sym("setindexop")), ("key", key), ("rhs", value), ("pos", pos), ("op", op)])
}

pub fn m_process_slice(from: Value, to: Value, tail: Value, pos: Value) -> Value {
    let value = obj([
        ("target", Value::Null),
        ("args", Value::list(vec![from, to])),
        ("method", sym("slice")),
        ("type", sym("method")),
        ("pos", pos),
    ]);
    m_process_tail(value, tail)
}

pub fn m_process_expr(lhs: Value, rhs: Value) -> Value {
    let mut lhs = lhs;
    for mut r in items(rhs) {
        lhs = obj([
            ("type", sym("op")),
            ("lhs", lhs),
            ("rhs", take(&mut r, "r").unwrap_or(Value::Null)),
            ("op", take(&mut r, "op").unwrap_or(Value::Null)),
            ("pos", take(&mut r, "pos").unwrap_or(Value::Null)),
        ]);
    }
    lhs
}

/// comparisons: more than one is a chain, `1 < x < 3`: {lhs, links=[{op, r, pos}], op, rhs, pos}, the last
/// one in op and rhs, as in an op (see add_block_last). With `isa` in it, it goes from left to right
pub fn m_process_compare(lhs: Value, rhs: Value) -> Value {
    let mut rest = items(rhs);
    let is_isa = |r: &Value| matches!(get(r, "op"), Some(Value::Str(s)) if s.as_str() == "isa");
    if rest.len() < 2 || rest.iter().any(is_isa) {
        return m_process_expr(lhs, Value::list(rest));
    }
    let mut last = rest.pop().unwrap();
    obj([
        ("type", sym("chain")),
        ("lhs", lhs),
        ("links", Value::list(rest)),
        ("rhs", take(&mut last, "r").unwrap_or(Value::Null)),
        ("op", take(&mut last, "op").unwrap_or(Value::Null)),
        ("pos", take(&mut last, "pos").unwrap_or(Value::Null)),
    ])
}

pub fn m_process_mcall(r: Value, arg: Value, pos: Value) -> Value {
    obj([("target", r), ("args", Value::list(vec![arg])), ("type", sym("call")), ("pos", pos)])
}

pub fn m_process_add_block(call: Value, block: Value, pos: Value) -> Value {
    if block.is_null() {
        return call;
    }
    let call = if matches!(&call, Value::Object(_)) && get(&call, "target").is_some() {
        call
    } else {
        obj([("target", call), ("args", Value::list(vec![])), ("type", sym("call")), ("pos", pos)])
    };
    set(call, "block", block)
}

/// the block goes to the call right before the `:`: in `a + xs.map` to the right-hand side
fn add_block_last(mut e: Value, block: Value, pos: Value) -> Value {
    if matches!(&e, Value::Object(_)) && get(&e, "target").is_none() {
        if let Some(rhs) = take(&mut e, "rhs") {
            return set(e, "rhs", add_block_last(rhs, block, pos));
        }
    }
    m_process_add_block(e, block, pos)
}

/// `f(1, xs.map: x -> x * 2)`: a block after the last argument belongs to that argument
pub fn m_process_arg_block(args: Value, block: Value, pos: Value) -> Value {
    if block.is_null() {
        return args;
    }
    let mut list = items(args);
    let Some(mut arg) = list.pop() else { return Value::list(list) };
    let v = add_block_last(take(&mut arg, "v").unwrap_or(Value::Null), block, pos);
    list.push(set(arg, "v", v));
    Value::list(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_stack_guard_fits_standard_thread_stack() {
        // Default worker/Windows stacks are 1-2 MiB; a 4 MiB stack guard triggers SIGSEGV before too_deep.
        assert!(
            MAX_STACK <= 512 << 10,
            "MAX_STACK ({} bytes) exceeds 512 KiB safe limit for 1-2 MiB thread stacks",
            MAX_STACK
        );
        assert!(
            MAX_STACK_JSON <= 512 << 10,
            "MAX_STACK_JSON ({} bytes) exceeds 512 KiB safe limit for 1-2 MiB thread stacks",
            MAX_STACK_JSON
        );
        // Actually run deep parses on a 1 MiB stack thread to prove too_deep triggers cleanly without SIGSEGV.
        let handle = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let deep_json = "[".repeat(4000) + &"]".repeat(4000);
                assert!(crate::parser::parse_json(&deep_json).is_err());
                let deep_hotel = "(".repeat(4000) + &")".repeat(4000);
                assert!(crate::parser::parse_hotel(&deep_hotel).is_err());
            })
            .expect("spawn 1 MiB thread");
        handle.join().expect("1 MiB thread must not overflow stack");
    }
}
