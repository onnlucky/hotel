// The methods of the VM's kinds of values: String, List, Map, Set, Args, the mutables, numbers,
// and the globals that make them (Object, Array, HashMap, Env, Int).

use std::any::Any;
use std::cell::RefCell;
use std::cmp::Ordering;

use crate::args::Args;
use crate::collections::{List, MList, MMap, Map, Object, Table};
use crate::heap::{gc, Gc};
use crate::number::{self, Rounding};
use crate::ops::value_cmp;
use crate::value::{Str, Value};
use crate::vm::{Class, Flow, NativeFn, Opaque, Vm};

// ---- Buffer ----

pub struct Buffer {
    pub data: RefCell<Vec<u8>>,
    pub read: RefCell<usize>,
    pub lock: crate::task::Lock,
}
impl Buffer {
    pub fn from_bytes(b: Vec<u8>) -> Buffer {
        Buffer { data: RefCell::new(b), read: RefCell::new(0), lock: Default::default() }
    }
    pub fn bytes(&self) -> Vec<u8> {
        self.data.borrow()[*self.read.borrow()..].to_vec()
    }
    pub fn take_string(&self) -> String {
        let s = String::from_utf8_lossy(&self.bytes()).into_owned();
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
    fn as_any(&self) -> &dyn Any {
        self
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

fn list_items(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::List(l) => Some(l.items.clone()),
        Value::Args(a) => Some(a.positional()),
        _ => None,
    }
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
    install_class(vm, "MutableList", &["MutableList", "Array"], None, t::MUTABLELIST, t::MUTABLELIST_STATICS);
    install_class(vm, "Map", &["Map"], Some(super::maps::map_call), t::MAP, t::MAP_STATICS);
    install_class(vm, "MutableMap", &["MutableMap", "HashMap"], None, t::MUTABLEMAP, t::MUTABLEMAP_STATICS);
    install_class(vm, "Set", &["Set"], Some(super::sets::set_call), t::SET, t::SET_STATICS);
    install_class(vm, "MutableSet", &["MutableSet"], None, t::MUTABLESET, &[]);
    install_class(vm, "Args", &["Args"], Some(args_new), t::ARGS, t::ARGS_STATICS);
    install_class(vm, "Bytes", &["Bytes", "Bin"], Some(super::buffers::bytes_new), t::BYTES, t::BYTES_STATICS);
    install_class(vm, "MutableBytes", &["MutableBytes"], None, t::MUTABLEBYTES, &[]);
    install_class(vm, "IdentitySet", &["IdentitySet"], None, t::IDENTITYSET, t::IDENTITYSET_STATICS);
    install_class(vm, "WeakMap", &["WeakMap"], None, t::WEAKMAP, t::WEAKMAP_STATICS);
    install_class(vm, "Graphics", &["Graphics"], None, t::GRAPHICS, t::GRAPHICS_STATICS);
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

//. String.toString: returns itself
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

//. String.size: return the amount of characters in the #String
pub fn string_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_str(args).len() as i64).into()
}
//. String.get(at): the character at position at (1 based, from the end when negative) as a String of one
//. character; undefined past the end: `"hello"[1] == "h"`, `"hello"[-1] == "o"`
pub fn string_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let at = match args.get(0) {
        None | Some(Value::Null) => Some(0),
        v => at_offset(v, s.len()),
    };
    match at {
        Some(at) if at < s.len() => match s.as_str().get(s.byte_offset(at)..).and_then(|t| t.chars().next()) {
            Some(c) => Value::Str(Str::of_char(c)).into(),
            None => Value::undef().into(),
        },
        _ => Value::undef().into(),
    }
}
//. String.slice: return a subsection of the #String withing bounds of args[1], args[2]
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
//. String.startsWith(s, from): true when the #String begins with #s, or has it at position #from
//. > "hello".startsWith("he")
//. > "h€llo".startsWith("llo", 3)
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
//. String.endsWith: return true when this #String ends with the #String in args[1]
pub fn string_ends_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let Some(Value::Str(p)) = args.get(0) else { return vm.fail("endsWith expects a String") };
    Value::Bool(s.as_str().ends_with(p.as_str())).into()
}
//. String.cat: concatenate multiple #"String"s together
pub fn string_cat(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut s = target_str(args).to_string();
    for v in args.positional() {
        s.push_str(crate::print::text_of(&v).as_str());
    }
    Value::string(s).into()
}
//. String.code(at): the code point (a Number) of the character at position at, the first without at;
//. undefined past the end: `"a".code == 97`, `"hi".code(2) == 105`; `97.toChar` is the reverse
pub fn string_code(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let at = match args.get(0) {
        None | Some(Value::Null) => Some(0),
        v => at_offset(v, s.len()),
    };
    match at.and_then(|a| s.code_at(a)) {
        Some(c) => Value::Int(c as i64).into(),
        None => Value::undef().into(),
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

//. String.trim([chars]): the #String without whitespace at its start and end (spaces, tabs, new lines,
//. other control characters and unicode spaces like U+00A0); with #chars without those characters
//. > " hi\n".trim == "hi"
//. > "--hi-".trim("-") == "hi"
pub fn string_trim(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(s)) = args.target.clone() else { return Value::Null.into() };
    let chars: Option<Vec<char>> = match args.get(0) {
        Some(Value::Str(c)) => Some(c.as_str().chars().collect()),
        _ => None,
    };
    let trimmed = |c: char| match &chars {
        Some(cs) => cs.contains(&c),
        None => is_space_code(c),
    };
    let t = s.as_str().trim_matches(trimmed);
    if t.len() == s.as_str().len() {
        return Value::Str(s).into();
    }
    Value::str(t).into()
}

// ---- numbers ----

//. Number.round(digits=0, rounding): the number rounded to #digits after the point; half away from
//. zero, unless the task's rounding (Decimal.rounding) or [rounding] says otherwise
//. without digits it is a whole number; with them it has exactly that many digits (it keeps them)
//. [rounding] "half" (2.5 is 3, -2.5 is -3), "even" (2.5 is 2, 3.5 is 4), "floor", "ceil" or "trunc"
//. > 2.5.round == 3
//. > 3.14159.round(2) == 3.14
//. > toString(5.round(2)) == "5.00"
//. > 0.125.round(2, rounding="even") == 0.12
pub fn number_round(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = this(args);
    let digits = args.get(0).filter(|d| !d.is_null()).map(number::to_i64);
    let mode = match args.named("rounding") {
        Some(Value::Str(s)) => match Rounding::from_name(s.as_str()) {
            Some(m) => m,
            None => return vm.fail(format!("unknown rounding: {}", s)),
        },
        _ => vm.num.rounding,
    };
    number::round(&v, digits, mode).into()
}
pub fn number_floor(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::floor_ceil(&this(args), false).into()
}
pub fn number_ceil(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::floor_ceil(&this(args), true).into()
}
pub fn number_trunc(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::trunc(&this(args)).into()
}
pub fn number_abs(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = this(args);
    if value_cmp(&v, &Value::Int(0)) == Some(Ordering::Less) {
        return number::neg(&v).into();
    }
    v.into()
}
//. Number.toChar: the one character String of this code point: `97.toChar == "a"`, see String.code; throws
//. for a number that is no code point (below 0, past 0x10FFFF, or a surrogate 0xD800 to 0xDFFF)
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

fn target_list(args: &Args) -> Vec<Value> {
    list_items(&this(args)).unwrap_or_default()
}
//. List.size: returns amount of elements in the list
pub fn list_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &this(args) {
        Value::List(l) => Value::Int(l.items.len() as i64).into(),
        _ => Value::Int(0).into(),
    }
}
//. List.get(index, default): return the element from the list at index
//. or #default (or undefined) if index is outside of the list
//. [wrap] if true, wrap index continuously around 1..size (so size+1 is 1, 0 is size, -1 is size-1)
pub fn list_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::List(l) = this(args) else { return Value::undef().into() };
    let wrap = args.named("wrap").is_some_and(|v| v.truthy());
    let at = if wrap { at_offset_wrap(args.get(0), l.items.len()) } else { at_offset(args.get(0), l.items.len()) };
    match at {
        Some(at) => l.items[at].clone().into(),
        None => args.get(1).cloned().unwrap_or_else(Value::undef).into(),
    }
}
fn slice_of(items: &[Value], args: &Args) -> Value {
    let first = tl_int_or(args.get(0), 0);
    let last = tl_int_or(args.get(1), -1);
    let (offset, len) = sub_offset(first, last, items.len());
    Value::list(items[offset..offset + len].to_vec())
}
//. List.slice(left, right): return a new list, from the range between left and right
pub fn list_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    slice_of(&target_list(args), args).into()
}
pub fn list_first(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_list(args).first().cloned().unwrap_or_else(Value::undef).into()
}
pub fn list_last(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_list(args).last().cloned().unwrap_or_else(Value::undef).into()
}
/// the capacity of a list made by changing one: room to grow, for when it changes in place later
fn grow(n: usize) -> usize {
    (n + n / 2).max(4)
}
//. List.add(*values): a new list, with the values added at the end; a null is a value like any other
//. > [1].add(2, null, 3) == [1, 2, null, 3]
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

//. Map.size: the count of entries
pub fn map_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &this(args) {
        Value::Map(m) => Value::Int(m.table.len() as i64).into(),
        _ => Value::Int(0).into(),
    }
}
//. Map.get(key, default): the value for key, or #default (or undefined) if it is missing
pub fn map_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::Map(m) = this(args) else { return Value::undef().into() };
    match m.table.get(&args.arg(0)) {
        Some(v) => v.clone().into(),
        None => args.get(1).cloned().unwrap_or_else(Value::undef).into(),
    }
}
//. Map.has(key): true if this #Map has an entry for key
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
    match at {
        Value::Str(s) => Value::undef_msg(&format!("missing argument '{}'", s)),
        v => Value::undef_msg(&format!("missing argument {}", crate::print::tl_str(v))),
    }
}
//. Args.size: returns how many arguments were passed in, count does not inlude named params
pub fn args_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_args(args).size() as i64).into()
}
//. Args.get(at|name): returns the argument at position #at or with name #name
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
            if let Some(r) = a.get_named(&s.intern()) {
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
//. Args.slice(begin, end): return a range of the unnamed arguments in a list, equivalent to
//. `args.toList[begin:end]`
pub fn args_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    slice_of(&target_args(args).positional(), args).into()
}
//. Args.block: returns the block passed into these arguments, will not invoke the block, equivalent to
//. `args["block"]` or `args.get("block")`
pub fn args_block(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).block().cloned().unwrap_or(Value::Null).into()
}
//. Args.this: returns the target of these arguments
pub fn args_this(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).target.clone().unwrap_or(Value::Null).into()
}
//. Args.names: return all the named arguments as an #Object
pub fn args_names(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Object(Object::from_pairs(target_args(args).named_pairs())).into()
}
//. Args.msg: returns the message (the method) name of these arguments
pub fn args_msg(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).method.clone().map(Value::Str).unwrap_or(Value::Null).into()
}
//. Args.lhs: returns the lhs, useful for the args to an operator method
//. `args["lhs"]`
pub fn args_lhs(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).get_named(&vm.syms.lhs).cloned().unwrap_or(Value::Null).into()
}
//. Args.rhs: returns the rhs, useful for the args to an operator method
//. `args["rhs"]`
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
        Some(Value::Str(s)) => Value::Bool(a.get_named(&s.intern()).is_some()).into(),
        Some(_) => vm.fail("Expected an index or name"),
    }
}
//. Args.first: returns the first argument, does not include named params
pub fn args_first(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = target_args(args);
    a.get(0).cloned().unwrap_or_else(|| missing_argument(&Value::Int(1))).into()
}
//. Args.last: returns the last argument, does not include named params
pub fn args_last(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = target_args(args);
    let n = a.size();
    (if n > 0 { a.get(n - 1).cloned() } else { None }).unwrap_or_else(|| missing_argument(&Value::Int(-1))).into()
}
//. Args.invoke(fn): invoke the function with these arguments
//. these two are the same: `print(1, 2)` and `Args(1, 2).invoke(print)`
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
//. Args.from(list, object): returns an new arguments object, created from the list and object you
//. passed in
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
//. Args.namesmap: return all the named arguments as a #Map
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
//. MutableList.size: return the count of the elements in this array
pub fn mlist_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_mlist(args).map_or(0, |l| l.items.borrow().len()) as i64).into()
}
//. MutableList.get(at, default): return the element at index at, will return #default (or
//. #undefined) if at is outside of the size of the array
//. [wrap] if true, wrap index continuously around 1..size (so size+1 is 1, 0 is size, -1 is size-1)
pub fn mlist_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return Value::undef().into() };
    let items = l.items.borrow();
    let wrap = args.named("wrap").is_some_and(|v| v.truthy());
    let at = if wrap { at_offset_wrap(args.get(0), items.len()) } else { at_offset(args.get(0), items.len()) };
    match at {
        Some(at) => items[at].clone().into(),
        None => args.get(1).cloned().unwrap_or_else(Value::undef).into(),
    }
}
//. MutableList.set(at, value): set the element at index at to a certain value
//. if the array is currently too small, it will grow to include at, all new
//. elements will be set to #null
pub fn mlist_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("set expects a MutableList") };
    let at = tl_int_or(args.get(0), 0);
    let v = args.arg(1);
    if let Some(f) = vm.change(&l) {
        return f;
    }
    let mut items = l.items.borrow_mut();
    let len = items.len() as i64;
    let at = if at < 0 { len + at + 1 } else { at };
    if at <= 0 {
        return vm.fail("index out of range");
    }
    let at = at as usize - 1;
    if at >= items.len() {
        items.resize(at + 1, Value::Null);
    }
    items[at] = v.clone();
    v.into()
}
//. MutableList.add(*values): add the values at the end of this list; returns the list, and as a second
//. result the index of the last value added
//. > xs = List.mutable(1); xs.add(2).add(3).toList == [1, 2, 3]
//. > xs = List.mutable("a"); _, at = xs.add("b"); at == 2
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
//. MutableList.pop: remove the last value of the array and return that
pub fn mlist_pop(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("pop expects a MutableList") };
    if let Some(f) = vm.change(&l) {
        return f;
    }
    let v = l.items.borrow_mut().pop();
    v.unwrap_or_else(Value::undef).into()
}
//. MutableList.toList: turn this array into an immutable #List
pub fn mlist_to_list(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::list(target_mlist(args).map(|l| l.items.borrow().clone()).unwrap_or_default()).into()
}
//. MutableList.new(*ls): deprecated, use `List.mutable(*values)`; a new #MutableList with the
//. elements of all lists given, as `Array.new([1, 2], [3])`
pub fn array_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut items = vec![];
    for v in args.positional() {
        match &v {
            Value::List(l) => items.extend(l.items.iter().cloned()),
            Value::MList(l) => items.extend(l.items.borrow().iter().cloned()),
            _ => return vm.fail("expect list or array"),
        }
    }
    Value::MList(gc(MList::new(items))).into()
}

// ---- MutableMap ----

fn target_mmap(args: &Args) -> Option<Gc<MMap>> {
    match &args.target {
        Some(Value::MMap(m)) => Some(m.clone()),
        _ => None,
    }
}
//. MutableMap.size: return a count of how many mappings this hashmap has
pub fn mmap_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_mmap(args).map_or(0, |m| m.table.borrow().len()) as i64).into()
}
pub fn mmap_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return Value::undef().into() };
    let t = m.table.borrow();
    match t.get(&args.arg(0)) {
        Some(v) => v.clone().into(),
        None => args.get(1).cloned().or_else(|| m.default.clone()).unwrap_or_else(Value::undef).into(),
    }
}
//. MutableMap.set(key, value): set a key in the map to a certain value
//. if the key already exists, its mapping is simply overwritten
//. the key must be hashable
//. the value may not be undefined
pub fn mmap_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("set expects a MutableMap") };
    let v = args.arg(1);
    if let Some(f) = vm.change(&m) {
        return f;
    }
    m.table.borrow_mut().set(args.arg(0), v.clone());
    v.into()
}
//. MutableMap.has(key): check if a key exist in the map
//. will return true even if the value is null or false
pub fn mmap_has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(target_mmap(args).map_or(false, |m| m.table.borrow().has(&args.arg(0)))).into()
}
//. MutableMap.del(*keys): delete the keys from this map; returns the value the key had (undefined when it
//. was not there), one for each key: `a, b = m.del("a", "b")`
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
//. Buffer.size: return the current amount of bytes that can be read
pub fn buffer_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(buffer_of(args).map_or(0, |b| b.bytes().len()) as i64).into()
}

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

//. Object.get(object, key): returns the value set under the key, undefined if it doesn't have such a mapping
pub fn object_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let Some(Value::Str(k)) = args.get(1) else { return vm.fail("Expected a String") };
    o.get(&k.intern()).unwrap_or_else(Value::undef).into()
}
//. Object.set(object, ((key, value)|object)*): set keys to values, returns a new #Object
//. can also pass in one or more #Objects, they will all be merged into a final #Object
//. > Object.set({x=10,y=10},{x=42},{x=100}) #> {x=100,y=10}
pub fn object_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let mut o = o.clone();
    let size = args.size();
    let mut i = 1;
    while i < size {
        match args.arg(i) {
            Value::Object(from) => {
                for (k, v) in from.pairs() {
                    o = o.set(&k, v);
                }
            }
            Value::Str(k) => {
                i += 1;
                o = o.set(&k.intern(), args.arg(i));
            }
            a => return vm.fail(format!("Expected an Object or key/value pair, not '{}'", crate::print::repr(&a))),
        }
        i += 1;
    }
    Value::Object(o).into()
}
//. Object.del(*keys): delete all keys passed in and return a new object
pub fn object_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let mut pairs = o.pairs();
    for i in 1..args.size() {
        match args.arg(i) {
            Value::Str(k) => {
                let k = k.intern();
                pairs.retain(|(n, _)| !n.ptr_eq(&k));
            }
            a if !a.truthy() => {}
            a => return vm.fail(format!("Expected a String key or falsy value, not '{}'", crate::print::repr(&a))),
        }
    }
    Value::Object(Object::from_pairs(pairs)).into()
}

fn object_merge2(a: &Gc<Object>, b: &Gc<Object>) -> Gc<Object> {
    let mut o = a.clone();
    for (k, v) in b.pairs() {
        let v = match (a.get(&k), &v) {
            (Some(Value::Object(x)), Value::Object(y)) => Value::Object(object_merge2(&x, y)),
            _ => v,
        };
        o = o.set(&k, v);
    }
    o
}

//. Object.merge(*objects): merge all the objects recursively
//. > Object.merge({a={x=10}},{a={y=20}})
//. >> {a={x=10,y=20}}
pub fn object_merge(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let mut o = o.clone();
    for i in 1..args.size() {
        match args.arg(i) {
            Value::Object(b) => o = object_merge2(&o, &b),
            a if !a.truthy() => {}
            a => return vm.fail(format!("Expected a Object, not '{}'", crate::print::repr(&a))),
        }
    }
    Value::Object(o).into()
}

pub fn object_inherit(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let class = vm.syms.class.clone();
    let oclass = o.get(&class);
    let mut o = o.clone();
    for i in 1..args.size() {
        let Value::Object(add) = args.arg(i) else { return vm.fail("Expected an Object") };
        for (k, v) in add.pairs() {
            o = o.set(&k, v);
        }
    }
    if let Some(c) = oclass {
        o = o.set(&class, c);
    }
    Value::Object(o).into()
}
//. Object.keys(object): return a #Set of its keys
pub fn object_keys(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::list(o.pairs().into_iter().map(|(k, _)| Value::Str(k)).collect()).into()
}
//. Object.hash(object): return the hash of the object
pub fn object_hash(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(o @ Value::Object(_)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::Int((crate::ops::value_hash(o) & 0xFFFF_FFFF) as i64).into()
}
//. Object.values(object): return a list of its values
pub fn object_values(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::list(o.pairs().into_iter().map(|(_, v)| v).collect()).into()
}
//. Object.has(object, key): returns true if an object contains a key
pub fn object_has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let Some(Value::Str(k)) = args.get(1) else { return vm.fail("Expected a String") };
    Value::Bool(o.get(&k.intern()).is_some()).into()
}
//. Object.size(object): return the size of the object (the count of key/value pairs)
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
        Some(Value::Opaque(o)) => o.as_any().downcast_ref::<crate::vm::StackTrace>(),
        _ => None,
    }
}

pub fn stacktrace_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    Value::Int(t.entries.len() as i64).into()
}

//. StackTrace.get(n): the file, function and line of frame n (1 is where it was thrown) as three values
pub fn stacktrace_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    let Some(at) = at_offset(args.get(0), t.entries.len()) else { return Value::undef().into() };
    let (file, function, line) = crate::vm::entry_info(&t.entries[at]);
    Value::Result(gc(vec![Value::Str(file), Value::Str(function), line])).into()
}

//. StackTrace.frame(n): frame n (1 is where it was thrown) as an object {file, function, line, offset,
//. locals, lazy, fn, args, run}: fn the function it runs and args what it was called with (its `args`),
//. offset is the position in the source of the call it was at (or null), lazy true
//. when the frame evaluates a lazy argument of a call in the frame below it, locals a
//. #HashMap of the locals of its function or block, as they were when it was thrown (when the
//. frame is done; a frame that caught the error goes on changing them). Null for frames left out
//. of a deep stack and for native frames, apart from their file, function and line.
pub fn stacktrace_frame(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    let Some(at) = at_offset(args.get(0), t.entries.len()) else { return Value::undef().into() };
    let e = &t.entries[at];
    let (file, function, line) = crate::vm::entry_info(e);
    let (mut offset, mut locals, mut lazy, mut fn_, mut call, mut run) =
        (Value::Null, Value::Null, Value::Bool(false), Value::Null, Value::Null, Value::Null);
    if let crate::vm::TraceEntry::Code { code, env, args: fargs, pc, lazy: l } = e {
        run = env.run.borrow().clone().unwrap_or(Value::Null);
        lazy = Value::Bool(*l);
        fn_ = fargs.fn_.clone();
        call = env.args.borrow().clone().map(Value::Args).unwrap_or(Value::Null);
        if let Some(o) = code.offset_at(*pc) {
            offset = Value::Int(o);
        }
        let m = crate::collections::MMap::new();
        {
            let mut tbl = m.table.borrow_mut();
            for (i, name) in code.localnames.items.iter().enumerate() {
                if !name.is_str() {
                    continue;
                }
                if let Some(v) = env.get_var(i) {
                    tbl.set(name.clone(), v);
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

pub fn stacktrace_task(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(t) = target_trace(args) else { return vm.fail("expected a StackTrace") };
    t.task.clone().into()
}

impl crate::heap::Trace for Buffer {
    const MAY_CYCLE: bool = false;
}
