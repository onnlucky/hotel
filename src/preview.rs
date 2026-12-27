// Previews: a value written short, as hotel code, for error messages; and "did you mean"
// suggestions for names that are not known.

use crate::collections::Object;
use crate::heap::Gc;
use crate::value::{Str, Sym, Value};
use crate::vm::Class;
use crate::vm::Vm;

const PREVIEW_MAX: usize = 40;

struct Preview {
    buf: Vec<u8>,
    full: bool,
    max: usize,
}

impl Preview {
    fn write(&mut self, s: &[u8]) {
        for b in s {
            if self.buf.len() >= self.max {
                self.full = true;
                return;
            }
            self.buf.push(*b);
        }
    }
    fn str(&mut self, s: &str) {
        self.write(s.as_bytes())
    }
    fn string(&mut self, s: &str) {
        self.str("\"");
        for b in s.bytes() {
            if self.full {
                break;
            }
            match b {
                b'\n' => self.str("\\n"),
                b'\t' => self.str("\\t"),
                b'"' => self.str("\\\""),
                b'\\' => self.str("\\\\"),
                b => self.write(&[b]),
            }
        }
        self.str("\"");
    }
    fn list(&mut self, open: &str, close: &str, items: &[Value], depth: usize) {
        self.str(open);
        for (i, v) in items.iter().enumerate() {
            if self.full {
                break;
            }
            if i > 0 {
                self.str(", ");
            }
            self.value(v, depth + 1);
        }
        self.str(close);
    }
    fn key(&mut self, k: &Value, depth: usize) {
        if let Value::Str(s) = k {
            let t = s.as_str();
            let name = !t.is_empty()
                && !t.as_bytes()[0].is_ascii_digit()
                && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'$');
            if name {
                self.str(t)
            } else {
                self.string(t)
            }
            return;
        }
        self.value(k, depth + 1);
    }
    fn map(&mut self, entries: &[(Value, Value)], depth: usize) {
        if entries.is_empty() {
            self.str("[=]");
            return;
        }
        self.str("[");
        for (i, (k, v)) in entries.iter().enumerate() {
            if self.full {
                break;
            }
            if i > 0 {
                self.str(", ");
            }
            self.key(k, depth);
            self.str("=");
            self.value(v, depth + 1);
        }
        self.str("]");
    }
    fn value(&mut self, v: &Value, depth: usize) {
        if self.full {
            return;
        }
        if depth > 3 {
            self.str("...");
            return;
        }
        match v {
            Value::Undef(_) | Value::Unknown => self.str("undefined"),
            Value::Str(s) => self.string(s.as_str()),
            Value::List(l) => self.list("[", "]", &l.items, depth),
            Value::MList(l) => {
                let items = l.items.borrow().clone();
                self.list("*[", "]", &items, depth)
            }
            Value::Set(s) => {
                if s.table.is_empty() {
                    self.str("[||]");
                    return;
                }
                let items: Vec<Value> = s.table.iter().map(|e| e.0.clone()).collect();
                self.list("[|", "|]", &items, depth)
            }
            Value::MSet(s) => {
                let items: Vec<Value> = s.table.borrow().iter().map(|e| e.0.clone()).collect();
                if items.is_empty() {
                    self.str("*[||]");
                    return;
                }
                self.list("*[|", "|]", &items, depth)
            }
            Value::Map(m) => {
                let entries: Vec<(Value, Value)> = m.table.iter().cloned().collect();
                self.map(&entries, depth)
            }
            Value::MMap(m) => {
                self.str("*");
                let entries: Vec<(Value, Value)> = m.table.borrow().iter().cloned().collect();
                self.map(&entries, depth)
            }
            Value::Object(o) => {
                let mut pairs = o.pairs();
                pairs.retain(|(k, _)| k.as_str() != "class");
                pairs.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
                self.str("{");
                for (i, (k, v)) in pairs.iter().enumerate() {
                    if self.full {
                        break;
                    }
                    if i > 0 {
                        self.str(", ");
                    }
                    self.key(&Value::Str(k.clone()), depth);
                    self.str("=");
                    self.value(v, depth + 1);
                }
                self.str("}");
            }
            Value::UObject(o) => {
                if o.cls.mutable {
                    self.str("*");
                }
                self.str(o.cls.name.as_str());
                self.str("(");
                for (i, (k, v)) in o.visible().iter().enumerate() {
                    if self.full {
                        break;
                    }
                    if i > 0 {
                        self.str(", ");
                    }
                    self.key(&Value::Str(k.clone()), depth);
                    self.str("=");
                    match v {
                        Some(v) => self.value(v, depth + 1),
                        None => self.str("undefined"),
                    }
                }
                self.str(")");
            }
            Value::UClass(c) => {
                self.str("class ");
                self.str(c.name.as_str());
            }
            Value::Closure(c) => match c.code.name() {
                Some(n) if !n.is_empty() => {
                    self.str("function ");
                    self.str(n.as_str())
                }
                _ => self.str("a function"),
            },
            Value::Native(n) => {
                self.str("function ");
                self.str(n.name.as_str())
            }
            Value::Float(f) => self.str(&crate::number::float_code(*f)),
            Value::Int(_) | Value::Big(_) | Value::Dec(_) | Value::Bool(_) | Value::Null => {
                self.str(&crate::print::tl_str(v))
            }
            v => {
                self.str("<");
                self.str(v.kind_name());
                self.str(">")
            }
        }
    }
}

pub fn preview(v: &Value) -> String {
    preview_upto(v, PREVIEW_MAX)
}

/// cut at about max bytes
pub fn preview_upto(v: &Value, max: usize) -> String {
    let mut p = Preview { buf: Vec::with_capacity(64), full: false, max };
    p.value(v, 0);
    if p.full {
        p.buf.extend_from_slice(b"...");
    }
    String::from_utf8_lossy(&p.buf).into_owned()
}

// ---- did you mean ----

fn name_distance(a: &[u8], b: &[u8]) -> usize {
    let (n, m) = (a.len(), b.len());
    if n > 60 || m > 60 {
        return 99;
    }
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut best = d[i - 1][j - 1] + cost;
            best = best.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[n][m]
}

pub struct Suggest {
    name: String,
    best: Option<String>,
    distance: usize,
}

impl Suggest {
    pub fn new(name: &str) -> Suggest {
        Suggest { name: name.to_string(), best: None, distance: 99 }
    }
    pub fn add_value(&mut self, v: &Value) {
        if let Value::Str(s) = v {
            self.add(s.as_str())
        }
    }
    pub fn add(&mut self, c: &str) {
        if c.is_empty() || self.name.is_empty() {
            return;
        }
        if c.starts_with('_') && !self.name.starts_with('_') {
            return;
        }
        if c == self.name {
            return;
        }
        if c.eq_ignore_ascii_case(&self.name) {
            self.best = Some(c.to_string());
            self.distance = 0;
            return;
        }
        let (n, m) = (self.name.len(), c.len());
        let max = if n <= 2 {
            0
        } else if n <= 4 {
            1
        } else {
            2
        };
        if n.abs_diff(m) > max {
            return;
        }
        let d = name_distance(self.name.as_bytes(), c.as_bytes());
        if d <= max && d < self.distance {
            self.best = Some(c.to_string());
            self.distance = d;
        }
    }
    pub fn text(&self) -> String {
        match &self.best {
            Some(b) => format!("; did you mean '{}'?", b),
            None => String::new(),
        }
    }
}

fn names_add_object(res: &mut Vec<(Str, &'static str)>, o: &Object, kind: &'static str) {
    for (k, _) in o.pairs() {
        if !res.iter().any(|(n, _)| n.as_str() == k.as_str()) {
            res.push((k, kind));
        }
    }
}

fn names_add_class(res: &mut Vec<(Str, &'static str)>, cls: &Gc<Class>, kind: &'static str, depth: usize) {
    let mut c = Some(cls.clone());
    let mut depth = depth;
    while let Some(k) = c {
        if depth >= 32 {
            break;
        }
        for m in k.mixins.borrow().iter() {
            match m {
                Value::Class(mc) => names_add_class(res, mc, kind, depth + 1),
                Value::Object(o) => names_add_object(res, o, kind),
                _ => {}
            }
        }
        names_add_object(res, &k.methods.borrow(), kind);
        c = k.superclass.clone();
        depth += 1;
    }
}

fn names_add_userclass_one(res: &mut Vec<(Str, &'static str)>, cls: &crate::userclass::UserClass, statics: bool) {
    names_add_object(res, &cls.methods, "method");
    for n in cls.order.iter() {
        if !res.iter().any(|(k, _)| k.as_str() == n.as_str()) {
            res.push((n.clone(), "field"));
        }
    }
    if statics {
        names_add_object(res, &cls.classfields, "static");
    }
}

fn names_add_userclass(res: &mut Vec<(Str, &'static str)>, cls: &crate::userclass::UserClass, statics: bool, _depth: usize) {
    names_add_userclass_one(res, cls, statics);
    for anc in &cls.ancestors {
        names_add_userclass_one(res, anc, statics);
    }
}

/// what can follow `v.`: name and "field", "method" or "static", without calling anything
pub fn names_of(vm: &Vm, v: &Value) -> Vec<(Str, &'static str)> {
    let mut res = vec![];
    match v {
        Value::Object(o) => {
            names_add_object(&mut res, o, "field");
            if let Some(Value::Object(m)) = o.get(&vm.syms.class) {
                names_add_object(&mut res, &m, "method");
            }
        }
        Value::Class(c) => {
            names_add_object(&mut res, &c.statics.borrow(), "static");
            names_add_class(&mut res, c, "method", 0);
        }
        Value::UObject(o) => names_add_userclass(&mut res, &o.cls, false, 0),
        Value::UClass(c) => names_add_userclass(&mut res, c, true, 0),
        v => {
            if let Some(k) = vm.kind_of(v) {
                if let Some(m) = k.klass.borrow().as_ref() {
                    names_add_object(&mut res, m, "method");
                    if let Some(Value::Object(mm)) = m.get(&vm.syms.class) {
                        names_add_object(&mut res, &mm, "method");
                    }
                }
                if let Some(c) = k.cls.borrow().as_ref() {
                    names_add_class(&mut res, c, "method", 0);
                }
            }
        }
    }
    res
}

/// "; did you mean 'x'?" for a member name of a value that is not there
pub fn suggest_member(vm: &Vm, target: &Value, name: &Sym) -> String {
    let mut s = Suggest::new(name.as_str());
    for (k, _) in names_of(vm, target) {
        s.add(k.as_str());
    }
    s.text()
}

pub fn sym_text(s: &Str) -> &str {
    s.as_str()
}
