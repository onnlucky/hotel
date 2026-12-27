// The methods of the VM's kinds of values: String, List, Map, Set, Args, the mutables, numbers,
// and the globals that make them (Object, MutableList, MutableMap, Env, Int).

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;

use crate::args::Args;
use crate::collections::{List, MList, MMap, Map, Object, Table};
use crate::heap::{gc, Gc};
use crate::number;
use crate::ops::value_cmp;
use crate::undefined::{Cause, Kind};
use crate::value::{Str, Value};
use crate::vm::{Class, Flow, NativeFn, Opaque, Vm};

// ---- Buffer ----

pub struct Buffer {
    pub data: RefCell<Vec<u8>>,
    /// how many bytes at the front of data were read
    pub read: RefCell<usize>,
    /// how far rewind goes back: what was read before a write is gone, also while it is still in data
    pub floor: Cell<usize>,
    /// where the last find looked in vain, so the next one can go on from there
    pub looked: RefCell<Option<super::buffers::Looked>>,
    pub lock: crate::task::Lock,
}
impl Buffer {
    pub fn from_bytes(b: Vec<u8>) -> Buffer {
        Buffer { data: RefCell::new(b), read: RefCell::new(0), floor: Cell::new(0), looked: RefCell::new(None), lock: Default::default() }
    }
    pub fn bytes(&self) -> Vec<u8> {
        self.data.borrow()[*self.read.borrow()..].to_vec()
    }
    pub fn take_string(&self) -> String {
        let s = String::from_utf8_lossy(&self.data.borrow()[*self.read.borrow()..]).into_owned();
        *self.read.borrow_mut() = self.data.borrow().len();
        s
    }
}
impl Opaque for Buffer {
    fn kind_name(&self) -> &'static str {
        "Buffer"
    }
    fn lock(&self) -> Option<&crate::task::Lock> {
        Some(&self.lock)
    }
}

fn buffer_of(args: &Args) -> Option<Gc<Buffer>> {
    match args.this()? {
        Value::Opaque(o) => crate::vm::downcast_opaque::<Buffer>(o),
        _ => None,
    }
}

// ---- helpers ----

fn tl_int_or(v: Option<&Value>, d: i64) -> i64 {
    match v {
        Some(Value::Int(i)) => *i,
        Some(v @ (Value::Float(_) | Value::Dec(_) | Value::Big(_))) => number::to_i64(v),
        _ => d,
    }
}

/// 1 based, negative from the end; None when out of range (at_offset)
pub fn at_offset(v: Option<&Value>, size: usize) -> Option<usize> {
    let at = match v? {
        Value::Int(i) => *i,
        v @ (Value::Float(_) | Value::Dec(_)) => number::to_i64(v),
        _ => return None,
    };
    let size = size as i64;
    let at = if at < 0 { size + at + 1 } else { at };
    if at <= 0 || at > size {
        return None;
    }
    Some((at - 1) as usize)
}

/// 1 based, wrapping continuously around 1..=size via floored modulo; None when empty or not a number (at_offset_wrap)
pub fn at_offset_wrap(v: Option<&Value>, size: usize) -> Option<usize> {
    if size == 0 {
        return None;
    }
    let at = match v? {
        Value::Int(i) => *i,
        v @ (Value::Float(_) | Value::Dec(_)) => number::to_i64(v),
        _ => return None,
    };
    Some(((at as i128) - 1).rem_euclid(size as i128) as usize)
}

/// the offset and length of first to last (sub_offset)
pub fn sub_offset(first: i64, last: i64, size: usize) -> (usize, usize) {
    let size = size as i64;
    let mut first = if first < 0 { size + first + 1 } else { first };
    if first <= 0 {
        first = 1;
    }
    if first > size {
        return (0, 0);
    }
    let mut last = if last < 0 { size + last + 1 } else { last };
    if last < first {
        return (0, 0);
    }
    if last >= size {
        last = size;
    }
    ((first - 1) as usize, (last - first + 1) as usize)
}

fn this(args: &Args) -> Value {
    args.target.clone().unwrap_or(Value::Null)
}

/// a kind of value with a class: the class is the global (under each name), its
/// methods those of the values of the kind (init.tl adds more with _install_method)
pub fn install_class(
    vm: &mut Vm,
    kind: &'static str,
    globals: &[&str],
    ctor: Option<NativeFn>,
    methods: &[(&str, Option<NativeFn>)],
    statics: &[(&str, Option<NativeFn>)],
) -> Gc<Class> {
    let ctor = ctor.map(|f| Value::Native(Vm::native_fn(kind, f)));
    let cls = Vm::class(kind, ctor, Vm::methods(methods), Vm::methods(statics));
    let k = vm.kind(kind);
    *k.klass.borrow_mut() = None;
    *k.cls.borrow_mut() = Some(cls.clone());
    for g in globals {
        vm.global(g, Value::Class(cls.clone()));
    }
    cls
}

pub fn install_kind(vm: &mut Vm, kind: &'static str, methods: &[(&str, Option<NativeFn>)]) -> Gc<Object> {
    let klass = Vm::methods(methods);
    let k = vm.kind(kind);
    *k.klass.borrow_mut() = Some(klass.clone());
    klass
}

pub fn install(vm: &mut Vm) {
    use super::tables as t;
    install_class(vm, "String", &["String"], None, t::STRING, t::STRING_STATICS);
    install_class(vm, "List", &["List"], Some(super::lists::list_new), t::LIST, t::LIST_STATICS);
    install_class(vm, "MutableList", &["MutableList"], None, t::MUTABLELIST, t::MUTABLELIST_STATICS);
    install_class(vm, "Map", &["Map"], Some(super::maps::map_call), t::MAP, t::MAP_STATICS);
    install_class(vm, "MutableMap", &["MutableMap"], None, t::MUTABLEMAP, t::MUTABLEMAP_STATICS);
    install_class(vm, "Set", &["Set"], Some(super::sets::set_call), t::SET, t::SET_STATICS);
    install_class(vm, "MutableSet", &["MutableSet"], None, t::MUTABLESET, &[]);
    install_class(vm, "Args", &["Args"], Some(args_new), t::ARGS, t::ARGS_STATICS);
    install_class(vm, "Bytes", &["Bytes"], Some(super::buffers::bytes_new), t::BYTES, t::BYTES_STATICS);
    install_class(vm, "MutableBytes", &["MutableBytes"], None, t::MUTABLEBYTES, &[]);
    install_class(vm, "IdentitySet", &["IdentitySet"], None, t::IDENTITYSET, t::IDENTITYSET_STATICS);
    install_class(vm, "WeakMap", &["WeakMap"], None, t::WEAKMAP, t::WEAKMAP_STATICS);
    install_class(vm, "WeakValueMap", &["WeakValueMap"], None, t::WEAKMAP, t::WEAKVALUEMAP_STATICS);
    install_class(vm, "Image", &["Image"], None, t::IMAGE, t::IMAGE_STATICS);
    if let Some(Value::Class(list)) = vm.get_global("List") {
        for (name, f) in [("add", list_add_inplace as crate::vm::InPlaceFn), ("slice", list_slice_inplace)] {
            if let Some(Value::Native(n)) = list.methods.borrow().get(&Str::sym(name)) {
                n.inplace.set(Some(f));
            }
        }
    }

    // the numbers: their methods as objects, the globals objects with the static methods
    let int = install_kind(vm, "Int", t::K_INT);
    install_kind(vm, "Float", t::K_FLOAT);
    install_kind(vm, "Num", t::K_NUM);
    install_kind(vm, "Decimal", t::K_DECIMAL);
    let statics = |vm: &mut Vm, name: &str, table: &[(&str, Option<NativeFn>)], kind: &'static str| {
        let o = Vm::methods(table);
        let methods = vm.kind(kind).klass.borrow().clone().map(Value::Object).unwrap_or(Value::Null);
        o.set_in_place(&Str::sym("_methods"), methods);
        vm.global(name, Value::Object(o));
    };
    let _ = int;
    statics(vm, "Int", t::K_INTSTATIC, "Int");
    statics(vm, "Num", t::K_NCONSTRUCTOR, "Num");
    statics(vm, "Float", t::K_FCONSTRUCTOR, "Float");
    statics(vm, "Decimal", t::K_DCONSTRUCTOR, "Decimal");
    install_kind(vm, "Bool", t::K_BOOL);
    install_kind(vm, "Function", t::K_BCLOSURE);
    install_kind(vm, "BLazy", t::K_BLAZY);
    install_kind(vm, "BLazyData", t::K_BLAZYDATA);
    install_kind(vm, "Native", t::K_NATIVE);
    install_kind(vm, "Buffer", t::K_BUFFER);
    vm.global("Buffer", Value::Object(Vm::methods(t::K_BUFFERSTATIC)));
    install_kind(vm, "Regex", t::K_REGEX);
    vm.global("Regex", Value::Object(Vm::methods(t::K_REGEXSTATIC)));
    install_kind(vm, "Match", t::K_MATCH);
    install_kind(vm, "StackTrace", t::K_STACKTRACE);
    install_kind(vm, "Frame", t::K_FRAME);

    // an object, init.tl installs each, map and filter
    vm.global("Object", Value::Object(Vm::methods(t::K_CONSTRUCTOR)));
    let env = Vm::class("Env", None, Object::empty(), Vm::methods(&[("localObject", Some(env_local_object as NativeFn)), ("current", Some(super::io::env_current as NativeFn))]));
    vm.global("Env", Value::Class(env));
}

//. String.toString: the string itself
pub fn self_(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    this(args).into()
}

// ---- String ----

fn target_str(args: &Args) -> Str {
    match &args.target {
        Some(Value::Str(s)) => s.clone(),
        _ => Str::empty(),
    }
}

//. String.size: how many characters (unicode code points) the string has; see `byteSize` for its bytes
pub fn string_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_str(args).len() as i64).into()
}
//. String.get(index): the character at `index`, as a string, or undefined past the end; `s[index]` does the same
//. [index] counts from 1, or from the end when negative
//. > "hello"[1] == "h" and "hello"[-1] == "o"
pub fn string_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let at = match args.get(0) {
        None | Some(Value::Null) => Some(0),
        v => at_offset(v, s.len()),
    };
    match at {
        Some(at) if at < s.len() => match s.as_str().get(s.byte_offset(at)..).and_then(|t| t.chars().next()) {
            Some(c) => Value::Str(Str::of_char(c)).into(),
            None => Value::no_index(args.get(0), s.len(), Kind::Str).into(),
        },
        _ => Value::no_index(args.get(0), s.len(), Kind::Str).into(),
    }
}
//. String.slice(first, last): the part from index `first` up to and including `last`; `s[2:4]` does the same
//. > "hello"[2:4] == "ell" and "hello"[-2:] == "lo"
pub fn string_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let first = tl_int_or(args.get(0), 1);
    let last = tl_int_or(args.get(1), -1);
    let (offset, len) = sub_offset(first, last, s.len());
    if len == 0 {
        return Value::Str(Str::empty()).into();
    }
    Value::Str(s.sub(offset, len)).into()
}
//. String.startsWith(text, from=1): true if the string begins with `text`, or has it at index `from`
//. > "hello".startsWith("he") and "hello".startsWith("llo", 3)
pub fn string_starts_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let Some(Value::Str(p)) = args.get(0) else { return vm.fail("startsWith expects a String") };
    let from = tl_int_or(args.get(1), 1);
    let from = if from < 0 { s.len() as i64 + from + 1 } else { from }.max(1) as usize - 1;
    if from > s.len() {
        return Value::Bool(p.is_empty()).into();
    }
    let rest = &s.as_str()[s.byte_offset(from)..];
    Value::Bool(rest.starts_with(p.as_str())).into()
}
//. String.endsWith(text): true if the string ends with `text`
pub fn string_ends_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let Some(Value::Str(p)) = args.get(0) else { return vm.fail("endsWith expects a String") };
    Value::Bool(s.as_str().ends_with(p.as_str())).into()
}
//. String.cat(*strings): a new string of this one followed by the others
//. > "a".cat("b", "c") == "abc"
pub fn string_cat(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut s = target_str(args).to_string();
    for v in args.positional() {
        s.push_str(crate::print::text_of(&v).as_str());
    }
    Value::string(s).into()
}
//. String.code(index=1): the number (unicode code point) of the character at `index`, or undefined past the end
//. > "a".code == 97 and 97.toChar == "a"
pub fn string_code(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let at = match args.get(0) {
        None | Some(Value::Null) => Some(0),
        v => at_offset(v, s.len()),
    };
    match at.and_then(|a| s.code_at(a)) {
        Some(c) => Value::Int(c as i64).into(),
        None => Value::no_index(args.get(0), s.len(), Kind::Str).into(),
    }
}
pub fn string_upper(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(target_str(args).as_str().to_uppercase()).into()
}
pub fn string_lower(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(target_str(args).as_str().to_lowercase()).into()
}
/// whitespace as trim takes it: ascii spaces and control characters, and unicode's other spaces
fn is_space_code(c: char) -> bool {
    let c = c as u32;
    c <= 32 || c == 127 || matches!(c, 0x85 | 0xA0 | 0x1680 | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF) || (0x2000..=0x200A).contains(&c)
}

/// text without the spaces, or else chars, at its start and end
pub fn trimmed<'a>(text: &'a str, chars: Option<&str>) -> &'a str {
    text.trim_matches(|c: char| match chars {
        Some(cs) => cs.contains(c),
        None => is_space_code(c),
    })
}

//. String.trim(chars): the string without the spaces, tabs and new lines at its start and end
//. [chars] a string of the characters to remove instead
//. > " hi\n".trim == "hi"
//. > "--hi-".trim("-") == "hi"
pub fn string_trim(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(s)) = args.target.clone() else { return Value::Null.into() };
    let chars = args.get(0).and_then(|c| c.as_str()).map(|c| c.as_str());
    let t = trimmed(s.as_str(), chars);
    if t.len() == s.as_str().len() {
        return Value::Str(s).into();
    }
    Value::str(t).into()
}

// ---- numbers ----

//. Number.round(digits=0, rounding): the number rounded to `digits` digits after the point
//. [rounding] what to do with 2.5: "half" gives 3 (default), "even" 2; also "floor", "ceil", "trunc"
//. > 2.5.round == 3
//. > 3.14159.round(2) == 3.14
//. > toString(5.round(2)) == "5.00"
pub fn number_round(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = this(args);
    let digits = args.get(0).filter(|d| !d.is_null()).map(number::to_i64);
    let mode = match super::numbers::rounding_arg(vm, args, 1) {
        Ok(m) => m,
        Err(f) => return f,
    };
    match number::round(&v, digits, mode) {
        Ok(r) => r.into(),
        Err(e) => vm.fail(e),
    }
}
//. Number.floor: the number rounded down to a whole number: `-1.5.floor == -2`
pub fn number_floor(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::floor_ceil(&this(args), false).into()
}
//. Number.ceil: the number rounded up to a whole number: `1.2.ceil == 2`
pub fn number_ceil(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::floor_ceil(&this(args), true).into()
}
//. Number.trunc: the number without its digits after the point: `-1.5.trunc == -1`
pub fn number_trunc(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::trunc(&this(args)).into()
}
//. Number.abs: the absolute value: the number without its minus sign
pub fn number_abs(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = this(args);
    if value_cmp(&v, &Value::Int(0)) == Some(Ordering::Less) {
        return number::neg(&v).into();
    }
    v.into()
}
//. Number.toChar: the character with this number (unicode code point), as a string; throws if there is none
//. > 97.toChar == "a" and "a".code == 97
pub fn number_to_char(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let n = number::to_i64(&this(args));
    match char::from_u32(n as u32) {
        Some(c) if n >= 0 => Value::Str(Str::of_char(c)).into(),
        _ => vm.fail(format!("toChar: {} is no code point", n)),
    }
}

/// the operands of an operator method: lhs and rhs, by name or as this and the argument
fn lhs_rhs(vm: &Vm, args: &Args) -> (Value, Value) {
    let l = args.get_named(&vm.syms.lhs).cloned().or_else(|| args.target.clone()).unwrap_or(Value::Null);
    let r = args.get_named(&vm.syms.rhs).cloned().or_else(|| args.get(0).cloned()).unwrap_or(Value::Null);
    (l, r)
}
fn binop(vm: &mut Vm, args: &Gc<Args>, name: &str) -> Flow {
    let (l, r) = lhs_rhs(vm, args);
    let f = vm.get_global(name).unwrap();
    Flow::Call(gc(Args::new(f, vec![l, r])))
}
pub fn number_op_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "add")
}
pub fn number_op_sub(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "sub")
}
pub fn number_op_mul(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "mul")
}
pub fn number_op_div(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "div")
}
pub fn number_lt(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "lt")
}
pub fn number_lte(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "lte")
}
pub fn number_gt(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "gt")
}
pub fn number_gte(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "gte")
}

// ---- List ----

//. List.size: how many elements there are
pub fn list_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &this(args) {
        Value::List(l) => Value::Int(l.items.len() as i64).into(),
        _ => Value::Int(0).into(),
    }
}
//. List.get(index, default=undefined, wrap=false): the element at `index`; `list[index]` does the same
//. [index] counts from 1, or from the end when negative: -1 is the last element
//. [default] what to give when `index` is outside the list
//. [wrap] true to go around: past the end comes the first element again
//. > [1, 2, 3].get(4, 0) == 0 and [1, 2, 3].get(4, wrap=true) == 1
//. List.toList: the list itself
pub fn list_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::List(l) = this(args) else { return Value::undef().into() };
    let wrap = args.named("wrap").is_some_and(|v| v.truthy());
    let at = if wrap { at_offset_wrap(args.get(0), l.items.len()) } else { at_offset(args.get(0), l.items.len()) };
    match at {
        Some(at) => l.items[at].clone().into(),
        None => args.get(1).cloned().unwrap_or_else(|| Value::no_index(args.get(0), l.items.len(), Kind::List)).into(),
    }
}
fn slice_of(items: &[Value], args: &Args) -> Value {
    let first = tl_int_or(args.get(0), 0);
    let last = tl_int_or(args.get(1), -1);
    let (offset, len) = sub_offset(first, last, items.len());
    Value::list(items[offset..offset + len].to_vec())
}
//. List.slice(first, last): a new list from index `first` up to and including `last`; `list[2:4]` does the same
//. > [1, 2, 3, 4][2:3] == [2, 3] and [1, 2, 3, 4][:-2] == [1, 2, 3]
pub fn list_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    super::lists::with_items(args, |items| slice_of(items, args)).into()
}
pub fn list_first(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    super::lists::with_items(args, |items| items.first().cloned()).unwrap_or_else(|| Value::no_element(Kind::List)).into()
}
pub fn list_last(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    super::lists::with_items(args, |items| items.last().cloned()).unwrap_or_else(|| Value::no_element(Kind::List)).into()
}
/// the capacity of a list made by changing one: room to grow, for when it changes in place later
fn grow(n: usize) -> usize {
    (n + n / 2).max(4)
}
//. List.add(*values): a new list with the values added at the end
//. > [1].add(2, 3) == [1, 2, 3]
pub fn list_add(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::List(l) = this(args) else { return Value::list(args.positional()).into() };
    if args.size() == 0 {
        return Value::List(l).into();
    }
    let mut items = Vec::with_capacity(grow(l.items.len() + args.size()));
    items.extend(l.items.iter().cloned());
    items.extend(args.positional());
    Value::list(items).into()
}
fn list_add_inplace(_vm: &mut Vm, a: &mut Args) -> Option<Value> {
    if a.names.is_some() {
        return None;
    }
    // one value, as in a loop: no Vec for the values
    if a.size() == 1 {
        let v = a.arg(0);
        let Some(Value::List(l)) = &mut a.target else { return None };
        if !v.acyclic() {
            Gc::note_change(l);
        }
        Gc::get_mut_acyclic(l)?.items.push(v);
        return a.target.take();
    }
    let values = a.positional();
    let Some(Value::List(l)) = &mut a.target else { return None };
    if values.iter().any(|v| !v.acyclic()) {
        Gc::note_change(l);
    }
    Gc::get_mut_acyclic(l)?.items.extend(values);
    a.target.take()
}
fn list_slice_inplace(_vm: &mut Vm, a: &mut Args) -> Option<Value> {
    if a.names.is_some() {
        return None;
    }
    let first = tl_int_or(a.get(0), 0);
    let last = tl_int_or(a.get(1), -1);
    let Some(Value::List(l)) = &mut a.target else { return None };
    let list = Gc::get_mut_acyclic(l)?;
    let (offset, len) = sub_offset(first, last, list.items.len());
    list.items.truncate(offset + len);
    list.items.drain(..offset);
    a.target.take()
}

// ---- Map ----

//. Map.size: how many keys the map has
pub fn map_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &this(args) {
        Value::Map(m) => Value::Int(m.table.len() as i64).into(),
        _ => Value::Int(0).into(),
    }
}
//. Map.get(key, default=undefined): the value of `key`, or `default` if the map does not have it
//. `map[key]` does the same, without a default
//. > [a=1].get("b", 0) == 0
pub fn map_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::Map(m) = this(args) else { return Value::undef().into() };
    match m.table.get(&args.arg(0)) {
        Some(v) => v.clone().into(),
        None => args.get(1).cloned().unwrap_or_else(|| Value::no_key(&args.arg(0))).into(),
    }
}
//. Map.has(key): true if the map has this key, also when its value is null
pub fn map_has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::Map(m) = this(args) else { return Value::Bool(false).into() };
    Value::Bool(m.table.has(&args.arg(0))).into()
}

// ---- Args ----

fn target_args(args: &Args) -> Gc<Args> {
    match &args.target {
        Some(Value::Args(a)) => a.clone(),
        _ => Args::empty(),
    }
}
fn missing_argument(at: &Value) -> Value {
    Value::undef_cause(Cause::Argument(at.clone()))
}
//. Args.size: how many arguments there are, not counting named ones
pub fn args_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_args(args).size() as i64).into()
}
//. Args.get(key, default=undefined): the argument at a position (from 1) or with a name; `args[key]` does the same
//. > greet = (-> "hi " + args.get("name", "you")); greet(name="Bo") == "hi Bo"
pub fn args_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = target_args(args);
    let v = args.get(0).cloned();
    match &v {
        None | Some(Value::Int(_)) | Some(Value::Float(_)) => {
            let at = match &v {
                None => Some(0),
                v => at_offset(v.as_ref(), a.size()),
            };
            if let Some(r) = at.and_then(|at| a.get(at)) {
                return r.clone().into();
            }
            if args.size() > 1 {
                return args.arg(1).into();
            }
            missing_argument(&v.unwrap_or(Value::Int(1))).into()
        }
        Some(Value::Str(s)) => {
            if let Some(r) = s.find_sym().and_then(|sym| a.get_named(&sym)) {
                return r.clone().into();
            }
            if args.size() > 1 {
                return args.arg(1).into();
            }
            missing_argument(&Value::Str(s.clone())).into()
        }
        Some(v) => vm.fail(format!("args.get expects a number or a name, not {}", vm.preview(v))),
    }
}
//. Args.slice(first, last): a list of the arguments from `first` up to and including `last`, without the named ones
//. > rest = (-> args[2:]); rest(1, 2, 3) == [2, 3]
pub fn args_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    slice_of(&target_args(args).positional(), args).into()
}
//. Args.block(*values): call the block that was passed, with these values; throws if there is none
//. `args["block"]` gives the block itself, `args.has("block")` tells if there is one
//. > twice = (-> args.block(1) + args.block(2)); (twice: x -> x * 10) == 30
pub fn args_block(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = target_args(args);
    match a.block().filter(|b| !b.is_null()) {
        Some(block) if vm.is_callable(block) => Flow::Call(gc(Args::from(args, block.clone(), None, None))),
        Some(value) => value.clone().into(),
        None => match a.code().and_then(|c| c.name().cloned()) {
            Some(name) => vm.fail(format!("{} expects a block", name)),
            None => vm.fail("expected a block"),
        },
    }
}
//. Args.this: the object the method was called on
pub fn args_this(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).target.clone().unwrap_or(Value::Null).into()
}
//. Args.names: the named arguments as an object
pub fn args_names(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Object(Object::from_pairs(target_args(args).named_pairs())).into()
}
//. Args.msg: the name of the method that was called
pub fn args_msg(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).method.clone().map(Value::Str).unwrap_or(Value::Null).into()
}
//. Args.lhs: in a method for an operator, the value left of it
pub fn args_lhs(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).get_named(&vm.syms.lhs).cloned().unwrap_or(Value::Null).into()
}
//. Args.rhs: in a method for an operator, the value right of it
pub fn args_rhs(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).get_named(&vm.syms.rhs).cloned().unwrap_or(Value::Null).into()
}
pub fn args_has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = target_args(args);
    match args.get(0) {
        None | Some(Value::Int(_)) | Some(Value::Float(_)) => {
            let at = at_offset(args.get(0), a.size());
            Value::Bool(at.and_then(|at| a.get(at)).is_some()).into()
        }
        Some(Value::Str(s)) => Value::Bool(s.find_sym().is_some_and(|sym| a.get_named(&sym).is_some())).into(),
        Some(_) => vm.fail("Expected an index or name"),
    }
}
//. Args.first: the first argument, not counting named ones
pub fn args_first(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = target_args(args);
    a.get(0).cloned().unwrap_or_else(|| missing_argument(&Value::Int(1))).into()
}
//. Args.last: the last argument, not counting named ones
pub fn args_last(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = target_args(args);
    let n = a.size();
    (if n > 0 { a.get(n - 1).cloned() } else { None }).unwrap_or_else(|| missing_argument(&Value::Int(-1))).into()
}
//. Args.invoke(fn): call a function with these arguments
//. > Args(1, 2).invoke(print)  #. the same as print(1, 2)
pub fn args_invoke(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = args.get(0).cloned() else { return vm.fail("invoke require a function to call") };
    Flow::Call(gc(Args::from(&target_args(args), f, None, None)))
}
/// Args(...): the arguments of this call
pub fn args_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut a = (**args).clone();
    a.target = None;
    a.method = None;
    Value::Args(gc(a)).into()
}
//. Args.from(list, object): new arguments from a list, and an object of named ones
pub fn args_from(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let list = match args.get(0) {
        None | Some(Value::Null) => vec![],
        Some(Value::List(l)) => l.items.clone(),
        Some(v) => return vm.fail(format!("args[1] must be a list, not '{}'", crate::print::tl_str(v))),
    };
    let named = match args.get(1) {
        None | Some(Value::Null) => vec![],
        Some(Value::Object(o)) => o.pairs(),
        Some(v) => return vm.fail(format!("args[2] must be an object, not '{}'", crate::print::tl_str(v))),
    };
    if named.is_empty() {
        return Value::Args(gc(Args::new(Value::Null, list))).into();
    }
    let mut names = vec![Value::Null; list.len()];
    let mut data = list;
    for (k, v) in named {
        names.push(Value::Str(k));
        data.push(v);
    }
    Value::Args(gc(Args::with_names(Value::Null, data, Some(gc(List::new(names)))))).into()
}
//. Args.namesmap: the named arguments as a map
pub fn args_namesmap(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut table = Table::new();
    for (k, v) in target_args(args).named_pairs() {
        table.set(Value::Str(k), v);
    }
    Value::Map(gc(Map { table })).into()
}

// ---- MutableList ----

fn target_mlist(args: &Args) -> Option<Gc<MList>> {
    match &args.target {
        Some(Value::MList(l)) => Some(l.clone()),
        _ => None,
    }
}
pub fn mlist_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_mlist(args).map_or(0, |l| l.items.borrow().len()) as i64).into()
}
pub fn mlist_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return Value::undef().into() };
    let items = l.items.borrow();
    let wrap = args.named("wrap").is_some_and(|v| v.truthy());
    let at = if wrap { at_offset_wrap(args.get(0), items.len()) } else { at_offset(args.get(0), items.len()) };
    match at {
        Some(at) => items[at].clone().into(),
        None => args.get(1).cloned().unwrap_or_else(|| Value::no_index(args.get(0), items.len(), Kind::List)).into(),
    }
}
//. MutableList.set(index, value): replace the element at `index`; `list[index] = value` does the same
//. past the end the list grows, with null for the elements in between; returns the value
pub fn mlist_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("set expects a MutableList") };
    let at = tl_int_or(args.get(0), 0);
    let v = args.arg(1);
    let len = l.items.borrow().len() as i64;
    let at = if at < 0 { len + at + 1 } else { at };
    if at <= 0 {
        return vm.fail("index out of range");
    }
    if at > super::lists::MAX_LIST_LEN as i64 {
        return vm.fail(format!("index {} exceeds maximum list size {}", at, super::lists::MAX_LIST_LEN));
    }
    if let Some(f) = vm.change(&l) {
        return f;
    }
    let mut items = l.items.borrow_mut();
    let at = at as usize - 1;
    if at >= items.len() {
        items.resize(at + 1, Value::Null);
    }
    items[at] = v.clone();
    v.into()
}
//. MutableList.add(*values): add the values at the end; returns the list, and the index of the last as a second result
//. > xs = List.mutable(1); xs.add(2).add(3).toList == [1, 2, 3]
pub fn mlist_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("add expects a MutableList") };
    let n = {
        if let Some(f) = vm.change(&l) {
            return f;
        }
        let mut items = l.items.borrow_mut();
        items.extend(args.positional());
        items.len()
    };
    Value::Result(gc(vec![Value::MList(l), Value::Int(n as i64)])).into()
}
//. MutableList.pop: remove the last element and return it, or undefined if the list is empty
pub fn mlist_pop(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("pop expects a MutableList") };
    if let Some(f) = vm.change(&l) {
        return f;
    }
    let v = l.items.borrow_mut().pop();
    v.unwrap_or_else(|| Value::no_element(Kind::List)).into()
}
//. MutableList.toList: an immutable copy of the list
pub fn mlist_to_list(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::list(target_mlist(args).map(|l| l.items.borrow().clone()).unwrap_or_default()).into()
}

// ---- MutableMap ----

fn target_mmap(args: &Args) -> Option<Gc<MMap>> {
    match &args.target {
        Some(Value::MMap(m)) => Some(m.clone()),
        _ => None,
    }
}
pub fn mmap_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_mmap(args).map_or(0, |m| m.table.borrow().len()) as i64).into()
}
pub fn mmap_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return Value::undef().into() };
    let t = m.table.borrow();
    match t.get(&args.arg(0)) {
        Some(v) => v.clone().into(),
        None => args.get(1).cloned().or_else(|| m.default.clone()).unwrap_or_else(|| Value::no_key(&args.arg(0))).into(),
    }
}
//. MutableMap.set(key, value): add `key`, or replace its value; `map[key] = value` does the same; returns the value
pub fn mmap_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("set expects a MutableMap") };
    let v = args.arg(1);
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.table.borrow_mut().set(args.arg(0), v.clone());
    v.into()
}
pub fn mmap_has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(target_mmap(args).is_some_and(|m| m.table.borrow().has(&args.arg(0)))).into()
}
//. MutableMap.del(*keys): remove the keys; returns the value each had, or undefined
//. > m = Map.mutable(a=1, b=2); a, b = m.del("a", "b"); a == 1 and b == 2
pub fn mmap_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("del expects a MutableMap") };
    if let Some(f) = vm.change(&m) {
        return f;
    }
    let mut had = vec![];
    for k in args.positional() {
        let v = m.table.borrow_mut().del(&k);
        had.push(v.unwrap_or_else(Value::undef));
    }
    match had.len() {
        0 => Value::undef().into(),
        1 => had.remove(0).into(),
        _ => Value::Result(gc(had)).into(),
    }
}
pub fn hashmap_new(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::MMap(gc(MMap::new())).into()
}

// ---- Buffer ----

pub fn buffer_read_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match buffer_of(args) {
        Some(b) => Value::string(b.take_string()).into(),
        None => vm.fail("readString expects a Buffer"),
    }
}
//. Buffer.size: how many bytes there are left to read
pub fn buffer_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(buffer_of(args).map_or(0, |b| b.size()) as i64).into()
}

//. Buffer.dump: print the bytes not read yet as text, without reading them; for debugging
/// dump: print the buffer as text, 64 characters a line, a dot for what is not printable
pub fn buffer_dump(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let bytes = buffer_of(args).map_or(vec![], |b| b.bytes());
    let mut out = String::new();
    for (i, &c) in bytes.iter().enumerate() {
        if i > 0 && i % 64 == 0 {
            out.push('\n');
        }
        out.push(if (32..127).contains(&c) { c as char } else { '.' });
    }
    out.push('\n');
    vm.write_out(&out);
    Value::Null.into()
}

//. Buffer.hexdump: print the bytes not read yet in hexadecimal, without reading them; for debugging
/// hexdump: print the buffer in hex, 16 bytes a line in pairs
pub fn buffer_hexdump(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let bytes = buffer_of(args).map_or(vec![], |b| b.bytes());
    let mut out = String::new();
    for (i, c) in bytes.iter().enumerate() {
        if i > 0 && i % 16 == 0 {
            out.push('\n');
        } else if i > 0 && i % 2 == 0 {
            out.push(' ');
        }
        out.push_str(&format!("{:02x}", c));
    }
    out.push('\n');
    vm.write_out(&out);
    Value::Null.into()
}

// ---- Object ----

//. Object.get(object, key): the value of a field by its name, or undefined; does not call it when it is a function
pub fn object_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let Some(Value::Str(k)) = args.get(1) else { return vm.fail("Expected a String") };
    k.find_sym().and_then(|sym| o.get(&sym)).unwrap_or_else(|| Value::undef_cause(Cause::Field(k.clone()))).into()
}
//. Object.set(object, *changes): a new object with fields added or replaced
//. [changes] objects to take the fields from, or a name and a value, and more of those
//. > Object.set({x=1, y=2}, {x=5}) == {x=5, y=2}
//. > Object.set({x=1}, "y", 2) == {x=1, y=2}
pub fn object_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let size = args.size();
    if size == 1 {
        return Value::Object(o.clone()).into();
    }
    if size == 2 {
        if let Value::Object(from) = args.arg(1) {
            let Ok(merged) = o.merge_with::<()>(&from, |_, v| Ok(v.clone())) else { unreachable!() };
            return Value::Object(merged).into();
        }
    }
    if size == 3 {
        if let Value::Str(k) = args.arg(1) {
            return Value::Object(o.set(&k.intern(), args.arg(2))).into();
        }
    }
    let mut pairs = o.pairs();
    let mut i = 1;
    while i < size {
        match args.arg(i) {
            Value::Object(from) => pairs.extend(from.pairs()),
            Value::Str(k) => {
                i += 1;
                pairs.push((k.intern(), args.arg(i)));
            }
            a => return vm.fail(format!("Expected an Object or key/value pair, not '{}'", crate::print::repr(&a))),
        }
        i += 1;
    }
    Value::Object(Object::from_pairs(pairs)).into()
}
//. Object.del(object, *keys): a new object without these fields
pub fn object_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let mut pairs = o.pairs();
    for i in 1..args.size() {
        match args.arg(i) {
            Value::Str(k) => {
                if let Some(k) = k.find_sym() {
                    pairs.retain(|(n, _)| !n.ptr_eq(&k));
                }
            }
            a if !a.truthy() => {}
            a => return vm.fail(format!("Expected a String key or falsy value, not '{}'", crate::print::repr(&a))),
        }
    }
    Value::Object(Object::from_pairs(pairs)).into()
}

fn object_merge2(a: &Gc<Object>, b: &Gc<Object>, depth: usize) -> Result<Gc<Object>, &'static str> {
    if depth > 1000 {
        return Err("Object.merge: objects nested too deeply");
    }
    a.merge_with(b, |x, y| match (x, y) {
        (Value::Object(xo), Value::Object(yo)) => object_merge2(xo, yo, depth + 1).map(Value::Object),
        _ => Ok(y.clone()),
    })
}

//. Object.merge(*objects): a new object with the fields of all; when two have the same field, those are merged too
//. > Object.merge({a={x=1}}, {a={y=2}}) == {a={x=1, y=2}}
pub fn object_merge(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let mut o = o.clone();
    for i in 1..args.size() {
        match args.arg(i) {
            Value::Object(b) => match object_merge2(&o, &b, 0) {
                Ok(merged) => o = merged,
                Err(msg) => return vm.fail(msg),
            },
            a if !a.truthy() => {}
            a => return vm.fail(format!("Expected a Object, not '{}'", crate::print::repr(&a))),
        }
    }
    Value::Object(o).into()
}

//. Object.inherit(*objects): a new object with the fields of all; a later one replaces an earlier one
//. only `class`, the object with its methods, stays that of the first
pub fn object_inherit(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let class = vm.syms.class.clone();
    let oclass = o.get(&class);
    let mut o = o.clone();
    for i in 1..args.size() {
        let Value::Object(add) = args.arg(i) else { return vm.fail("Expected an Object") };
        let Ok(merged) = o.merge_with::<()>(&add, |_, v| Ok(v.clone())) else { unreachable!() };
        o = merged;
    }
    if let Some(c) = oclass {
        o = o.set(&class, c);
    }
    Value::Object(o).into()
}
//. Object.keys(object): a list of the names of its fields
pub fn object_keys(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::list(o.pairs().into_iter().map(|(k, _)| Value::Str(k)).collect()).into()
}
//. Object.hash(object): a number made from its fields, the same for equal objects
pub fn object_hash(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(o @ Value::Object(_)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::Int((crate::ops::value_hash(o) & 0xFFFF_FFFF) as i64).into()
}
//. Object.values(object): a list of the values of its fields
pub fn object_values(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::list(o.pairs().into_iter().map(|(_, v)| v).collect()).into()
}
//. Object.has(object, key): true if the object has a field with this name
pub fn object_has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let Some(Value::Str(k)) = args.get(1) else { return vm.fail("Expected a String") };
    Value::Bool(k.find_sym().is_some_and(|sym| o.get(&sym).is_some())).into()
}
//. Object.size(object): how many fields the object has
pub fn object_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::Int(o.len() as i64).into()
}

fn env_local_object(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let env = vm.stack.iter().rev().find_map(|f| f.as_code().map(|c| c.env.clone()));
    match env {
        Some(env) => Value::Object(crate::natives::core::env_local_object(vm, &env)).into(),
        None => Value::Object(Object::empty()).into(),
    }
}

#[allow(dead_code)]
fn unused(_: List) {}

// ---- StackTrace ----

fn target_trace(args: &Args) -> Option<&crate::vm::StackTrace> {
    match &args.target {
        Some(Value::Opaque(o)) => o.downcast_ref::<crate::vm::StackTrace>(),
        _ => None,
    }
}

//. StackTrace: the function calls that were running at some moment, like when an error was thrown
//. StackTrace.size: how many calls it has
pub fn stacktrace_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    Value::Int(t.entries.len() as i64).into()
}

//. StackTrace.get(index): the file, function and line of a call, as three results; 1 is the innermost
pub fn stacktrace_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    let Some(at) = at_offset(args.get(0), t.entries.len()) else { return Value::undef().into() };
    let (file, function, line) = crate::vm::entry_info(&t.entries[at]);
    Value::Result(gc(vec![Value::Str(file), Value::Str(function), line])).into()
}

//. StackTrace.frame(index): a call as an object `{file, function, line, offset, locals, fn, args, lazy, run}`, or null
//. [index] 1 is the innermost call
//. `locals` is a map of its variables, `args` the arguments it got and `offset` its position in the source
pub fn stacktrace_frame(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    let Some(at) = at_offset(args.get(0), t.entries.len()) else { return Value::undef().into() };
    let e = &t.entries[at];
    let (file, function, line) = crate::vm::entry_info(e);
    let (mut offset, mut locals, mut lazy, mut fn_, mut call, mut run) =
        (Value::Null, Value::Null, Value::Bool(false), Value::Null, Value::Null, Value::Null);
    if let crate::vm::TraceEntry::Code { code, env, pc, lazy: l, .. } = e {
        run = env.run.borrow().clone().unwrap_or(Value::Null);
        lazy = Value::Bool(*l);
        fn_ = env.function();
        call = env.args.clone().map(Value::Args).unwrap_or(Value::Null);
        if let Some(o) = code.offset_at(*pc) {
            offset = Value::Int(o);
        }
        let m = crate::collections::MMap::new();
        {
            let mut tbl = m.table.borrow_mut();
            for (name, v) in env.scope() {
                if let (true, Some(v)) = (name.is_str(), v) {
                    tbl.set(name, v);
                }
            }
        }
        locals = Value::MMap(gc(m));
    }
    let s = crate::value::sym;
    Value::Object(Object::from_pairs(vec![
        (s("file"), Value::Str(file)),
        (s("function"), Value::Str(function)),
        (s("line"), line),
        (s("offset"), offset),
        (s("locals"), locals),
        (s("lazy"), lazy),
        (s("fn"), fn_),
        (s("args"), call),
        (s("run"), run),
    ]))
    .into()
}

//. StackTrace.task: the task the calls were made on
pub fn stacktrace_task(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    t.task.clone().into()
}

impl crate::heap::Trace for Buffer {
    const MAY_CYCLE: bool = false;
}
