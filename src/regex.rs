//! Regular expressions backed by `fancy-regex`:
//! - Patterns without lookaround or backreferences run directly on Rust's linear-time `regex` engine (immune to ReDoS).
//! - Patterns using lookaround or backreferences run with a bounded `backtrack_limit`, preventing hangs.
//! - Compile size, DFA size, and nesting depth are bounded to prevent OOM and stack overflow on untrusted patterns.

use fancy_regex::RegexBuilder;

/// Legacy numeric flags (macOS regcomp values); string flags `"imsx"` are preferred.
pub const ICASE: i64 = 2;
pub const NEWLINE: i64 = 8;

const MAX_DEPTH: usize = 128;
const MAX_BACKTRACK: usize = 1_000_000;
const MAX_SIZE: usize = 2 * 1024 * 1024;

pub struct Regex {
    re: fancy_regex::Regex,
    /// how many capture groups the pattern has (excluding group 0)
    pub nsub: usize,
}

fn check_depth(pattern: &str) -> Result<(), String> {
    let bytes = pattern.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    let mut class_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if class_depth > 0 {
            if b == b'[' && bytes.get(i + 1) == Some(&b':') {
                // POSIX class like [:digit:] inside [...]
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b':' && bytes[i + 1] == b']') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            if b == b'[' {
                class_depth += 1;
                if class_depth > MAX_DEPTH {
                    return Err("regular expression nested too deeply".into());
                }
            } else if b == b']' {
                class_depth -= 1;
            }
            i += 1;
            continue;
        }
        match b {
            b'[' => {
                class_depth = 1;
                i += 1;
                if bytes.get(i) == Some(&b'^') {
                    i += 1;
                }
                if bytes.get(i) == Some(&b']') {
                    i += 1;
                }
            }
            b'(' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err("regular expression nested too deeply".into());
                }
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ => i += 1,
        }
    }
    Ok(())
}

impl Regex {
    /// Compile a regex pattern with optional inline flag letters (`i`, `m`, `s`, `x`).
    pub fn new(pattern: &str, flags: &str) -> Result<Regex, String> {
        check_depth(pattern)?;
        let mut prefix = String::new();
        for ch in flags.chars() {
            match ch {
                'i' | 'm' | 's' | 'x' => {
                    if !prefix.contains(ch) {
                        prefix.push(ch);
                    }
                }
                other => return Err(format!("unknown regex flag '{}'", other)),
            }
        }
        let full = if prefix.is_empty() {
            pattern.to_string()
        } else {
            format!("(?{}){}", prefix, pattern)
        };
        let re = RegexBuilder::new(&full)
            .backtrack_limit(MAX_BACKTRACK)
            .delegate_size_limit(MAX_SIZE)
            .delegate_dfa_size_limit(MAX_SIZE)
            .build()
            .map_err(|e| e.to_string())?;
        let nsub = re.captures_len().saturating_sub(1);
        Ok(Regex { re, nsub })
    }

    /// Find the first match at or after byte offset `from` in `s`.
    /// When `groups` is false, only group 0 (the whole match) is returned.
    pub fn exec(&self, s: &str, from: usize, groups: bool) -> Result<Option<Vec<Option<(usize, usize)>>>, String> {
        let from = from.min(s.len());
        if !groups {
            return match self.re.find_from_pos(s, from) {
                Ok(Some(m)) => Ok(Some(vec![Some((m.start(), m.end()))])),
                Ok(None) => Ok(None),
                Err(e) => Err(e.to_string()),
            };
        }
        match self.re.captures_from_pos(s, from) {
            Ok(Some(caps)) => {
                let mut out = Vec::with_capacity(self.nsub + 1);
                for i in 0..=self.nsub {
                    out.push(caps.get(i).map(|m| (m.start(), m.end())));
                }
                Ok(Some(out))
            }
            Ok(None) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Look up the 1-based capture group index for a named group `(?<name>...)`.
    pub fn group_index(&self, name: &str) -> Option<usize> {
        self.re
            .capture_names()
            .enumerate()
            .find_map(|(i, n)| (n == Some(name)).then_some(i))
    }
}
