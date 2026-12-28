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

    /// does a tag, comment or the like start here; a < before anything else is text, as in `a < b`
    #[inline]
    fn is_markup(&self, at: usize) -> bool {
        self.bytes[at] == b'<'
            && self.bytes.get(at + 1).is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!' | b'?' | b'_' | b':' | 128..))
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

    /// quoted attribute value, as it is written: a backslash is no escape in html. An unclosed quote stops
    /// before '>' so the tag still terminates, with `short` any quote does.
    /// Not finding the quote happens once per kind of quote, the next one that opens would be found: linear.
    fn scan_string(&self, start: usize, quote: u8, short: bool) -> (&'a str, usize) {
        let rest = &self.bytes[start..];
        let gt = rest.iter().position(|b| *b == b'>' || *b == quote);
        let close = match gt {
            Some(n) if rest[n] == quote => gt,
            Some(n) if !short => rest[n..].iter().position(|b| *b == quote).map(|m| n + m),
            _ => None,
        };
        if let Some(n) = close {
            return (&self.text[start..start + n], start + n + 1);
        }
        let end = start + gt.unwrap_or(rest.len());
        (&self.text[start..end], end)
    }

    /// the attributes and the end of a tag. When a quote that is not closed took the end of the tag, with a
    /// quote further on, it is scanned again with quotes that stop at '>'; so are all tags after it (`short`),
    /// or this could be done for each of them. None: no '>' before EOF.
    fn scan_tag_end(&self, at: usize, short: &mut bool) -> Option<(Value, bool, usize)> {
        let found = self.scan_attrs_to_gt(at, *short);
        if found.is_some() || *short {
            return found;
        }
        *short = true;
        self.scan_attrs_to_gt(at, true)
    }

    /// scan attributes until '>' or '/>'; returns None if there is none before EOF
    fn scan_attrs_to_gt(&self, mut at: usize, short: bool) -> Option<(Value, bool, usize)> {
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
                let (v, vnext) = match self.bytes.get(at) {
                    Some(&q) if q == b'"' || q == b'\'' => self.scan_string(at + 1, q, short),
                    _ => self.scan_name(at),
                };
                at = vnext;
                Value::str(v)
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
        let mut short = false;
        let mut no_comment_end = false;
        let mut no_cdata_end = false;

        while pos < len {
            let ws_end = self.skip_ws(pos);
            if ws_end == len {
                tokens.push(Value::str(&self.text[pos..]));
                break;
            }
            if !self.is_markup(ws_end) {
                let mut end = ws_end + 1;
                while end < len && !self.is_markup(end) {
                    end += 1;
                }
                tokens.push(Value::str(&self.text[pos..end]));
                pos = end;
                continue;
            }
            if ws_end > pos {
                tokens.push(Value::str(&self.text[pos..ws_end]));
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
                    if let Some((attrs, _, end)) = self.scan_tag_end(p3, &mut short) {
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
                    if let Some((attrs, selfclose, end)) = self.scan_tag_end(p2, &mut short) {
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
            "<div a=\"x>".repeat(10_000),
            "<div a=\"x>".repeat(10_001),
            "<div a='x>\"".repeat(10_001),
            "<div a=\"x> <p b='y>".repeat(10_001),
            "<p>".repeat(10_000) + "<a b=\"" + &"<p c='>".repeat(10_001),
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
