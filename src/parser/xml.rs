// Linear-time XML/HTML tokenizer producing the token stream expected by modules/html.tl.
// Replaces the generated PEG parser to eliminate O(N^2) backtracking on malformed input
// (unclosed '<', '<!--', '<![CDATA[', quotes, etc.) while keeping the exact token shape.

use crate::collections::Object;
use crate::parser::meta::object_of;
use crate::value::{Str, Value};

#[inline]
fn is_sp(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, bytes: text.as_bytes() }
    }

    #[inline]
    fn skip_ws(&self, mut at: usize) -> usize {
        while at < self.bytes.len() && is_sp(self.bytes[at]) {
            at += 1;
        }
        at
    }

    fn find(&self, from: usize, needle: &str) -> Option<usize> {
        self.text[from..].find(needle).map(|off| from + off)
    }

    fn find_ascii_ci(&self, from: usize, needle_lower: &[u8]) -> Option<usize> {
        let n = needle_lower.len();
        if n == 0 || from + n > self.bytes.len() {
            return None;
        }
        let first = needle_lower[0];
        let mut i = from;
        let last = self.bytes.len() - n;
        while i <= last {
            if self.bytes[i].to_ascii_lowercase() == first
                && self.bytes[i..i + n].iter().zip(needle_lower).all(|(a, b)| a.to_ascii_lowercase() == *b)
            {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    /// tag name or unquoted attribute value: stops at whitespace, '>', or '/>'
    fn scan_name(&self, start: usize) -> (&'a str, usize) {
        let mut at = start;
        while at < self.bytes.len() {
            let b = self.bytes[at];
            if is_sp(b) || b == b'>' || (b == b'/' && self.bytes.get(at + 1) == Some(&b'>')) {
                break;
            }
            at += 1;
        }
        (&self.text[start..at], at)
    }

    /// attribute name: stops at '=', whitespace, '>', or '/>'
    fn scan_aname(&self, start: usize) -> (&'a str, usize) {
        let mut at = start;
        while at < self.bytes.len() {
            let b = self.bytes[at];
            if b == b'=' || is_sp(b) || b == b'>' || (b == b'/' && self.bytes.get(at + 1) == Some(&b'>')) {
                break;
            }
            at += 1;
        }
        (&self.text[start..at], at)
    }

    /// quoted attribute value: supports \" \n \r \t \\ escapes and stops at '>' or EOF without backtracking
    fn scan_string(&self, at: &mut usize, quote: u8) -> Value {
        *at += 1; // skip opening quote
        let start = *at;
        let mut done = start;
        let mut out = String::new();
        while *at < self.bytes.len() {
            let b = self.bytes[*at];
            if b == quote {
                let tail = &self.text[done..*at];
                *at += 1;
                if done == start {
                    return Value::str(tail);
                }
                out.push_str(tail);
                return Value::string(out);
            }
            if b == b'>' {
                // unclosed quote: stop before '>' so the tag still terminates
                let tail = &self.text[done..*at];
                if done == start {
                    return Value::str(tail);
                }
                out.push_str(tail);
                return Value::string(out);
            }
            if b == b'\\' && *at + 1 < self.bytes.len() {
                let esc = match self.bytes[*at + 1] {
                    b'"' => Some('"'),
                    b'n' => Some('\n'),
                    b'r' => Some('\r'),
                    b't' => Some('\t'),
                    b'\\' => Some('\\'),
                    _ => None,
                };
                if let Some(ch) = esc {
                    out.push_str(&self.text[done..*at]);
                    out.push(ch);
                    *at += 2;
                    done = *at;
                    continue;
                }
            }
            *at += 1;
        }
        let tail = &self.text[done..*at];
        if done == start {
            Value::str(tail)
        } else {
            out.push_str(tail);
            Value::string(out)
        }
    }

    /// scan attributes until '>' or '/>'; returns None only if no '>' exists before EOF
    fn scan_attrs_to_gt(&self, mut at: usize) -> Option<(Value, bool, usize)> {
        let mut pairs: Vec<(Str, Value)> = Vec::new();
        loop {
            at = self.skip_ws(at);
            if at >= self.bytes.len() {
                return None;
            }
            let b = self.bytes[at];
            if b == b'>' {
                return Some((Value::Object(Object::from_pairs(pairs)), false, at + 1));
            }
            if b == b'/' {
                let after = self.skip_ws(at + 1);
                if after < self.bytes.len() && self.bytes[after] == b'>' {
                    return Some((Value::Object(Object::from_pairs(pairs)), true, after + 1));
                }
                at += 1;
                continue;
            }
            if b == b'=' {
                at += 1;
                continue;
            }
            let (k, next) = self.scan_aname(at);
            if k.is_empty() {
                at += 1;
                continue;
            }
            at = self.skip_ws(next);
            let val = if at < self.bytes.len() && self.bytes[at] == b'=' {
                at = self.skip_ws(at + 1);
                if at < self.bytes.len() && (self.bytes[at] == b'"' || self.bytes[at] == b'\'') {
                    let q = self.bytes[at];
                    self.scan_string(&mut at, q)
                } else {
                    let (v, vnext) = self.scan_name(at);
                    at = vnext;
                    Value::str(v)
                }
            } else {
                Value::Null
            };
            pairs.push((Str::sym(k), val));
        }
    }

    fn tokenize(&self) -> Value {
        let mut tokens: Vec<Value> = Vec::new();
        let len = self.bytes.len();
        let mut pos = 0;
        let mut no_gt = false;
        let mut no_comment_end = false;
        let mut no_cdata_end = false;

        while pos < len {
            let ws_end = self.skip_ws(pos);
            if ws_end == len {
                break;
            }
            if self.bytes[ws_end] != b'<' {
                let end = self.find(ws_end, "<").unwrap_or(len);
                tokens.push(Value::str(&self.text[pos..end]));
                pos = end;
                continue;
            }
            pos = ws_end;

            // 1. CDATA: <![CDATA[ ... ]]>
            if !no_cdata_end && self.text[pos..].starts_with("<![CDATA[") {
                if let Some(end) = self.find(pos + 9, "]]>") {
                    tokens.push(Value::str(&self.text[pos + 9..end]));
                    pos = end + 3;
                    continue;
                }
                no_cdata_end = true;
            }

            // 2. Comment: <!-- ... -->
            if !no_comment_end {
                let p1 = self.skip_ws(pos + 1);
                if self.bytes.get(p1) == Some(&b'!') {
                    let p2 = self.skip_ws(p1 + 1);
                    if self.bytes[p2..].starts_with(b"--") {
                        if let Some(end) = self.find(p2 + 2, "-->") {
                            tokens.push(Value::Null);
                            pos = end + 3;
                            continue;
                        }
                        no_comment_end = true;
                    }
                }
            }

            // 3. Close / style / script / open / selfclose tag
            if !no_gt {
                let p1 = self.skip_ws(pos + 1);
                if self.bytes.get(p1) == Some(&b'/') {
                    let p2 = self.skip_ws(p1 + 1);
                    let (name, p3) = self.scan_name(p2);
                    if let Some((attrs, _, end)) = self.scan_attrs_to_gt(p3) {
                        tokens.push(object_of([
                            ("attrs", attrs),
                            ("name", Value::str(name)),
                            ("type", Value::str("close")),
                        ]));
                        pos = end;
                        continue;
                    }
                    no_gt = true;
                } else {
                    let (name, p2) = self.scan_name(p1);
                    if let Some((attrs, selfclose, end)) = self.scan_attrs_to_gt(p2) {
                        if !selfclose && (name.eq_ignore_ascii_case("style") || name.eq_ignore_ascii_case("script")) {
                            let pat = if name.eq_ignore_ascii_case("style") { b"</style" as &[u8] } else { b"</script" };
                            let content_end = self.find_ascii_ci(end, pat).unwrap_or(len);
                            tokens.push(object_of([
                                ("attrs", attrs),
                                ("content", Value::str(&self.text[end..content_end])),
                                ("name", Value::str(name)),
                                ("type", Value::str("open")),
                            ]));
                            pos = content_end;
                            continue;
                        }
                        let ty = if selfclose { "selfclose" } else { "open" };
                        tokens.push(object_of([
                            ("attrs", attrs),
                            ("name", Value::str(name)),
                            ("type", Value::str(ty)),
                        ]));
                        pos = end;
                        continue;
                    }
                    no_gt = true;
                }
            }

            // 4. Unknown: consume '<' and any following non-'<' non-'>' bytes
            pos += 1;
            while pos < len && self.bytes[pos] != b'<' && self.bytes[pos] != b'>' {
                pos += 1;
            }
            tokens.push(Value::Null);
        }

        Value::list(tokens)
    }
}

pub fn parse(text: &str) -> Value {
    Scanner::new(text).tokenize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn xml_tokenizer_is_linear_on_adversarial_inputs() {
        for input in [
            "<".repeat(50_000),
            "<!--".repeat(25_000),
            "<![CDATA[".repeat(10_000),
            "<div a=\"x".repeat(10_000),
            "<a / ".repeat(10_000) + ">",
            "<".repeat(50_000) + ">",
        ] {
            let start = Instant::now();
            let _ = parse(&input);
            let elapsed = start.elapsed();
            assert!(elapsed.as_millis() < 200, "xml::parse took {:?} on {} bytes", elapsed, input.len());
        }
    }
}
