// The methods that call a function or block for each element: each, map, filter, find, any, all, count,
// reduce, sort, Number.times and to, List.fill.
//
// They run as a native frame: it makes a call, and is resumed with its result (or its `break` or
// `continue`). What needs more of hotel is left to a function in modules/init.tl (`_to_any`, ...).

use crate::args::Args;
use crate::collections::{MList, MMap, Map, Table};
use crate::heap::{gc, Gc, Tracer};
use crate::number;
use crate::ops::{total_cmp, value_eq};
use crate::undefined::Kind;
use crate::value::{Str, Value};
use crate::vm::{Flow, NativeFrame, Step, Vm};

use super::core::is_jump;
use super::lists::set_from;

// ---- what there is to go through ----

/// how many elements v has: what `v.size` gives
fn size_of(vm: &mut Vm, v: &Value) -> usize {
    match v {
        Value::List(l) => l.items.len(),
        Value::MList(l) => l.items.borrow().len(),
        Value::Args(a) => a.size(),
        Value::Set(s) => s.table.len(),
        Value::MSet(s) => s.table.borrow().len(),
        Value::Map(m) => m.table.len(),
        Value::MMap(m) => m.table.borrow().len(),
        Value::Str(s) => s.len(),
        // Bytes, MutableBytes, IdentitySet
        v => match ask(vm, v, "size", vec![]) {
            Some(Value::Int(n)) => n.max(0) as usize,
            _ => 0,
        },
    }
}

/// the element at a position, from 0: what `v[at + 1]` gives
fn element(vm: &mut Vm, v: &Value, at: usize) -> Option<Value> {
    match v {
        Value::List(l) => l.items.get(at).cloned(),
        Value::MList(l) => l.items.borrow().get(at).cloned(),
        Value::Args(a) => a.get(at).cloned(),
        Value::Set(s) => s.table.entries.get(at).map(|e| e.0.clone()),
        Value::MSet(s) => s.table.borrow().entries.get(at).map(|e| e.0.clone()),
        Value::Str(s) => {
            let c = s.as_str()[s.byte_offset(at.min(s.len()))..].chars().next()?;
            Some(Value::Str(Str::of_char(c)))
        }
        v => ask(vm, v, "get", vec![Value::Int(at as i64 + 1)]).filter(|e| !e.is_undef()),
    }
}

/// what a native method that ends at once gives
fn ask(vm: &mut Vm, v: &Value, name: &str, data: Vec<Value>) -> Option<Value> {
    let name = Str::sym(name);
    let Some(Value::Native(n)) = vm.resolve(v, &name) else { return None };
    let call = gc(Args::method_call(v.clone(), name, Value::Native(n.clone()), data));
    match (n.f)(vm, &call) {
        Flow::Value(v) => Some(v.first()),
        _ => None,
    }
}

/// all elements of a collection, as they are now
pub fn elements(vm: &mut Vm, v: &Value) -> Vec<Value> {
    match v {
        Value::Args(a) => a.positional(),
        v => super::sets::elements_of(v).unwrap_or_else(|| {
            let size = size_of(vm, v);
            (0..size).filter_map(|at| element(vm, v, at)).collect()
        }),
    }
}

// ---- the function to call ----

/// argument at (from 0) of a function that calls it name
fn param(args: &Args, at: usize, name: &str) -> Option<Value> {
    args.get(at).or_else(|| args.names.as_ref().and_then(|_| args.named(name))).cloned()
}

/// the error for a call that gives undefined for one of the parameters of a method, in their order. What
/// it gives more (`split(",", trim=undefined)`) may be: the native has the undef mask !0
pub fn refused(vm: &mut Vm, args: &Args, params: &[&str]) -> Option<Flow> {
    let v = (params.iter().enumerate()).find_map(|(at, name)| param(args, at, name).filter(|v| v.is_undef()))?;
    let name = args.method.as_ref().map_or(String::new(), |m| m.to_string());
    Some(Flow::Throw(vm.undefined_error(format!("cannot pass undefined to '{}'", name), &v)))
}

/// the block, or else a function given as the argument
fn block_or(args: &Args, fn_: Option<Value>) -> Option<Value> {
    args.block().filter(|b| b.truthy()).cloned().or(fn_.filter(|f| f.truthy()))
}

/// the function and whether it is called like a block, `fn(element, index)`: a native function
/// (print, Number) is not, it gets the element only
fn callee(args: &Args, fn_: Option<Value>) -> Option<(Value, bool)> {
    match args.block().filter(|b| b.truthy()) {
        Some(b) => Some((b.clone(), true)),
        None => fn_.filter(|f| f.truthy()).map(|f| {
            let indexed = matches!(f, Value::Closure(_));
            (f, indexed)
        }),
    }
}

/// a call of f as the interpreter makes it: an undefined argument is an error unless f takes it, one
/// that f has as lazy is passed as a thunk. call is new, from Vm::args_for
fn call(vm: &mut Vm, mut call: Gc<Args>) -> Step {
    let a = Gc::get_mut_acyclic(&mut call).expect("new Args is shared");
    let f = &a.fn_;
    for (at, v) in a.data.iter_mut().enumerate() {
        if v.is_undef() {
            let takes = match f {
                Value::Native(n) => n.undef.get() == !0 || n.undef.get() & (1 << at) != 0,
                Value::Closure(c) => c.code.args.get(at).is_none_or(|a| a.undef),
                _ => false,
            };
            if !takes {
                let name = match f {
                    Value::Native(n) => n.name.to_string(),
                    Value::Closure(c) => c.code.name().filter(|n| !n.is_empty()).map_or("a function".into(), |n| n.to_string()),
                    _ => "a function".into(),
                };
                return no_undefined(vm, &name, v);
            }
        }
        let lazy = match f {
            Value::Closure(c) => c.code.has_lazy && c.code.args.get(at).is_some_and(|a| a.lazy),
            Value::Native(n) => n.lazy.get() & (1 << at) != 0,
            _ => false,
        };
        if lazy {
            *v = Value::LazyData(gc(v.clone()));
        }
    }
    Step::Call(call)
}

/// the error for undefined v, given to the function called name
fn no_undefined(vm: &mut Vm, name: &str, v: &Value) -> Step {
    let mut v = v.clone();
    if let Value::Undef(u) = &v {
        // one made here (an element that is gone) comes from the call of this method
        if let Some(f) = vm.stack.iter().rev().find_map(|f| f.as_code()) {
            v = Value::Undef(u.step(f.id, &f.code, f.pc, false));
        }
    }
    Step::Throw(vm.undefined_error(format!("cannot pass undefined to '{}'", name), &v))
}

fn throw(msg: &str) -> Flow {
    Flow::Throw(Value::str(msg))
}

// ---- the frame ----

enum From {
    /// the elements of a collection, read when their turn comes
    Elements(Value),
    /// the keys and values of a Map
    Entries(Gc<Map>),
    /// the names and values of an object
    Fields(Vec<(crate::value::Sym, Value)>),
    /// the keys a MutableMap had at the start, with their values when their turn comes
    Keys(Gc<MMap>, Vec<Value>),
    /// whole numbers, after this one
    Numbers(i64),
}

enum To {
    /// nothing (each)
    Nothing,
    /// a List of the results
    Results(Vec<Value>),
    /// the elements for which the result is true
    Kept(Vec<Value>),
    /// the entries for which the result is true
    KeptEntries(Table),
    /// the first element for which the result is true, with its place
    Found,
    Any,
    All,
    Count(i64),
    /// what the last call gave
    Last(Value),
}

struct Each {
    name: &'static str,
    from: From,
    to: To,
    f: Value,
    /// f gets the index too
    indexed: bool,
    /// the elements that had their turn, and how many there are: more than a usize holds in wasm, for
    /// From::Numbers
    at: u64,
    size: u64,
    /// the element (and value of an entry) f was called with, when needed after
    current: Option<(Value, Value)>,
    started: bool,
}

impl Each {
    fn new(name: &'static str, from: From, size: usize, f: (Value, bool), to: To) -> Each {
        Each { name, from, to, f: f.0, indexed: f.1, at: 0, size: size as u64, current: None, started: false }
    }
    /// fn(first), fn(first + 1), ...: size numbers
    fn numbers(name: &'static str, first: i64, size: u64, f: Value, to: To) -> Each {
        Each { size, ..Each::new(name, From::Numbers(first), 0, (f, false), to) }
    }
    fn push(self) -> Flow {
        Flow::Push(Box::new(self))
    }
    /// find and reduce look at the size each time, the others go on to the size at the start
    fn live(&self) -> bool {
        matches!(self.to, To::Found | To::Last(_))
    }
    fn next(&mut self, vm: &mut Vm) -> Step {
        let size = match &self.from {
            From::Elements(v) if self.live() => size_of(vm, v) as u64,
            _ => self.size,
        };
        if self.at >= size {
            return self.done();
        }
        let count = self.at as i64;
        let at = self.at as usize; // of an element, not of a number
        self.at += 1;
        let mut args = vm.args_for(self.f.clone(), []);
        let data = &mut Gc::get_mut_acyclic(&mut args).expect("new Args is shared").data;
        if let To::Last(v) = &self.to {
            data.push(v.clone());
        }
        match &self.from {
            From::Elements(v) => {
                let e = element(vm, v, at).unwrap_or_else(Value::undef);
                if matches!(self.to, To::Kept(_) | To::Found) {
                    self.current = Some((e.clone(), Value::Null));
                }
                data.push(e);
            }
            From::Entries(m) => {
                let (k, v) = m.table.entries[at].clone();
                if matches!(self.to, To::KeptEntries(_) | To::Found) {
                    self.current = Some((k.clone(), v.clone()));
                }
                data.extend([k, v]);
            }
            From::Fields(fields) => {
                let (k, v) = fields[at].clone();
                data.extend([Value::Str(k), v]);
            }
            From::Keys(m, keys) => {
                let k = keys[at].clone();
                let v = m.table.borrow().get(&k).cloned().or_else(|| m.default.clone()).unwrap_or_else(Value::undef);
                if matches!(self.to, To::Found) {
                    self.current = Some((k.clone(), v.clone()));
                }
                data.extend([k, v]);
            }
            From::Numbers(first) => data.push(Value::Int(first + count)),
        }
        if self.indexed {
            data.push(Value::Int(count + 1));
        }
        call(vm, args)
    }
    /// all had their turn, or a `break`
    fn done(&mut self) -> Step {
        Step::Done(match std::mem::replace(&mut self.to, To::Nothing) {
            To::Nothing | To::Found => Value::Null,
            To::Results(items) => Value::list(items),
            To::Kept(items) => match &self.from {
                From::Elements(Value::Set(_) | Value::MSet(_)) => set_from(items),
                _ => Value::list(items),
            },
            To::KeptEntries(table) => Value::Map(gc(Map { table })),
            To::Any => Value::Bool(false),
            To::All => Value::Bool(true),
            To::Count(n) => Value::Int(n),
            To::Last(v) => v,
        })
    }
}

impl NativeFrame for Each {
    fn name(&self) -> &str {
        self.name
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if !self.started {
            self.started = true;
            return self.next(vm);
        }
        let v = value.first();
        let current = self.current.take();
        match &mut self.to {
            To::Nothing => {}
            To::Results(items) => {
                if v.is_undef() {
                    return no_undefined(vm, "add", &v);
                }
                items.push(v);
            }
            To::Kept(items) => {
                if v.truthy() {
                    let e = current.unwrap().0;
                    if e.is_undef() {
                        return no_undefined(vm, "add", &e);
                    }
                    items.push(e);
                }
            }
            To::KeptEntries(table) => {
                if v.truthy() {
                    let (k, v) = current.unwrap();
                    table.set(k, v);
                }
            }
            To::Found => {
                if v.truthy() {
                    let (e, value) = current.unwrap();
                    return Step::Done(Value::Result(gc(match self.from {
                        From::Entries(_) | From::Keys(..) => vec![e, value],
                        _ => vec![Value::Int(self.at as i64), e],
                    })));
                }
            }
            To::Any => {
                if v.truthy() {
                    return Step::Done(Value::Bool(true));
                }
            }
            To::All => {
                if !v.truthy() {
                    return Step::Done(Value::Bool(false));
                }
            }
            To::Count(n) => *n += v.truthy() as i64,
            To::Last(last) => *last = v,
        }
        self.next(vm)
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        if is_jump(vm, &error, &vm.syms.continue_) {
            self.current = None;
            return self.next(vm);
        }
        if is_jump(vm, &error, &vm.syms.break_) {
            return self.done();
        }
        Step::Pass(error)
    }
    fn trace(&self, t: &mut Tracer) {
        t.value(&self.f);
        match &self.from {
            From::Elements(v) => t.value(v),
            From::Entries(m) => t.gc(m),
            From::Fields(fields) => fields.iter().for_each(|(_, v)| t.value(v)),
            From::Keys(m, keys) => {
                t.gc(m);
                t.values(keys)
            }
            From::Numbers(_) => {}
        }
        match &self.to {
            To::Results(items) | To::Kept(items) => t.values(items),
            To::KeptEntries(table) => table.entries.iter().for_each(|(k, v)| t.values([k, v])),
            To::Last(v) => t.value(v),
            _ => {}
        }
        self.current.iter().for_each(|(e, v)| t.values([e, v]));
    }
}

fn this(args: &Args) -> Value {
    args.target.clone().unwrap_or(Value::Null)
}

fn over(vm: &mut Vm, args: &Gc<Args>, name: &'static str, f: (Value, bool), to: To) -> Flow {
    let on = this(args);
    let size = size_of(vm, &on);
    Each::new(name, From::Elements(on), size, f, to).push()
}

// ---- lists, sets, strings, bytes, args ----

//. List.each(fn): call function or block `fn(element, index)` for each element, in order
//. > ["a", "b"].each: x, i -> print i, x
//
//. String.each(fn): call function or block `fn(character, index)` for each character
pub fn each(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match callee(args, param(args, 0, "fn")) {
        Some(f) => over(vm, args, "each", f, To::Nothing),
        None => throw("each expects a block or fn"),
    }
}

//. List.map(fn): a new list with every element replaced by the result of function or block `fn(element, index)`
//. [fn] `index` counts from 1, and can be left out
//. > [1, 2, 3].map(x -> x * 2) == [2, 4, 6]
//. > ["a", "b"].map(x, i -> "$i: $x") == ["1: a", "2: b"]
//
//. String.map(fn): a list of the results of function or block `fn(character, index)` for each character
pub fn map(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match callee(args, param(args, 0, "fn")) {
        Some(f) => {
            let size = size_of(vm, &this(args));
            over(vm, args, "map", f, To::Results(Vec::with_capacity(size)))
        }
        None => throw("map expects a block or fn"),
    }
}

//. List.filter(fn): a new list of only the elements for which function or block `fn(element, index)` gives true
//. without `fn` it leaves out the elements that are null or false
//. > [1, 2, 3, 4].filter(x -> x % 2 == 0) == [2, 4]
//
//. Set.filter(fn): a new set of only the elements for which function or block `fn(element, index)` gives true
pub fn filter(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["predicate"]) {
        return error;
    }
    match callee(args, param(args, 0, "predicate")) {
        Some(f) => over(vm, args, "filter", f, To::Kept(vec![])),
        None => {
            let on = this(args);
            let kept = elements(vm, &on).into_iter().filter(|e| e.truthy()).collect();
            match on {
                Value::Set(_) | Value::MSet(_) => set_from(kept).into(),
                _ => Value::list(kept).into(),
            }
        }
    }
}

//. List.any(fn): true if function or block `fn(element, index)` gives true for at least one element
//. without `fn`, true if at least one element is not null or false
//. > [1, 2, 3].any(x -> x > 2)
pub fn any(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match callee(args, param(args, 0, "fn")) {
        Some(f) => over(vm, args, "any", f, To::Any),
        None => Value::Bool(elements(vm, &this(args)).iter().any(|e| e.truthy())).into(),
    }
}

//. List.all(fn): true if function or block `fn(element, index)` gives true for every element, or there are none
//. without `fn`, true if no element is null or false
//. > [1, 2, 3].all(x -> x > 0)
pub fn all(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match callee(args, param(args, 0, "fn")) {
        Some(f) => over(vm, args, "all", f, To::All),
        None => Value::Bool(elements(vm, &this(args)).iter().all(|e| e.truthy())).into(),
    }
}

//. List.count(fn): for how many elements function or block `fn(element, index)` gives true
//. without `fn`, how many elements are not null or false
//. > [1, 2, 3, 4].count(x -> x % 2 == 0) == 2
pub fn count(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match callee(args, param(args, 0, "fn")) {
        Some(f) => over(vm, args, "count", f, To::Count(0)),
        None => Value::Int(elements(vm, &this(args)).iter().filter(|e| e.truthy()).count() as i64).into(),
    }
}

/// the first result reduce starts with: `initial`, or what comes before a block
fn initial(args: &Args) -> Option<Value> {
    if let Some(v) = args.named("initial") {
        return Some(v.clone());
    }
    if args.block().is_some_and(|b| b.truthy()) && args.size() > 0 {
        return Some(args.arg(0));
    }
    None
}

//. List.reduce(fn, initial): combine all elements into one value, by calling `fn(result, element)` for each
//. [fn] a function or block; what it returns is the `result` for the next call, and at the end the result of `reduce`
//. [initial] the first `result`, given by name or before a block; default the first element
//. an empty list gives `initial`, or undefined without it
//. > [1, 2, 3].reduce(a, b -> a + b) == 6
//. > ([1, 2, 3].reduce(10): result, x -> result + x) == 16
//
//. Map.reduce(fn, initial): combine all entries into one value, by calling `fn(result, key, value)` for each
//. [fn] a function or block; what it returns is the `result` for the next call, and at the end the result of `reduce`
//. [initial] the first `result`, given by name or before a block; default the first value
//. > ([a=1, b=2].reduce(0): result, k, v -> result + v) == 3
pub fn reduce(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    let Some(f) = block_or(args, param(args, 0, "fn")) else { return throw("reduce expects a block or fn") };
    if args.block().is_some_and(|b| b.truthy()) && args.size() > 0 && args.named("initial").is_some() {
        return throw("reduce expects the initial value once: as initial= or before the block");
    }
    let on = this(args);
    let size = size_of(vm, &on);
    let start = initial(args);
    let at = start.is_none() as usize;
    let from = match on {
        Value::Map(m) => From::Entries(m),
        Value::MMap(m) => keys_of(m),
        on => From::Elements(on),
    };
    let start = start.unwrap_or_else(|| {
        let first = match &from {
            From::Entries(m) => m.table.entries.first().map(|e| e.1.clone()),
            From::Fields(fields) => fields.first().map(|f| f.1.clone()),
            From::Keys(m, _) => m.table.borrow().entries.first().map(|e| e.1.clone()),
            From::Elements(v) => element(vm, v, 0),
            From::Numbers(_) => None,
        };
        first.unwrap_or_else(Value::undef)
    });
    let mut frame = Each::new("reduce", from, size, (f, false), To::Last(start));
    frame.at = at as u64;
    frame.push()
}

//. List.find(element, from=1): the index of an element, and the element itself as a second result, or null
//. [element] what to look for, or a function or block `fn(element, index)` that gives true for it
//. [from] the index to start looking at
//. > [5, 6, 7].find(6) == 2
//. > index, x = [1, 2, 4, 8].find(x -> x > 2); index == 3 and x == 4
pub fn find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["element"]) {
        return error;
    }
    let on = this(args);
    let size = size_of(vm, &on);
    if size == 0 {
        return Value::Null.into();
    }
    let at = match args.named("from").filter(|v| v.truthy()) {
        None => 1,
        Some(v) if v.is_number() => number::to_i64(v),
        Some(v) => return vm.fail(format!("cannot compare {} < 0", vm.preview(v))),
    };
    let at = if at < 0 { size as i64 + 1 + at } else { at }.clamp(1, size as i64 + 1) as usize - 1;
    let what = param(args, 0, "element");
    if args.size() == 0 || matches!(what, Some(Value::Closure(_))) {
        let Some(f) = block_or(args, what.filter(|f| matches!(f, Value::Closure(_)))) else {
            return throw("find expects an element or a block");
        };
        let mut frame = Each::new("find", From::Elements(on), size, (f, true), To::Found);
        frame.at = at as u64;
        return frame.push();
    }
    let what = what.unwrap_or(Value::Null);
    for at in at..size {
        if element(vm, &on, at).is_some_and(|e| value_eq(&e, &what)) {
            return Value::Result(gc(vec![Value::Int(at as i64 + 1), what])).into();
        }
    }
    Value::Null.into()
}

//. Set.find(element): the index of an element, in the order they were added, and the element itself, or null
//. [element] what to look for, or a function or block `fn(element, index)` that gives true for it
//. > index, x = [|5, 6, 7|].find(x -> x > 5); index == 2 and x == 6
pub fn set_find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["element"]) {
        return error;
    }
    let what = param(args, 0, "element");
    if args.size() == 0 || matches!(what, Some(Value::Closure(_))) {
        let Some(f) = block_or(args, what.filter(|f| matches!(f, Value::Closure(_)))) else {
            return throw("find expects an element or a block");
        };
        let items = elements(vm, &this(args));
        let size = items.len();
        return Each::new("find", From::Elements(Value::list(items)), size, (f, true), To::Found).push();
    }
    let what = what.unwrap_or(Value::Null);
    let at = match &args.target {
        Some(Value::Set(s)) => s.table.position(&what),
        Some(Value::MSet(s)) => s.table.borrow().position(&what),
        _ => None,
    };
    match at {
        Some(at) => Value::Result(gc(vec![Value::Int(at as i64 + 1), what])).into(),
        None => Value::Null.into(),
    }
}

//. List.indexOf(element): the index of the first element that equals `element`, or null if there is none
//. > [5, 6, 7].indexOf(6) == 2
pub fn index_of(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["element"]) {
        return error;
    }
    let what = param(args, 0, "element").unwrap_or_else(Value::undef);
    match elements(vm, &this(args)).iter().position(|e| value_eq(e, &what)) {
        Some(at) => Value::Int(at as i64 + 1).into(),
        None => Value::Null.into(),
    }
}

//. List.isEmpty: true if there are no elements; note that an empty list itself counts as true in an `if`
//
//. Map.isEmpty: true if there are no keys; note that an empty map itself counts as true in an `if`
//
//. String.isEmpty: true for the string `""`; note that `""` itself counts as true in an `if`
pub fn is_empty(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(size_of(vm, &this(args)) == 0).into()
}

/// the element that comes before (-1) or after (1) all others in compare
fn extreme(vm: &mut Vm, args: &Gc<Args>, side: i64) -> Flow {
    let items = elements(vm, &this(args));
    let mut best: Option<&Value> = None;
    for e in &items {
        if best.is_none_or(|b| total_cmp(e, b) == side) {
            best = Some(e);
        }
    }
    // there is no value possible for an empty one
    let kind = match this(args) {
        Value::Set(_) | Value::MSet(_) => Kind::Set,
        _ => Kind::List,
    };
    best.cloned().or_else(|| args.get(0).cloned()).unwrap_or_else(|| Value::no_element(kind)).into()
}
//. List.min(default=undefined): the smallest element, or `default` if the list is empty
pub fn min(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["default"]) {
        return error;
    }
    extreme(vm, args, -1)
}
//. List.max(default=undefined): the largest element, or `default` if the list is empty
pub fn max(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["default"]) {
        return error;
    }
    extreme(vm, args, 1)
}

/// _sum_plain(collection): the sum of numbers, or of Strings; null when there is anything else in it
pub fn sum_plain(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let items = elements(vm, &args.arg(0));
    if items.iter().all(|v| v.is_number()) {
        let sum = items.iter().fold(Value::Int(0), |sum, v| match (&sum, v) {
            (Value::Int(a), Value::Int(b)) if a.checked_add(*b).is_some() => Value::Int(a + b),
            _ => number::add(&sum, v, false),
        });
        return sum.into();
    }
    if items.iter().all(|v| v.is_str()) {
        let parts: Vec<&str> = items.iter().filter_map(|v| v.as_str()).map(|s| s.as_str()).collect();
        return Value::string(parts.concat()).into();
    }
    Value::Null.into()
}

/// how many elements a native goes through at once, when that can be many more than it is given (a list
/// can have the same list in it many times): with more, hotel does it a part at a time
const MOST: usize = 100_000;

/// the most a native does at once: argument at, or MOST
pub fn budget(args: &Args, at: usize) -> usize {
    match args.get(at) {
        Some(Value::Int(n)) => *n as usize,
        _ => MOST,
    }
}

/// _flatten_plain(list, most=100_000): the list with the elements of the lists in it, however deep, in
/// their place; null when one of those is locked by another task, or in itself, or there are too many
pub fn flatten_plain(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let list = args.arg(0);
    let locked = |vm: &Vm, l: &Value| crate::task::lock_of(l).is_some_and(|l| !l.is_free() && !l.owned_by(&vm.task));
    if locked(vm, &list) {
        return Value::Null.into();
    }
    let mut left = budget(args, 1);
    let mut res = Vec::with_capacity(size_of(vm, &list).min(left));
    // the lists being read, the innermost last, and where
    let mut open: Vec<(Value, usize)> = vec![(list, 0)];
    while let Some((list, at)) = open.last_mut() {
        let e = match &*list {
            Value::List(l) => l.items.get(*at).cloned(),
            Value::MList(l) => l.items.borrow().get(*at).cloned(),
            Value::Args(a) => a.get(*at).cloned(),
            _ => return Value::Null.into(),
        };
        *at += 1;
        if left == 0 {
            return Value::Null.into();
        }
        left -= 1;
        match e {
            None => {
                open.pop();
            }
            Some(e @ (Value::List(_) | Value::MList(_))) => {
                if locked(vm, &e) || matches!(e, Value::MList(_)) && open.iter().any(|(o, _)| o.same(&e)) {
                    return Value::Null.into();
                }
                open.push((e, 0));
            }
            Some(e) => res.push(e),
        }
    }
    Value::list(res).into()
}

// ---- Map ----

/// the entries of a Map, or of a MutableMap as they are now
fn entries(args: &Args) -> Gc<Map> {
    match &args.target {
        Some(Value::Map(m)) => m.clone(),
        Some(Value::MMap(m)) => gc(Map { table: m.table.borrow().clone() }),
        _ => gc(Map { table: Table::new() }),
    }
}
fn keys_of(m: Gc<MMap>) -> From {
    let keys = m.table.borrow().entries.iter().map(|e| e.0.clone()).collect();
    From::Keys(m, keys)
}

fn over_entries(args: &Args, name: &'static str, f: Value, to: To) -> Flow {
    let map = entries(args);
    let size = map.table.len();
    Each::new(name, From::Entries(map), size, (f, true), to).push()
}
fn over_keys(args: &Args, name: &'static str, f: Value, to: To) -> Flow {
    let Some(Value::MMap(m)) = &args.target else { return over_entries(args, name, f, to) };
    let size = m.table.borrow().len();
    Each::new(name, keys_of(m.clone()), size, (f, true), to).push()
}

//. Map.each(fn): call function or block `fn(key, value, index)` for each key, in order
//. > [a=1, b=2].each: k, v -> print k, v
pub fn map_each(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => over_entries(args, "each", f, To::Nothing),
        None => throw("each expects a block or fn"),
    }
}
//. Map.map(fn): a list of the results of function or block `fn(key, value, index)` for each key
//. > [a=1, b=2].map(k, v -> "$k$v") == ["a1", "b2"]
pub fn map_map(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => over_entries(args, "map", f, To::Results(vec![])),
        None => throw("map expects a block or fn"),
    }
}
//. Map.filter(fn): a new map of only the keys for which function or block `fn(key, value, index)` gives true
//. > [a=1, b=2].filter(k, v -> v > 1) == [b=2]
pub fn map_filter(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => over_entries(args, "filter", f, To::KeptEntries(Table::new())),
        None => throw("filter expects a block or fn"),
    }
}
/// whether the values of a Map are true, for any, all and count without a function
fn truths(args: &Args) -> Vec<bool> {
    entries(args).table.entries.iter().map(|e| e.1.truthy()).collect()
}
//. Map.any(fn): true if function or block `fn(key, value, index)` gives true for at least one key
//. without `fn`, true if at least one value is not null or false
//. > [a=1, b=2].any(k, v -> v > 1)
pub fn map_any(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => over_keys(args, "any", f, To::Any),
        None => Value::Bool(truths(args).contains(&true)).into(),
    }
}
//. Map.all(fn): true if function or block `fn(key, value, index)` gives true for every key, or there are none
//. without `fn`, true if no value is null or false
//. > [a=1, b=2].all(k, v -> v > 0)
pub fn map_all(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => over_keys(args, "all", f, To::All),
        None => Value::Bool(!truths(args).contains(&false)).into(),
    }
}
//. Map.count(fn): for how many keys function or block `fn(key, value, index)` gives true
//. without `fn`, how many values are not null or false
//. > [a=1, b=2, c=3].count(k, v -> v > 1) == 2
pub fn map_count(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => over_keys(args, "count", f, To::Count(0)),
        None => Value::Int(truths(args).iter().filter(|t| **t).count() as i64).into(),
    }
}
//. Map.find(value): the first key with this value, and the value as a second result, or null
//. [value] what to look for, or a function or block `fn(key, value, index)` that gives true for it
//. > [a=1, b=2].find(2) == "b"
//. > key, value = [a=1, b=2].find(k, v -> v > 1); key == "b" and value == 2
pub fn map_find(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["value"]) {
        return error;
    }
    let what = param(args, 0, "value");
    if let Some(f) = block_or(args, what.clone().filter(|f| matches!(f, Value::Closure(_)))) {
        return over_keys(args, "find", f, To::Found);
    }
    if args.size() == 0 {
        return throw("find expects a value or a block");
    }
    let what = what.unwrap_or(Value::Null);
    match entries(args).table.entries.iter().find(|(_, v)| value_eq(v, &what)) {
        Some((k, v)) => Value::Result(gc(vec![k.clone(), v.clone()])).into(),
        None => Value::Null.into(),
    }
}

/// key and value as two results
fn entry(e: Option<&(Value, Value)>) -> Option<Flow> {
    e.map(|(k, v)| Value::Result(gc(vec![k.clone(), v.clone()])).into())
}
//. Map.first: the key that was added first and its value, as two results; undefined if the map is empty
//. > key, value = [a=1, b=2].first; key == "a" and value == 1
pub fn map_first(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    entry(entries(args).table.entries.first()).unwrap_or_else(|| Value::no_element(Kind::Map).into())
}
//. Map.last: the key that was added last and its value, as two results; undefined if the map is empty
pub fn map_last(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    entry(entries(args).table.entries.last()).unwrap_or_else(|| Value::no_element(Kind::Map).into())
}
fn map_extreme(args: &Gc<Args>, side: i64) -> Flow {
    let map = entries(args);
    let mut best: Option<&(Value, Value)> = None;
    for e in &map.table.entries {
        if best.is_none_or(|b| total_cmp(&e.1, &b.1) == side) {
            best = Some(e);
        }
    }
    entry(best).unwrap_or_else(|| args.get(0).cloned().unwrap_or_else(|| Value::no_element(Kind::Map)).into())
}
//. Map.min(default=undefined): the key with the smallest value, and that value, as two results
//. [default] what to give when the map is empty
//. > key, value = [a=3, b=1, c=2].min; key == "b" and value == 1
pub fn map_min(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["default"]) {
        return error;
    }
    map_extreme(args, -1)
}
//. Map.max(default=undefined): the key with the largest value, and that value, as two results
//. [default] what to give when the map is empty
//. > key, value = [a=1, b=3, c=2].max; key == "b" and value == 3
pub fn map_max(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["default"]) {
        return error;
    }
    map_extreme(args, 1)
}
/// the entries as [key, value] lists
fn pairs(args: &Args) -> Vec<Value> {
    entries(args).table.entries.iter().map(|(k, v)| Value::list(vec![k.clone(), v.clone()])).collect()
}
//. Map.toList: a list of [key, value] lists
//. > [a=1, b=2].toList == [["a", 1], ["b", 2]]
pub fn map_to_list(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if size_of(vm, &this(args)) > MOST {
        return hotel(vm, args, "_map_to_list");
    }
    Value::list(pairs(args)).into()
}

fn over_fields(vm: &mut Vm, args: &Gc<Args>, name: &'static str, to: To) -> Flow {
    let Some(f) = block_or(args, param(args, 1, "fn")) else { return throw(&format!("{} expects a block or fn", name)) };
    let Some(Value::Object(o)) = param(args, 0, "object") else { return vm.fail("Expected an Object") };
    let fields = o.pairs();
    let size = fields.len();
    Each::new(name, From::Fields(fields), size, (f, true), to).push()
}
//. Object.each(object, fn): call function or block `fn(name, value, index)` for each field
pub fn object_each(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    over_fields(vm, args, "each", To::Nothing)
}
//. Object.map(object, fn): a list of the results of function or block `fn(name, value, index)` for each field
pub fn object_map(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    over_fields(vm, args, "map", To::Results(vec![]))
}

// ---- numbers ----

//. Number.times(fn): call function or block `fn(index)` this many times, with `index` from 1
//. > 3.times: i -> print i
pub fn times(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    let n = match &args.target {
        Some(Value::Int(n)) if *n > 0 => *n,
        _ => return Value::Null.into(),
    };
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => Each::numbers("times", 1, n as u64, f, To::Nothing).push(),
        None => throw("times expects a block or fn"),
    }
}

/// the most elements a native makes a list of at once
const MAX_LIST: u64 = 1 << 20;

//. Number.to(last, fn): a list of the whole numbers from this one up to and including `last`
//. [fn] a function or block `fn(number)` to call for each number instead of making a list
//. counting is always upwards: `3.to(1)` gives the same as `1.to(3)`
//. > 1.to(4) == [1, 2, 3, 4]
//. > 1.to(3): i -> print i
pub fn to(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["to", "fn"]) {
        return error;
    }
    let (first, last) = match (&args.target, param(args, 0, "to")) {
        (Some(Value::Int(a)), Some(Value::Int(b))) => (*a.min(&b), *a.max(&b)),
        // a decimal, or no number
        _ => return hotel(vm, args, "_to_any"),
    };
    let size = last.wrapping_sub(first) as u64;
    let f = block_or(args, param(args, 1, "fn"));
    if size >= if f.is_some() { u64::MAX } else { MAX_LIST } {
        // hotel makes a long list a bit at a time, so the task can be stopped
        return hotel(vm, args, "_to_any");
    }
    let size = size + 1;
    match f {
        Some(f) => Each::numbers("to", first, size, f, To::Nothing).push(),
        None => Value::list((first..=last).map(Value::Int).collect()).into(),
    }
}

/// the same call, of the function modules/init.tl has for what the native does not do
pub fn hotel(vm: &mut Vm, args: &Gc<Args>, name: &str) -> Flow {
    match vm.get_global(name) {
        Some(f) => Flow::Call(gc(Args::from(args, f, args.method.clone(), args.target.clone()))),
        None => vm.fail(format!("no {}", name)),
    }
}

/// _fill(n, fn): a List of the results of fn(index) for 1 up to n
pub fn fill(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let n = number::to_i64(&args.arg(0)).max(0) as u64;
    let to = To::Results(Vec::with_capacity(n.min(1 << 16) as usize));
    Each::numbers("List.fill", 1, n, args.arg(1), to).push()
}

// ---- sort ----

/// a and b are equal, and nothing tells them apart: it does not matter which goes first
fn alike(a: &Value, b: &Value) -> bool {
    // the lists in them that are still to do: not by recursion, they can be nested deep
    let mut lists: Vec<(&Value, &Value)> = vec![];
    let (mut a, mut b) = (a, b);
    loop {
        let same = match (a, b) {
            (Value::Int(_), Value::Int(_)) | (Value::Str(_), Value::Str(_)) => true,
            (Value::Bool(_), Value::Bool(_)) | (Value::Null, Value::Null) => true,
            (Value::Dec(_), Value::Dec(_)) => number::to_string(a) == number::to_string(b),
            (Value::List(x), Value::List(y)) => {
                if !crate::heap::same(x, y) {
                    lists.extend(x.items.iter().zip(&y.items));
                }
                true
            }
            _ => a.same(b),
        };
        if !same {
            return false;
        }
        match lists.pop() {
            Some(next) => (a, b) = next,
            None => return true,
        }
    }
}

/// a comes before b: None when they are of different kinds, or do not have one possible order
fn before(a: &Value, b: &Value) -> Option<bool> {
    use std::cmp::Ordering;
    let order = match (a, b) {
        (Value::Int(x), Value::Int(y)) => return Some(x < y),
        (Value::Str(_), Value::Str(_)) | (Value::List(_), Value::List(_)) => crate::ops::value_cmp(a, b)?,
        _ if a.is_number() && b.is_number() => crate::ops::value_cmp(a, b)?,
        _ => return None,
    };
    match order {
        Ordering::Equal if !alike(a, b) => None,
        o => Some(o == Ordering::Less),
    }
}

/// how much a native does before it makes a call, for the task's limits and the other tasks
const PAUSE: usize = 2000;

/// items in order by a merge sort, when there is only one order for them. Two that are next to each other
/// in the result were compared, so if any two are alike in order only, that is seen
struct Merge {
    before: fn(&Value, &Value) -> Option<bool>,
    from: Vec<Value>,
    to: Vec<Value>,
    /// the size of the parts of from that are in order, and where the two being merged start
    run: usize,
    start: usize,
    /// how many elements of each of those two are in to
    taken: (usize, usize),
}
impl Merge {
    fn new(items: &[Value], before: fn(&Value, &Value) -> Option<bool>) -> Merge {
        Merge { before, from: items.to_vec(), to: Vec::with_capacity(items.len()), run: 1, start: 0, taken: (0, 0) }
    }
    /// go on, for about PAUSE elements: whether from is in order now; None if there is no one order
    fn go(&mut self) -> Option<bool> {
        let size = self.from.len();
        let mut left = PAUSE;
        while self.run < size {
            while self.start < size {
                let mid = (self.start + self.run).min(size);
                let end = (mid + self.run).min(size);
                let (mut a, mut b) = (self.start + self.taken.0, mid + self.taken.1);
                // the rest of the other part, once one has no more, is not much work
                while a < mid && b < end {
                    if left == 0 {
                        self.taken = (a - self.start, b - mid);
                        return Some(false);
                    }
                    left -= 1;
                    let second = (self.before)(&self.from[b], &self.from[a])?;
                    let next = if second { &mut b } else { &mut a };
                    self.to.push(std::mem::replace(&mut self.from[*next], Value::Null));
                    *next += 1;
                }
                for i in (a..mid).chain(b..end) {
                    self.to.push(std::mem::replace(&mut self.from[i], Value::Null));
                }
                (self.start, self.taken) = (end, (0, 0));
            }
            self.from.clear();
            std::mem::swap(&mut self.from, &mut self.to);
            (self.start, self.run) = (0, self.run * 2);
        }
        Some(true)
    }
}

/// what the sorted elements become
enum Into {
    List,
    /// a List of [key, value] lists as a Map
    Map,
    /// the elements of this list
    MutableList(Gc<MList>),
}

/// a quicksort that asks a function which of two comes first. For elements that are equal to that
/// function the order it leaves them in is the result, so how it goes about it cannot change
struct Sort {
    items: Vec<Value>,
    into: Into,
    /// the function, or that of a native that compares, called now and then
    f: Value,
    compare: Option<fn(&Value, &Value) -> i64>,
    /// tried first when it compares: the call it waits for has no answer
    merge: Option<Merge>,
    /// the parts still to do, the next one last: first and last position
    parts: Vec<(usize, usize)>,
    /// of the part being done: the pivot, taken out of its first position; where the next element to
    /// compare is, and the last one not compared
    part: (usize, usize),
    pivot: Value,
    at: usize,
    end: usize,
    busy: bool,
    started: bool,
}
impl Sort {
    fn new(items: Vec<Value>, f: Value, into: Into) -> Sort {
        let parts = if items.len() > 1 { vec![(0, items.len() - 1)] } else { vec![] };
        Sort { items, into, f, compare: None, merge: None, parts, part: (0, 0), pivot: Value::Null, at: 0, end: 0, busy: false, started: false }
    }
    /// the next two to compare: the first is before the second if the answer is true
    fn next(&mut self) -> Option<(Value, Value)> {
        loop {
            if self.busy {
                if self.at <= self.end {
                    return Some((self.items[self.at].clone(), self.pivot.clone()));
                }
                self.end_part();
            }
            let (b, e) = self.parts.pop()?;
            self.part = (b, e);
            self.pivot = self.items[b].clone();
            (self.at, self.end, self.busy) = (b + 1, e, true);
        }
    }
    fn end_part(&mut self) {
        let (b, e) = self.part;
        self.busy = false;
        self.items[self.end] = std::mem::replace(&mut self.pivot, Value::Null);
        if e > self.end + 1 {
            self.parts.push((self.end + 1, e));
        }
        if self.end > b + 1 {
            self.parts.push((b, self.end - 1));
        }
    }
    fn answer(&mut self, before: bool) {
        if before {
            self.items[self.at - 1] = self.items[self.at].clone();
            self.at += 1;
        } else {
            self.items.swap(self.at, self.end);
            self.end -= 1;
        }
    }
    fn result(&mut self, vm: &mut Vm) -> Flow {
        let items = std::mem::take(&mut self.items);
        match &self.into {
            Into::List => Value::list(items).into(),
            Into::Map => {
                let mut table = Table::new();
                for pair in &items {
                    if let Value::List(l) = pair {
                        table.set(l.items[0].clone(), l.items[1].clone());
                    }
                }
                Value::Map(gc(Map { table })).into()
            }
            Into::MutableList(l) => {
                if let Some(f) = vm.change(l) {
                    return f;
                }
                *l.items.borrow_mut() = items;
                Value::MList(l.clone()).into()
            }
        }
    }
    /// a call that compares two, for the task's limits and the other tasks
    fn pause(&mut self, vm: &mut Vm, two: (Value, Value)) -> Step {
        vm.spend(PAUSE as i64);
        let two = vm.args_for(self.f.clone(), [two.0, two.1]);
        call(vm, two)
    }
    /// go on with the merge sort, if that is what it does
    fn merge(&mut self, vm: &mut Vm) -> Option<Step> {
        match self.merge.as_mut()?.go() {
            Some(true) => {
                self.items = self.merge.take()?.from;
                Some(self.end(vm))
            }
            Some(false) => Some(self.pause(vm, (Value::Null, Value::Null))),
            None => {
                self.merge = None;
                None
            }
        }
    }
    fn step(&mut self, vm: &mut Vm) -> Step {
        let mut left = PAUSE;
        match self.next() {
            Some((a, b)) if self.compare.is_none() => {
                let two = vm.args_for(self.f.clone(), [a, b]);
                call(vm, two)
            },
            Some(mut two) => loop {
                left -= 1;
                if left == 0 {
                    return self.pause(vm, two);
                }
                let order = self.compare.unwrap()(&two.0, &two.1);
                self.answer(order == -1);
                match self.next() {
                    Some(next) => two = next,
                    None => return self.end(vm),
                }
            },
            None => self.end(vm),
        }
    }
    fn end(&mut self, vm: &mut Vm) -> Step {
        match self.result(vm) {
            Flow::Value(v) => Step::Done(v),
            Flow::Throw(e) => Step::Throw(e),
            _ => unreachable!(),
        }
    }
}
impl NativeFrame for Sort {
    fn name(&self) -> &str {
        "sort"
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if self.merge.is_some() {
            if let Some(step) = self.merge(vm) {
                return step;
            }
        } else if self.started {
            self.answer(match self.compare {
                Some(_) => matches!(value, Value::Int(-1)),
                None => value.first().truthy(),
            });
        }
        self.started = true;
        self.step(vm)
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        if is_jump(vm, &error, &vm.syms.continue_) {
            return self.step(vm);
        }
        if is_jump(vm, &error, &vm.syms.break_) {
            self.end_part();
            return self.step(vm);
        }
        Step::Pass(error)
    }
    fn trace(&self, t: &mut Tracer) {
        t.values(&self.items);
        t.values([&self.f, &self.pivot]);
        if let Some(m) = &self.merge {
            t.values(&m.from);
            t.values(&m.to);
        }
        if let Into::MutableList(l) = &self.into {
            t.gc(l);
        }
    }
}

/// items sorted by function f
fn sort_by(items: Vec<Value>, f: Value, into: Into) -> Flow {
    Flow::Push(Box::new(Sort::new(items, f, into)))
}
/// items sorted by compare, which `name` is as a native
fn sort_plain(
    vm: &mut Vm,
    items: Vec<Value>,
    before: fn(&Value, &Value) -> Option<bool>,
    compare: fn(&Value, &Value) -> i64,
    name: &str,
    into: Into,
) -> Flow {
    let mut merge = Merge::new(&items, before);
    let merge = match merge.go() {
        Some(true) => return Sort { items: merge.from, ..Sort::new(vec![], Value::Null, into) }.result(vm),
        Some(false) => Some(merge),
        None => None,
    };
    let f = vm.get_global(name).unwrap_or(Value::Null);
    Flow::Push(Box::new(Sort { compare: Some(compare), merge, ..Sort::new(items, f, into) }))
}

//. List.sort(fn): a new list with the elements in order, from small to large
//. [fn] a function or block `fn(a, b)` that gives true if `a` must come before `b`
//. > [3, 1, 2].sort == [1, 2, 3]
//. > ["ccc", "a", "bb"].sort(a, b -> a.size > b.size) == ["ccc", "bb", "a"]
//
//. Set.sort(fn): a list of the elements in order, from small to large, see `List.sort`
pub fn sort(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    let items = elements(vm, &this(args));
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => sort_by(items, f, Into::List),
        None => sort_plain(vm, items, before, total_cmp, "compare", Into::List),
    }
}
//. MutableList.sortInPlace(fn): put the elements in order, see `List.sort`; returns the list
//. it sorts the elements the list has at the start: what `fn` changes in the list is lost
pub fn sort_in_place(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    let Some(Value::MList(list)) = &args.target else { return vm.fail("expected a MutableList") };
    let items = list.items.borrow().clone();
    let into = Into::MutableList(list.clone());
    match block_or(args, param(args, 0, "fn")) {
        Some(f) => sort_by(items, f, into),
        None => sort_plain(vm, items, before, total_cmp, "compare", into),
    }
}

/// entry a before entry b: by value, equal values by key
fn entry_before(a: &Value, b: &Value) -> Option<bool> {
    let (Value::List(a), Value::List(b)) = (a, b) else { return None };
    let (a, b) = (&a.items, &b.items);
    // equal in order, but not alike: that leaves it to the keys, which are all different
    match crate::ops::value_cmp(&a[1], &b[1])? {
        std::cmp::Ordering::Equal => before(&a[0], &b[0]),
        o => before(&a[1], &b[1]).map(|_| o == std::cmp::Ordering::Less),
    }
}
//. Map.sort(fn): a new map in the order of the values, from small to large
//. [fn] a function or block `fn(a, b)` that gives true if `a` must come before `b`; both are [key, value] lists
//. > [a=3, b=1, c=2].sort == [b=1, c=2, a=3]
//. > [b=1, a=2].sort(x, y -> x[1] < y[1]) == [a=2, b=1]
pub fn map_sort(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(error) = refused(vm, args, &["fn"]) {
        return error;
    }
    let items = pairs(args);
    if let Some(f) = block_or(args, param(args, 0, "fn")) {
        return sort_by(items, f, Into::Map);
    }
    sort_plain(vm, items, entry_before, entry_cmp, "_entry_cmp", Into::Map)
}
fn entry_cmp(a: &Value, b: &Value) -> i64 {
    let (Value::List(a), Value::List(b)) = (a, b) else { return 0 };
    match total_cmp(&a.items[1], &b.items[1]) {
        0 => total_cmp(&a.items[0], &b.items[0]),
        order => order,
    }
}
/// _entry_cmp(a, b): compare for two [key, value] lists, by value and then by key
pub fn entry_cmp_native(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(entry_cmp(&args.arg(0), &args.arg(1))).into()
}

/// what these methods get more than their parameters may be undefined, as for a function in hotel; they
/// look at their parameters themselves (refused)
pub fn allow_undefineds(vm: &mut Vm) {
    // natives of other files
    let others = [
        ("String", "find"), ("String", "times"), ("Bytes", "find"), ("MutableBytes", "find"), ("MutableMap", "each"),
        ("Set", "indexOf"), ("MutableSet", "indexOf"),
    ];
    for name in [
        "each", "map", "filter", "find", "reduce", "sort", "sortInPlace", "min", "max", "times", "split", "replace", "join",
        "any", "all", "count", "to", "isEmpty", "indexOf",
    ] {
        for kind in [
            "List", "MutableList", "Map", "MutableMap", "Set", "MutableSet", "Args", "Bytes", "MutableBytes",
            "IdentitySet", "String", "Int",
        ] {
            if others.contains(&(kind, name)) {
                continue;
            }
            let methods = super::methods_of(vm, kind);
            if let Some(Value::Native(n)) = methods.as_ref().and_then(|m| m.get(&Str::sym(name))) {
                n.undef.set(!0);
            }
        }
    }
    // these have no parameters, so what they are given is not looked at
    for (kind, names) in [("Map", ["first", "last", "toList"].as_slice()), ("MutableMap", &["toList"])] {
        let methods = super::methods_of(vm, kind);
        for name in names {
            if let Some(Value::Native(n)) = methods.as_ref().and_then(|m| m.get(&Str::sym(name))) {
                n.undef.set(!0);
            }
        }
    }
}
