// `..`: a call, list, set, map or object with `..xs` in it, the rest of the arguments (`..rest`), and
// taking values apart by a pattern (`[a, {{x}}, ..rest] = v`). The compiler turns these into calls of the
// natives here (see "spread" and "patterns" in modules/compiler.tl); code without `..` does not use them.

use crate::args::Args;
use crate::collections::{List, Map, Object, Table};
use crate::heap::{gc, Gc, Tracer};
use crate::undefined::Cause;
use crate::value::{Sym, Value};
use crate::vm::{Flow, NativeFrame, Step, Vm};

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_call_spread", call_spread),
        ("_send_spread", send_spread),
        ("_object_spread", object_spread),
        ("_map_spread", map_spread),
        ("_values", values),
        ("_args_rest", args_rest),
        ("_unpack", unpack),
        ("_snapshot", snapshot),
    ]);
    for name in ["_call_spread", "_send_spread", "_values", "_unpack"] {
        super::core::allow_undefined(vm, name, !0);
    }
}

/// the elements of v, for `..v`; None when it has none to spread
fn elements(v: &Value) -> Option<Vec<Value>> {
    Some(match v {
        Value::List(l) => l.items.clone(),
        Value::MList(l) => l.items.borrow().clone(),
        Value::Set(s) => s.table.entries.iter().map(|e| e.0.clone()).collect(),
        Value::MSet(s) => s.table.borrow().entries.iter().map(|e| e.0.clone()).collect(),
        Value::Args(a) => a.positional(),
        _ => return None,
    })
}

/// the keys and values of v, for `..v` in a map, an object or as named arguments
fn entries(v: &Value) -> Option<Vec<(Value, Value)>> {
    let of_sym = |(k, v): (Sym, Value)| (Value::Str(k), v);
    Some(match v {
        Value::Map(m) => m.table.entries.iter().map(|e| (e.0.clone(), e.1.clone())).collect(),
        Value::MMap(m) => m.table.borrow().entries.iter().map(|e| (e.0.clone(), e.1.clone())).collect(),
        Value::Object(o) => o.pairs().into_iter().map(of_sym).collect(),
        Value::UObject(o) => o.visible().into_iter().filter_map(|(k, v)| v.map(|v| (Value::Str(k), v))).collect(),
        _ => return None,
    })
}

// ---- a mutable value another task is in a call on: wait for a copy ----

// _snapshot(): called on a mutable value, so it waits for the lock of it: its elements, pairs or fields
fn snapshot(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.target.clone().unwrap_or(Value::Null);
    match &v {
        Value::MList(_) | Value::MSet(_) => Value::list(elements(&v).unwrap()).into(),
        Value::MMap(m) => Value::Map(gc(Map { table: m.table.borrow().clone() })).into(),
        Value::UObject(o) => {
            Value::Object(Object::from_pairs(o.visible().into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect())).into()
        }
        _ => v.into(),
    }
}

/// the call that gives a copy of v, when another task holds its lock
fn snapshot_of(vm: &mut Vm, v: &Value) -> Option<Gc<Args>> {
    if !matches!(v, Value::MList(_) | Value::MSet(_) | Value::MMap(_) | Value::UObject(_)) || vm.may_call_now(v) {
        return None;
    }
    let f = vm.get_global("_snapshot")?;
    Some(gc(Args::method_call(v.clone(), crate::value::sym("_snapshot"), f, vec![])))
}

/// the call args of a native again, with a copy of argument at
struct Retry {
    args: Gc<Args>,
    at: usize,
    first: Option<Gc<Args>>,
}
impl NativeFrame for Retry {
    fn name(&self) -> &str {
        "_snapshot"
    }
    fn hidden(&self) -> bool {
        true
    }
    fn resume(&mut self, _vm: &mut Vm, value: Value) -> Step {
        if let Some(call) = self.first.take() {
            return Step::Call(call);
        }
        let mut args = (*self.args).clone();
        args.data[self.at] = value.first();
        Step::TailCall(gc(args))
    }
    fn trace(&self, t: &mut Tracer) {
        t.gc(&self.args);
        t.opt(&self.first);
    }
}

/// for a native with values to spread: when another task holds the first of those, the flow that
/// waits for a copy and calls the native again with that
fn retry(vm: &mut Vm, args: &Gc<Args>, spreads: impl Fn(usize) -> bool) -> Option<Flow> {
    for (at, v) in args.data.iter().enumerate() {
        if spreads(at) {
            if let Some(call) = snapshot_of(vm, v) {
                return Some(Flow::Push(Box::new(Retry { args: args.clone(), at, first: Some(call) })));
            }
        }
    }
    None
}

fn cannot_spread(vm: &mut Vm, v: &Value, takes: &str) -> Value {
    if v.is_undef() {
        return vm.undefined_error("cannot spread undefined", v);
    }
    let hint = match v {
        Value::Str(_) => "; its characters are `..s.toList`",
        Value::Map(_) | Value::MMap(_) if takes.starts_with("a list") => "; to make a map of it write `[=, ..m]`",
        _ => "",
    };
    vm.error(format!("cannot spread {}: `..` takes {} here{}", vm.preview(v), takes, hint))
}

/// the arguments of a call with `..`: data has them as written, what each is is in spec: null, a name, or
/// true for one to spread
fn spread_args(vm: &mut Vm, spec: &List, data: &[Value]) -> Result<(Vec<Value>, Option<Gc<List>>), Value> {
    let mut out: Vec<Value> = vec![];
    let mut names: Vec<Value> = vec![];
    // a name given again replaces the one before: `f(..defaults, x=1)`
    let mut put = |name: Value, v: Value| {
        if let Value::Str(n) = &name {
            if let Some(at) = names.iter().position(|x| matches!(x, Value::Str(s) if s.ptr_eq(n))) {
                out[at] = v;
                return;
            }
        }
        names.push(name);
        out.push(v);
    };
    for (what, v) in spec.items.iter().zip(data) {
        match what {
            Value::Bool(true) => {
                if let Some(items) = elements(v) {
                    items.into_iter().for_each(|v| put(Value::Null, v));
                    if let Value::Args(a) = v {
                        a.named_pairs().into_iter().for_each(|(k, v)| put(Value::Str(k), v));
                    }
                } else if let Some(pairs) = entries(v) {
                    for (k, v) in pairs {
                        let Value::Str(k) = &k else {
                            return Err(vm.error(format!("cannot pass key {} as a named argument, it is no String", vm.preview(&k))));
                        };
                        put(Value::Str(k.intern()), v);
                    }
                } else {
                    return Err(cannot_spread(vm, v, "a list or set, or a map of named arguments"));
                }
            }
            Value::Str(s) => put(Value::Str(s.intern()), v.clone()),
            _ => put(Value::Null, v.clone()),
        }
    }
    let names = names.iter().any(|n| n.is_str()).then(|| gc(List::new(names)));
    Ok((out, names))
}

// _call_spread(fn, spec, arguments*): the call `fn(a, ..xs, n=1)`, see spread_args
fn call_spread(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::List(spec)) = args.get(1) else { return vm.fail("_call_spread expects a list") };
    if let Some(f) = retry(vm, args, |at| at >= 2 && matches!(spec.items.get(at - 2), Some(Value::Bool(true)))) {
        return f;
    }
    let f = args.arg(0);
    if let Value::Native(n) = &f {
        // `[..xs]` and `[|..xs|]`
        if matches!(n.name.as_str(), "__list" | "__set") {
            for (what, v) in spec.items.iter().zip(&args.data[2..]) {
                if matches!(what, Value::Bool(true)) && elements(v).is_none() {
                    return Flow::Throw(cannot_spread(vm, v, "a list or set"));
                }
            }
        }
    }
    match spread_args(vm, spec, &args.data[2..]) {
        Ok((data, names)) => {
            // (an Args is spread with its names, a list has only elements)
            let names = names.filter(|_| !matches!(&f, Value::Native(n) if matches!(n.name.as_str(), "__list" | "__set")));
            vm.call_evaluated(Args::with_names(f, data, names))
        }
        Err(e) => Flow::Throw(e),
    }
}

// _send_spread(target, method, safe, spec, arguments*): the call `target.method(a, ..xs)`; safe: `?`
fn send_spread(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (target, Some(name)) = (args.arg(0), args.arg(1).as_sym()) else { return vm.fail("_send_spread expects a name") };
    let Some(Value::List(spec)) = args.get(3) else { return vm.fail("_send_spread expects a list") };
    if let Some(f) = retry(vm, args, |at| at >= 4 && matches!(spec.items.get(at - 4), Some(Value::Bool(true)))) {
        return f;
    }
    let Some(m) = vm.resolve(&target, &name) else {
        if args.arg(2).truthy() {
            return Value::Null.into();
        }
        return Flow::Throw(vm.no_member_error(&target, &name));
    };
    match spread_args(vm, spec, &args.data[4..]) {
        Ok((data, names)) => {
            let mut call = Args::with_names(m, data, names);
            call.target = Some(target);
            call.method = Some(name);
            vm.call_evaluated(call)
        }
        Err(e) => Flow::Throw(e),
    }
}

/// the pairs of a map or object literal: key, value, ..., a key null for a value to spread
fn literal_pairs(vm: &mut Vm, args: &Args) -> Result<Vec<(Value, Value)>, Value> {
    let mut out = vec![];
    for kv in args.data.chunks(2) {
        let [k, v] = kv else { break };
        if !k.is_null() {
            out.push((k.clone(), v.clone()));
        } else if let Some(pairs) = entries(v) {
            out.extend(pairs);
        } else {
            return Err(cannot_spread(vm, v, "a map or an object"));
        }
    }
    Ok(out)
}

// _object_spread(key, value, ...): `{..o, x=1}`, a later field replaces one before
fn object_spread(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(f) = retry(vm, args, |at| at % 2 == 1 && args.data[at - 1].is_null()) {
        return f;
    }
    let pairs = match literal_pairs(vm, args) {
        Ok(p) => p,
        Err(e) => return Flow::Throw(e),
    };
    let mut out: Vec<(Sym, Value)> = vec![];
    for (k, v) in pairs {
        let Some(k) = k.as_sym() else { return vm.fail(format!("a field needs a name, not {}", vm.preview(&k))) };
        match out.iter_mut().find(|(o, _)| o.ptr_eq(&k)) {
            Some(o) => o.1 = v,
            None => out.push((k, v)),
        }
    }
    Value::Object(Object::from_pairs(out)).into()
}

// _map_spread(key, value, ...): `[..m, a=1]`, a later key replaces one before
fn map_spread(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(f) = retry(vm, args, |at| at % 2 == 1 && args.data[at - 1].is_null()) {
        return f;
    }
    let pairs = match literal_pairs(vm, args) {
        Ok(p) => p,
        Err(e) => return Flow::Throw(e),
    };
    let mut table = Table::new();
    for (k, v) in pairs {
        table.set(k, v);
    }
    Value::Map(gc(Map { table })).into()
}

// _values(values*): several values, as `return 1, 2` gives them: the right side of `a, b = 1, 2`
fn values(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Result(gc(args.data.clone())).into()
}

// _args_rest(args): the list of a last parameter `..rest`, what no parameter before it takes
fn args_rest(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Args(a)) = args.get(0) else { return vm.fail("_args_rest expects args") };
    let Some(code) = a.code() else { return vm.fail("_args_rest expects args of a function") };
    let before = &code.args[..code.args.len().saturating_sub(1)];
    let taken = before.iter().filter(|p| !p.this && !p.name.as_ref().is_some_and(|n| a.get_named(n).is_some())).count();
    let mut rest = a.positional();
    rest.drain(..taken.min(rest.len()));
    if let Some(u) = rest.iter().find(|v| v.is_undef()) {
        let name = code.name().filter(|n| !n.is_empty()).map_or("a function".into(), |n| n.to_string());
        return Flow::Throw(vm.undefined_error(format!("cannot pass undefined to '{}'", name), u));
    }
    Value::list(rest).into()
}

// ---- patterns ----

// _unpack(pattern, text, value): the values for the names in a pattern, in the order they are written, as
// several values. pattern is null for a name, true for a part with a default (undefined when it is
// missing, the compiler fills it in), false for nothing, or a list: what it is, and its parts
//   "[", rest, part...        a list of as many elements; rest: which part takes the rest, or 0
//   ",", rest, part...        as "[", for `a, ..b = f()`: with fewer values the last names get undefined
//   "{", field, part, ...     an object: `o.field` for each
//   "=", key, part, ...       a map with these keys
fn unpack(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut u = Unpack { text: args.arg(1), todo: vec![Todo::Match(args.arg(0), args.arg(2))], first: None, waiting: None, out: vec![] };
    match u.run(vm) {
        Step::Done(v) => v.into(),
        Step::Throw(e) => Flow::Throw(e),
        Step::Call(c) => {
            u.first = Some(c);
            Flow::Push(Box::new(u))
        }
        _ => unreachable!("Unpack::run gives nothing else"),
    }
}

/// what a part with a default gets when the value has none for it
fn missing() -> Value {
    Value::undef_cause(Cause::Value(1, 0, false))
}

enum Todo {
    /// match a pattern with a value
    Match(Value, Value),
    /// match a pattern with a field of an object: a call when it is a method
    Field(Value, Sym, Value),
}

struct Unpack {
    text: Value,
    todo: Vec<Todo>, // the last is next
    first: Option<Gc<Args>>,
    waiting: Option<Value>, // the pattern for the result of the call
    out: Vec<Value>,
}

impl Unpack {
    fn fail(&self, vm: &mut Vm, v: &Value, why: String) -> Step {
        let msg = format!("cannot take {} apart as `{}`: {}", if v.is_undef() { "undefined".into() } else { vm.preview(v) }, crate::print::tl_str(&self.text), why);
        Step::Throw(if v.is_undef() { vm.undefined_error(msg, v) } else { vm.error(msg) })
    }

    fn run(&mut self, vm: &mut Vm) -> Step {
        while let Some(todo) = self.todo.pop() {
            let (pattern, v) = match todo {
                Todo::Match(p, v) => (p, v),
                Todo::Field(o, name, p) => {
                    let Some(m) = vm.resolve(&o, &name) else {
                        if matches!(p, Value::Bool(true)) {
                            self.out.push(missing());
                            continue;
                        }
                        return Step::Throw(vm.no_member_error(&o, &name));
                    };
                    if !vm.is_field(&o, &m) {
                        self.waiting = Some(p);
                        return Step::Call(gc(Args::method_call(o, name, m, vec![])));
                    }
                    (p, m)
                }
            };
            // (`..` without a name)
            if matches!(pattern, Value::Bool(false)) {
                continue;
            }
            let Value::List(p) = &pattern else {
                self.out.push(v);
                continue;
            };
            if matches!(v, Value::MList(_) | Value::MMap(_)) {
                if let Some(call) = snapshot_of(vm, &v) {
                    self.waiting = Some(pattern);
                    return Step::Call(call);
                }
            }
            let kind = p.items[0].as_sym();
            match kind.as_ref().map_or("", |k| k.as_str()) {
                kind @ ("[" | ",") => {
                    let rest = crate::number::to_i64(&p.items[1]) as usize;
                    if let Some(step) = self.list(vm, kind == ",", rest, &p.items[2..], v) {
                        return step;
                    }
                }
                "{" => {
                    if v.is_undef() || v.is_null() {
                        return self.fail(vm, &v, "it has no fields".into());
                    }
                    for kv in p.items[1..].rchunks(2) {
                        let Some(name) = kv[0].as_sym() else { return self.fail(vm, &v, "a field needs a name".into()) };
                        self.todo.push(Todo::Field(v.clone(), name, kv[1].clone()));
                    }
                }
                _ => {
                    let mut found = vec![];
                    for kv in p.items[1..].chunks(2) {
                        let e = match &v {
                            Value::Map(m) => m.table.get(&kv[0]).cloned(),
                            Value::MMap(m) => m.table.borrow().get(&kv[0]).cloned(),
                            _ => return self.fail(vm, &v, "it is no map".into()),
                        };
                        if e.is_none() && matches!(kv[1], Value::Bool(true)) {
                            found.push(Todo::Match(Value::Null, missing()));
                            continue;
                        }
                        let Some(e) = e else {
                            let k = vm.preview(&kv[0]);
                            return self.fail(vm, &v, format!("it has no key {}", k));
                        };
                        found.push(Todo::Match(kv[1].clone(), e));
                    }
                    self.todo.extend(found.into_iter().rev());
                }
            }
        }
        Step::Done(Value::Result(gc(std::mem::take(&mut self.out))))
    }

    /// the elements of v for the parts of a list pattern
    fn list(&mut self, vm: &mut Vm, lenient: bool, rest: usize, parts: &[Value], v: Value) -> Option<Step> {
        // (a set has an order, but what comes first is seldom meant)
        let items = match &v {
            Value::List(_) | Value::MList(_) => elements(&v).unwrap(),
            _ => return Some(self.fail(vm, &v, "it is no list".into())),
        };
        let (size, fixed) = (items.len(), parts.len() - (rest > 0) as usize);
        // (those with a default come last, only a `..rest` after them)
        let needed = fixed - parts.iter().filter(|p| matches!(p, Value::Bool(true))).count();
        if !lenient && (size < needed || (rest == 0 && size > fixed)) {
            let more = match rest {
                0 if needed < fixed => format!(" to {}", fixed),
                0 => String::new(),
                _ => " or more".into(),
            };
            let s = if size == 1 { "" } else { "s" };
            return Some(self.fail(vm, &v, format!("it has {} element{}, not {}{}", size, s, needed, more)));
        }
        let mut todo = Vec::with_capacity(parts.len());
        let mut at = 0;
        for (i, part) in parts.iter().enumerate() {
            let e = if i + 1 == rest {
                let end = size.saturating_sub(parts.len() - rest).max(at);
                let some = items[at.min(size)..end.min(size)].to_vec();
                if let Some(u) = some.iter().find(|v| v.is_undef()) {
                    return Some(Step::Throw(vm.undefined_error("cannot put undefined in a list", u)));
                }
                at = end;
                Value::list(some)
            } else {
                at += 1;
                items.get(at - 1).cloned().unwrap_or_else(|| Value::undef_cause(Cause::Value(i + 1, size, false)))
            };
            todo.push(Todo::Match(part.clone(), e));
        }
        self.todo.extend(todo.into_iter().rev());
        None
    }
}

impl NativeFrame for Unpack {
    fn name(&self) -> &str {
        "_unpack"
    }
    fn hidden(&self) -> bool {
        true
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if let Some(call) = self.first.take() {
            return Step::Call(call);
        }
        let pattern = self.waiting.take().unwrap_or(Value::Null);
        self.todo.push(Todo::Match(pattern, value.first()));
        self.run(vm)
    }
    fn trace(&self, t: &mut Tracer) {
        t.opt(&self.first);
        if let Some(w) = &self.waiting {
            t.value(w);
        }
        t.values(&self.out);
        for todo in &self.todo {
            match todo {
                Todo::Match(pattern, v) => {
                    t.value(pattern);
                    t.value(v);
                }
                Todo::Field(v, _, pattern) => {
                    t.value(v);
                    t.value(pattern);
                }
            }
        }
    }
}
