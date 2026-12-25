//! POSIX extended regular expressions, as macOS's regcomp and regexec do them in
//! the C locale: bytes, not characters; the leftmost longest match; subexpressions leftmost longest
//! in order; an escaped character is that character (`\s` is `s`); `[[:<:]]` and `[[:>:]]` are
//! word boundaries. The match is found with an NFA (no backtracking), the subexpressions only when
//! asked for, by dissecting the match (as the BSD engine does).

use std::collections::HashMap;
use std::rc::Rc;

/// the flags of regcomp (macOS values); REG_EXTENDED is always on
pub const ICASE: i64 = 2;
pub const NEWLINE: i64 = 8;

const EMPTY: &str = "empty (sub)expression";
const BADRPT: &str = "repetition-operator operand invalid";
const EPAREN: &str = "parentheses not balanced";
const EBRACE: &str = "braces not balanced";
const EBRACK: &str = "brackets ([ ]) not balanced";
const BADBR: &str = "invalid repetition count(s)";
const ERANGE: &str = "invalid character range";
const ECTYPE: &str = "invalid character class";
const ECOLLATE: &str = "invalid collating element";
const EESCAPE: &str = "trailing backslash (\\)";
const DUPMAX: usize = 255;

type ByteSet = Box<[bool; 256]>;

#[derive(Clone)]
enum Node {
    Empty,
    Set(usize), // index into sets
    Bol,
    Eol,
    Bow,
    Eow,
    Cat(usize, usize),
    Alt(Vec<usize>),
    Group(usize, usize), // subexpression number (from 1), node
    Star(usize),
    Plus(usize),
    Quest(usize),
}

#[derive(Clone, Copy)]
enum Inst {
    Byte(usize),
    Split(usize, usize),
    Jmp(usize),
    Bol,
    Eol,
    Bow,
    Eow,
    Match,
}

pub struct Regex {
    nodes: Vec<Node>,
    sets: Vec<ByteSet>,
    root: usize,
    prog: Vec<Inst>,
    newline: bool,
    /// per node: it has subexpressions in it
    has_groups: Vec<bool>,
    /// how many subexpressions (groups) the pattern has
    pub nsub: usize,
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

// ---- parsing ----

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    nodes: Vec<Node>,
    sets: Vec<ByteSet>,
    nsub: usize,
    icase: bool,
    newline: bool,
}

fn is_rep(s: &[u8], i: usize) -> bool {
    match s.get(i) {
        Some(b'*' | b'+' | b'?') => true,
        Some(b'{') => s.get(i + 1).is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// a class of characters, `[:name:]`, and whether a byte is in it
type Class = (&'static str, fn(u8) -> bool);
const CLASSES: &[Class] = &[
    ("alnum", |c| c.is_ascii_alphanumeric()),
    ("alpha", |c| c.is_ascii_alphabetic()),
    ("blank", |c| c == b' ' || c == b'\t'),
    ("cntrl", |c| c.is_ascii_control()),
    ("digit", |c| c.is_ascii_digit()),
    ("graph", |c| c.is_ascii_graphic()),
    ("lower", |c| c.is_ascii_lowercase()),
    ("print", |c| c.is_ascii_graphic() || c == b' '),
    ("punct", |c| c.is_ascii_punctuation()),
    ("space", |c| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)),
    ("upper", |c| c.is_ascii_uppercase()),
    ("xdigit", |c| c.is_ascii_hexdigit()),
];

/// the names of characters a [. .] may use (cname.h of the BSD regex)
const CNAMES: &[(&str, u8)] = &[
    ("NUL", 0), ("tab", b'\t'), ("newline", b'\n'), ("vertical-tab", 0x0b), ("form-feed", 0x0c),
    ("carriage-return", b'\r'), ("space", b' '), ("exclamation-mark", b'!'), ("quotation-mark", b'"'),
    ("number-sign", b'#'), ("dollar-sign", b'$'), ("percent-sign", b'%'), ("ampersand", b'&'),
    ("apostrophe", b'\''), ("left-parenthesis", b'('), ("right-parenthesis", b')'), ("asterisk", b'*'),
    ("plus-sign", b'+'), ("comma", b','), ("hyphen", b'-'), ("hyphen-minus", b'-'), ("period", b'.'),
    ("full-stop", b'.'), ("slash", b'/'), ("solidus", b'/'), ("zero", b'0'), ("one", b'1'), ("two", b'2'),
    ("three", b'3'), ("four", b'4'), ("five", b'5'), ("six", b'6'), ("seven", b'7'), ("eight", b'8'),
    ("nine", b'9'), ("colon", b':'), ("semicolon", b';'), ("less-than-sign", b'<'), ("equals-sign", b'='),
    ("greater-than-sign", b'>'), ("question-mark", b'?'), ("commercial-at", b'@'),
    ("left-square-bracket", b'['), ("backslash", b'\\'), ("reverse-solidus", b'\\'),
    ("right-square-bracket", b']'), ("circumflex", b'^'), ("circumflex-accent", b'^'),
    ("underscore", b'_'), ("low-line", b'_'), ("grave-accent", b'`'), ("left-brace", b'{'),
    ("left-curly-bracket", b'{'), ("vertical-line", b'|'), ("right-brace", b'}'),
    ("right-curly-bracket", b'}'), ("tilde", b'~'), ("DEL", 0x7f),
];

impl<'a> Parser<'a> {
    fn add(&mut self, n: Node) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            return true;
        }
        false
    }
    fn set(&mut self, mut set: ByteSet) -> usize {
        if self.icase {
            for c in b'a'..=b'z' {
                let u = c.to_ascii_uppercase();
                let either = set[c as usize] || set[u as usize];
                set[c as usize] = either;
                set[u as usize] = either;
            }
        }
        self.sets.push(set);
        let n = self.sets.len() - 1;
        self.add(Node::Set(n))
    }
    fn literal(&mut self, c: u8) -> usize {
        let mut set = Box::new([false; 256]);
        set[c as usize] = true;
        self.set(set)
    }

    fn cat(&mut self, items: Vec<usize>) -> usize {
        let mut it = items.into_iter().rev();
        let mut n = it.next().unwrap_or_else(|| self.add(Node::Empty));
        for a in it {
            n = self.add(Node::Cat(a, n));
        }
        n
    }

    /// branches separated by `|`, up to stop
    fn ere(&mut self, stop: Option<u8>) -> Result<usize, &'static str> {
        let mut alts = vec![];
        loop {
            let mut items = vec![];
            while let Some(c) = self.peek() {
                if c == b'|' || Some(c) == stop {
                    break;
                }
                items.push(self.exp()?);
            }
            if items.is_empty() {
                return Err(EMPTY);
            }
            alts.push(self.cat(items));
            if !self.eat(b'|') {
                break;
            }
        }
        if alts.len() == 1 {
            return Ok(alts[0]);
        }
        Ok(self.add(Node::Alt(alts)))
    }

    /// an atom and its repetition
    fn exp(&mut self) -> Result<usize, &'static str> {
        let c = self.peek().unwrap();
        self.i += 1;
        let mut anchor = false;
        let atom = match c {
            b'(' => {
                if self.peek().is_none() {
                    return Err(EPAREN);
                }
                self.nsub += 1;
                let n = self.nsub;
                let inner = if self.peek() == Some(b')') { self.add(Node::Empty) } else { self.ere(Some(b')'))? };
                if !self.eat(b')') {
                    return Err(EPAREN);
                }
                self.add(Node::Group(n, inner))
            }
            b'^' => {
                anchor = true;
                self.add(Node::Bol)
            }
            b'$' => {
                anchor = true;
                self.add(Node::Eol)
            }
            b'*' | b'+' | b'?' => return Err(BADRPT),
            b'{' if self.peek().is_some_and(|c| c.is_ascii_digit()) => return Err(BADRPT),
            b'.' => {
                let mut set = Box::new([true; 256]);
                if self.newline {
                    set[b'\n' as usize] = false;
                }
                self.set(set)
            }
            b'[' => self.bracket()?,
            b'\\' => {
                let Some(c) = self.peek() else { return Err(EESCAPE) };
                self.i += 1;
                self.literal(c)
            }
            c => self.literal(c),
        };
        if !is_rep(self.s, self.i) {
            return Ok(atom);
        }
        if anchor {
            return Err(BADRPT);
        }
        let c = self.peek().unwrap();
        self.i += 1;
        let node = match c {
            b'*' => self.add(Node::Star(atom)),
            b'+' => self.add(Node::Plus(atom)),
            b'?' => self.add(Node::Quest(atom)),
            _ => {
                let min = self.count()?;
                let max = if self.eat(b',') {
                    if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        let max = self.count()?;
                        if min > max {
                            return Err(BADBR);
                        }
                        Some(max)
                    } else {
                        None
                    }
                } else {
                    Some(min)
                };
                if !self.eat(b'}') {
                    while self.peek().is_some_and(|c| c != b'}') {
                        self.i += 1;
                    }
                    return Err(if self.peek().is_none() { EBRACE } else { BADBR });
                }
                self.repeat(atom, min, max)
            }
        };
        if is_rep(self.s, self.i) {
            return Err(BADRPT);
        }
        Ok(node)
    }

    fn count(&mut self) -> Result<usize, &'static str> {
        let mut n = 0usize;
        while let Some(c) = self.peek().filter(|c| c.is_ascii_digit()) {
            n = n.saturating_mul(10).saturating_add((c - b'0') as usize);
            self.i += 1;
        }
        if n > DUPMAX {
            return Err("maximum repetition exceeds 255");
        }
        Ok(n)
    }

    /// a copy of a node with new nodes (they are memoized by number when dissecting)
    fn copy(&mut self, n: usize) -> usize {
        let node = match self.nodes[n].clone() {
            Node::Cat(a, b) => Node::Cat(self.copy(a), self.copy(b)),
            Node::Alt(v) => Node::Alt(v.into_iter().map(|a| self.copy(a)).collect()),
            Node::Group(g, a) => Node::Group(g, self.copy(a)),
            Node::Star(a) => Node::Star(self.copy(a)),
            Node::Plus(a) => Node::Plus(self.copy(a)),
            Node::Quest(a) => Node::Quest(self.copy(a)),
            n => n,
        };
        self.add(node)
    }

    /// atom{min,max}, max None for no limit
    fn repeat(&mut self, atom: usize, min: usize, max: Option<usize>) -> usize {
        match (min, max) {
            (0, Some(0)) => return self.add(Node::Empty),
            (0, None) => return self.add(Node::Star(atom)),
            (1, None) => return self.add(Node::Plus(atom)),
            (0, Some(1)) => return self.add(Node::Quest(atom)),
            (1, Some(1)) => return atom,
            _ => {}
        }
        let mut items = vec![];
        let mut first = Some(atom);
        let mut next = |p: &mut Parser| first.take().unwrap_or_else(|| p.copy(atom));
        let fixed = if max.is_none() { min - 1 } else { min };
        for _ in 0..fixed {
            items.push(next(self));
        }
        match max {
            None => {
                let a = next(self);
                items.push(self.add(Node::Plus(a)));
            }
            Some(max) if max > min => {
                // the optional ones nest: (x(x(x)?)?)?
                let mut opt = None;
                for _ in min..max {
                    let a = next(self);
                    let inner = match opt {
                        None => a,
                        Some(o) => self.add(Node::Cat(a, o)),
                    };
                    opt = Some(self.add(Node::Quest(inner)));
                }
                items.push(opt.unwrap());
            }
            _ => {}
        }
        self.cat(items)
    }

    /// a bracket expression, after its `[`
    fn bracket(&mut self) -> Result<usize, &'static str> {
        let rest = &self.s[self.i..];
        if rest.starts_with(b"[:<:]]") {
            self.i += 6;
            return Ok(self.add(Node::Bow));
        }
        if rest.starts_with(b"[:>:]]") {
            self.i += 6;
            return Ok(self.add(Node::Eow));
        }
        let mut set = Box::new([false; 256]);
        let neg = self.eat(b'^');
        if self.eat(b']') {
            set[b']' as usize] = true;
        } else if self.eat(b'-') {
            set[b'-' as usize] = true;
        }
        while let Some(c) = self.peek() {
            if c == b']' || (c == b'-' && self.s.get(self.i + 1) == Some(&b']')) {
                break;
            }
            self.term(&mut set)?;
        }
        if self.eat(b'-') {
            set[b'-' as usize] = true;
        }
        if !self.eat(b']') {
            return Err(EBRACK);
        }
        if neg {
            // icase first, as negating [a] must leave out A too
            if self.icase {
                for c in b'a'..=b'z' {
                    let u = c.to_ascii_uppercase();
                    let either = set[c as usize] || set[u as usize];
                    set[c as usize] = either;
                    set[u as usize] = either;
                }
            }
            for b in set.iter_mut() {
                *b = !*b;
            }
            if self.newline {
                set[b'\n' as usize] = false;
            }
        }
        Ok(self.set(set))
    }

    fn term(&mut self, set: &mut [bool; 256]) -> Result<(), &'static str> {
        let c = self.peek().unwrap();
        let next = self.s.get(self.i + 1).copied();
        if c == b'[' && next == Some(b':') {
            self.i += 2;
            let start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                self.i += 1;
            }
            let name = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
            let Some((_, f)) = CLASSES.iter().find(|(n, _)| *n == name) else { return Err(ECTYPE) };
            if !(self.eat(b':') && self.eat(b']')) {
                return Err(ECTYPE);
            }
            for b in 0..=255u8 {
                if f(b) {
                    set[b as usize] = true;
                }
            }
            return Ok(());
        }
        if c == b'[' && next == Some(b'=') {
            self.i += 2;
            let e = self.coll_elem(b'=')?;
            set[e as usize] = true;
            return Ok(());
        }
        if c == b'-' {
            return Err(ERANGE);
        }
        let start = self.symbol()?;
        if self.peek() == Some(b'-') && self.s.get(self.i + 1).is_some_and(|c| *c != b']') {
            self.i += 1;
            let end = if self.eat(b'-') { b'-' } else { self.symbol()? };
            if start > end {
                return Err(ERANGE);
            }
            for b in start..=end {
                set[b as usize] = true;
            }
        } else {
            set[start as usize] = true;
        }
        Ok(())
    }

    fn symbol(&mut self) -> Result<u8, &'static str> {
        if self.peek() == Some(b'[') && self.s.get(self.i + 1) == Some(&b'.') {
            self.i += 2;
            return self.coll_elem(b'.');
        }
        let Some(c) = self.peek() else { return Err(EBRACK) };
        self.i += 1;
        Ok(c)
    }

    /// a collating element up to `end]`: one character, or the name of one
    fn coll_elem(&mut self, end: u8) -> Result<u8, &'static str> {
        let start = self.i;
        while self.i < self.s.len() && !(self.s[self.i] == end && self.s.get(self.i + 1) == Some(&b']')) {
            self.i += 1;
        }
        if self.i >= self.s.len() {
            return Err(EBRACK);
        }
        let name = &self.s[start..self.i];
        self.i += 2;
        if name.len() == 1 {
            return Ok(name[0]);
        }
        match CNAMES.iter().find(|(n, _)| n.as_bytes() == name) {
            Some((_, c)) => Ok(*c),
            None => Err(ECOLLATE),
        }
    }
}

// ---- compiling to an NFA ----

fn compile(nodes: &[Node], n: usize, prog: &mut Vec<Inst>) {
    match &nodes[n] {
        Node::Empty => {}
        Node::Set(s) => prog.push(Inst::Byte(*s)),
        Node::Bol => prog.push(Inst::Bol),
        Node::Eol => prog.push(Inst::Eol),
        Node::Bow => prog.push(Inst::Bow),
        Node::Eow => prog.push(Inst::Eow),
        Node::Cat(a, b) => {
            compile(nodes, *a, prog);
            compile(nodes, *b, prog);
        }
        Node::Group(_, a) => compile(nodes, *a, prog),
        Node::Alt(v) => {
            let mut jumps = vec![];
            for (k, a) in v.iter().enumerate() {
                if k + 1 < v.len() {
                    let split = prog.len();
                    prog.push(Inst::Split(split + 1, 0));
                    compile(nodes, *a, prog);
                    jumps.push(prog.len());
                    prog.push(Inst::Jmp(0));
                    let next = prog.len();
                    prog[split] = Inst::Split(split + 1, next);
                } else {
                    compile(nodes, *a, prog);
                }
            }
            let end = prog.len();
            for j in jumps {
                prog[j] = Inst::Jmp(end);
            }
        }
        Node::Star(a) => {
            let split = prog.len();
            prog.push(Inst::Split(split + 1, 0));
            compile(nodes, *a, prog);
            prog.push(Inst::Jmp(split));
            let end = prog.len();
            prog[split] = Inst::Split(split + 1, end);
        }
        Node::Plus(a) => {
            let start = prog.len();
            compile(nodes, *a, prog);
            let split = prog.len();
            prog.push(Inst::Split(start, split + 1));
        }
        Node::Quest(a) => {
            let split = prog.len();
            prog.push(Inst::Split(split + 1, 0));
            compile(nodes, *a, prog);
            let end = prog.len();
            prog[split] = Inst::Split(split + 1, end);
        }
    }
}

/// the text to match, and whether its start is not that of a line (REG_NOTBOL)
#[derive(Clone, Copy)]
struct Subject<'a> {
    s: &'a [u8],
    notbol: bool,
}

impl Regex {
    /// regcomp: the error is regerror's text
    pub fn new(pattern: &[u8], flags: i64) -> Result<Regex, &'static str> {
        // regcomp reads a C string
        let pattern = match pattern.iter().position(|b| *b == 0) {
            Some(n) => &pattern[..n],
            None => pattern,
        };
        let mut p = Parser {
            s: pattern,
            i: 0,
            nodes: vec![],
            sets: vec![],
            nsub: 0,
            icase: flags & ICASE != 0,
            newline: flags & NEWLINE != 0,
        };
        let root = p.ere(None)?;
        if p.i < pattern.len() {
            return Err(EPAREN);
        }
        let mut prog = vec![];
        compile(&p.nodes, root, &mut prog);
        prog.push(Inst::Match);
        let mut has_groups = vec![false; p.nodes.len()];
        for n in 0..p.nodes.len() {
            // a node is always added after the nodes it holds
            has_groups[n] = match &p.nodes[n] {
                Node::Group(..) => true,
                Node::Cat(a, b) => has_groups[*a] || has_groups[*b],
                Node::Alt(v) => v.iter().any(|a| has_groups[*a]),
                Node::Star(a) | Node::Plus(a) | Node::Quest(a) => has_groups[*a],
                _ => false,
            };
        }
        Ok(Regex { nodes: p.nodes, sets: p.sets, root, prog, newline: p.newline, has_groups, nsub: p.nsub })
    }

    fn assert_at(&self, inst: Inst, on: Subject, pos: usize) -> bool {
        let Subject { s, notbol } = on;
        match inst {
            Inst::Bol => (pos == 0 && !notbol) || (self.newline && pos > 0 && s[pos - 1] == b'\n'),
            Inst::Eol => pos == s.len() || (self.newline && s[pos] == b'\n'),
            Inst::Bow => pos < s.len() && is_word(s[pos]) && (pos == 0 || !is_word(s[pos - 1])),
            Inst::Eow => pos > 0 && is_word(s[pos - 1]) && (pos == s.len() || !is_word(s[pos])),
            _ => false,
        }
    }

    /// the threads at pc, and those it leads to without reading, at pos
    fn add(&self, list: &mut Vec<(usize, usize)>, mark: &mut [usize], pc: usize, origin: usize, on: Subject, pos: usize) {
        let mut todo = vec![pc];
        while let Some(pc) = todo.pop() {
            if mark[pc] == pos + 1 {
                continue;
            }
            mark[pc] = pos + 1;
            match self.prog[pc] {
                Inst::Jmp(to) => todo.push(to),
                Inst::Split(a, b) => {
                    todo.push(b);
                    todo.push(a);
                }
                i @ (Inst::Bol | Inst::Eol | Inst::Bow | Inst::Eow) => {
                    if self.assert_at(i, on, pos) {
                        todo.push(pc + 1);
                    }
                }
                Inst::Byte(_) | Inst::Match => list.push((pc, origin)),
            }
        }
    }

    /// the leftmost longest match in s, as byte offsets
    fn search(&self, s: &[u8], notbol: bool) -> Option<(usize, usize)> {
        let on = Subject { s, notbol };
        let mut mark = vec![0usize; self.prog.len()];
        let mut clist: Vec<(usize, usize)> = vec![];
        let mut nlist: Vec<(usize, usize)> = vec![];
        let mut best: Option<(usize, usize)> = None;
        for pos in 0..=s.len() {
            if best.is_none() {
                self.add(&mut clist, &mut mark, 0, pos, on, pos);
            }
            for &(pc, origin) in &clist {
                if let Inst::Match = self.prog[pc] {
                    let better = match best {
                        None => true,
                        Some((o, e)) => origin < o || (origin == o && pos > e),
                    };
                    if better {
                        best = Some((origin, pos));
                    }
                }
            }
            if let Some((o, _)) = best {
                clist.retain(|t| t.1 <= o);
            }
            if pos == s.len() || (clist.is_empty() && best.is_some()) {
                break;
            }
            nlist.clear();
            for &(pc, origin) in &clist {
                if let Inst::Byte(set) = self.prog[pc] {
                    if self.sets[set][s[pos] as usize] {
                        self.add(&mut nlist, &mut mark, pc + 1, origin, on, pos + 1);
                    }
                }
            }
            std::mem::swap(&mut clist, &mut nlist);
        }
        best
    }

    /// regexec: the match and its subexpressions as byte offsets in s, from `from` on (where `^`
    /// matches only when from is 0); an unset subexpression is None; with groups false only the
    /// match itself
    pub fn exec(&self, s: &[u8], from: usize, groups: bool) -> Option<Vec<Option<(usize, usize)>>> {
        // regexec reads a C string
        let s = match s.iter().position(|b| *b == 0) {
            Some(n) => &s[..n],
            None => s,
        };
        let from = from.min(s.len());
        let sub = &s[from..];
        let (b, e) = self.search(sub, from > 0)?;
        let mut caps = vec![None; if groups { self.nsub + 1 } else { 1 }];
        caps[0] = Some((b, e));
        if groups && self.nsub > 0 {
            let mut d = Dissect { re: self, on: Subject { s: sub, notbol: from > 0 }, hi: e, memo: HashMap::default(), caps: &mut caps };
            d.dissect(self.root, b, e);
        }
        Some(caps.into_iter().map(|c| c.map(|(b, e)| (b + from, e + from))).collect())
    }
}

// ---- subexpressions ----

/// end positions, ascending
type Ends = Rc<Vec<usize>>;

struct Dissect<'a> {
    re: &'a Regex,
    on: Subject<'a>,
    hi: usize,
    memo: HashMap<(usize, usize), Ends, crate::collections::NumHash>,
    caps: &'a mut Vec<Option<(usize, usize)>>,
}

impl Dissect<'_> {
    /// where node can end when it starts at i (up to hi)
    fn ends(&mut self, n: usize, i: usize) -> Ends {
        if let Some(b) = self.memo.get(&(n, i)) {
            return b.clone();
        }
        let res: Ends = match &self.re.nodes[n] {
            Node::Empty => Rc::new(vec![i]),
            Node::Set(set) => {
                if i < self.hi && self.re.sets[*set][self.on.s[i] as usize] {
                    Rc::new(vec![i + 1])
                } else {
                    Rc::new(vec![])
                }
            }
            Node::Bol | Node::Eol | Node::Bow | Node::Eow => {
                let inst = match self.re.nodes[n] {
                    Node::Bol => Inst::Bol,
                    Node::Eol => Inst::Eol,
                    Node::Bow => Inst::Bow,
                    _ => Inst::Eow,
                };
                Rc::new(if self.re.assert_at(inst, self.on, i) { vec![i] } else { vec![] })
            }
            Node::Cat(a, b) => {
                let (a, b) = (*a, *b);
                let ea = self.ends(a, i);
                if ea.len() == 1 {
                    self.ends(b, ea[0])
                } else {
                    let mut res = vec![];
                    for &k in ea.iter() {
                        res.extend_from_slice(&self.ends(b, k));
                    }
                    res.sort_unstable();
                    res.dedup();
                    Rc::new(res)
                }
            }
            Node::Alt(v) => {
                let mut res = vec![];
                for a in v.clone() {
                    res.extend_from_slice(&self.ends(a, i));
                }
                res.sort_unstable();
                res.dedup();
                Rc::new(res)
            }
            Node::Group(_, a) => {
                let a = *a;
                self.ends(a, i)
            }
            Node::Quest(a) => {
                let a = *a;
                let mut res = (*self.ends(a, i)).clone();
                if res.first() != Some(&i) {
                    res.insert(0, i);
                }
                Rc::new(res)
            }
            Node::Star(a) | Node::Plus(a) => {
                let (a, star) = (*a, matches!(self.re.nodes[n], Node::Star(_)));
                let mut seen = vec![false; self.hi + 1 - i];
                let mut todo = vec![];
                if star {
                    seen[0] = true;
                }
                for &k in self.ends(a, i).iter() {
                    if !seen[k - i] {
                        seen[k - i] = true;
                        todo.push(k);
                    }
                }
                while let Some(p) = todo.pop() {
                    for &k in self.ends(a, p).iter() {
                        if !seen[k - i] {
                            seen[k - i] = true;
                            todo.push(k);
                        }
                    }
                }
                Rc::new(seen.iter().enumerate().filter(|(_, s)| **s).map(|(k, _)| k + i).collect())
            }
        };
        self.memo.insert((n, i), res.clone());
        res
    }

    fn matches(&mut self, n: usize, i: usize, j: usize) -> bool {
        self.ends(n, i).binary_search(&j).is_ok()
    }

    fn clear_groups(&mut self, n: usize) {
        if !self.re.has_groups[n] {
            return;
        }
        match &self.re.nodes[n] {
            Node::Group(g, a) => {
                self.caps[*g] = None;
                self.clear_groups(*a);
            }
            Node::Cat(a, b) => {
                let (a, b) = (*a, *b);
                self.clear_groups(a);
                self.clear_groups(b);
            }
            Node::Alt(v) => {
                for a in v.clone() {
                    self.clear_groups(a);
                }
            }
            Node::Star(a) | Node::Plus(a) | Node::Quest(a) => self.clear_groups(*a),
            _ => {}
        }
    }

    /// set the subexpressions of node n matching from i to j
    fn dissect(&mut self, n: usize, i: usize, j: usize) {
        if !self.re.has_groups[n] {
            return;
        }
        match self.re.nodes[n].clone() {
            Node::Group(g, a) => {
                self.caps[g] = Some((i, j));
                self.dissect(a, i, j);
            }
            Node::Cat(a, b) => {
                // the first part as long as it can be
                let ea = self.ends(a, i);
                for &k in ea.iter().rev() {
                    if k <= j && self.matches(b, k, j) {
                        self.dissect(a, i, k);
                        self.dissect(b, k, j);
                        return;
                    }
                }
            }
            Node::Alt(v) => {
                for a in v {
                    if self.matches(a, i, j) {
                        self.dissect(a, i, j);
                        return;
                    }
                }
            }
            Node::Quest(a) => {
                if self.matches(a, i, j) {
                    self.dissect(a, i, j);
                }
            }
            Node::Star(a) | Node::Plus(a) => {
                if i == j {
                    if self.matches(a, i, i) {
                        self.dissect(a, i, i);
                    }
                    return;
                }
                // each time the longest that leaves a match for the rest
                let mut p = i;
                while p < j {
                    let ea = self.ends(a, p);
                    let mut next = None;
                    for &k in ea.iter().rev() {
                        if k > p && k <= j && (k == j || self.matches(n, k, j)) {
                            next = Some(k);
                            break;
                        }
                    }
                    let Some(k) = next else { return };
                    // each time round the subexpressions inside start out unset
                    self.clear_groups(a);
                    self.dissect(a, p, k);
                    p = k;
                }
            }
            _ => {}
        }
    }
}
