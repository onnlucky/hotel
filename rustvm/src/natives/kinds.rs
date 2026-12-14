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
}
impl Buffer {
    pub fn from_bytes(b: Vec<u8>) -> Buffer {
        Buffer { data: RefCell::new(b), read: RefCell::new(0) }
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

fn install_kind(vm: &mut Vm, kind: &'static str, methods: &[(&str, Option<NativeFn>)]) -> Gc<Object> {
    let klass = Vm::methods(methods);
    let k = vm.kind(kind);
    *k.klass.borrow_mut() = Some(klass.clone());
    klass
}

pub fn install(vm: &mut Vm) {
    // String
    let string_methods: &[(&str, Option<NativeFn>)] = &[
        ("size", Some(string_size)),
        ("get", Some(string_get)),
        ("slice", Some(string_slice)),
        ("startsWith", Some(string_starts_with)),
        ("endsWith", Some(string_ends_with)),
        ("cat", Some(string_cat)),
        ("code", Some(string_code)),
        ("toString", Some(self_)),
        ("upper", Some(string_upper)),
        ("lower", Some(string_lower)),
        ("trim", Some(string_trim)),
    ];
    install_kind(vm, "String", string_methods);

    // numbers
    let number_methods: &[(&str, Option<NativeFn>)] = &[
        ("round", Some(number_round)),
        ("floor", Some(number_floor)),
        ("ceil", Some(number_ceil)),
        ("trunc", Some(number_trunc)),
        ("abs", Some(number_abs)),
        ("toChar", Some(number_to_char)),
        ("+", Some(number_op_add)),
        ("-", Some(number_op_sub)),
        ("*", Some(number_op_mul)),
        ("/", Some(number_op_div)),
        ("<", Some(number_lt)),
        ("<=", Some(number_lte)),
        (">", Some(number_gt)),
        (">=", Some(number_gte)),
    ];
    let int_klass = install_kind(vm, "Int", number_methods);
    for k in ["Float", "Num", "Decimal"] {
        install_kind(vm, k, number_methods);
    }
    let int_static = Object::from_pairs(vec![(Str::sym("_methods"), Value::Object(int_klass))]);
    vm.global("Int", Value::Object(int_static));

    // List
    install_kind(
        vm,
        "List",
        &[
            ("size", Some(list_size)),
            ("get", Some(list_get)),
            ("slice", Some(list_slice)),
            ("first", Some(list_first)),
            ("last", Some(list_last)),
            ("add", Some(list_add)),
        ],
    );
    for (name, f) in [("add", list_add_inplace as crate::vm::InPlaceFn), ("slice", list_slice_inplace)] {
        if let Some(Value::Native(n)) = vm.kind("List").klass.borrow().as_ref().and_then(|k| k.get(&Str::sym(name))) {
            n.inplace.set(Some(f));
        }
    }
    // Map
    install_kind(vm, "Map", &[("size", Some(map_size)), ("get", Some(map_get)), ("has", Some(map_has))]);
    // Args
    install_kind(
        vm,
        "Args",
        &[
            ("size", Some(args_size)),
            ("get", Some(args_get)),
            ("slice", Some(args_slice)),
            ("block", Some(args_block)),
            ("this", Some(args_this)),
            ("names", Some(args_names)),
            ("namesmap", Some(args_namesmap)),
        ],
    );
    // MutableList (Array)
    install_kind(
        vm,
        "MutableList",
        &[
            ("size", Some(mlist_size)),
            ("get", Some(mlist_get)),
            ("set", Some(mlist_set)),
            ("add", Some(mlist_add)),
            ("pop", Some(mlist_pop)),
            ("toList", Some(mlist_to_list)),
        ],
    );
    // MutableMap (HashMap)
    install_kind(
        vm,
        "MutableMap",
        &[
            ("size", Some(mmap_size)),
            ("get", Some(mmap_get)),
            ("set", Some(mmap_set)),
            ("has", Some(mmap_has)),
            ("del", Some(mmap_del)),
        ],
    );
    // Buffer
    install_kind(vm, "Buffer", &[("readString", Some(buffer_read_string)), ("size", Some(buffer_size))]);

    // globals that make values
    let new_array: Gc<Class> =
        Vm::class("Array", None, Object::empty(), Vm::methods(&[("new", Some(array_new as NativeFn))]));
    vm.global("Array", Value::Class(new_array));
    let new_map: Gc<Class> =
        Vm::class("HashMap", None, Object::empty(), Vm::methods(&[("new", Some(hashmap_new as NativeFn))]));
    vm.global("HashMap", Value::Class(new_map));
    let object = Vm::class(
        "Object",
        None,
        Object::empty(),
        Vm::methods(&[
            ("get", Some(object_get as NativeFn)),
            ("set", Some(object_set)),
            ("inherit", Some(object_inherit)),
            ("keys", Some(object_keys)),
            ("has", Some(object_has)),
            ("size", Some(object_size)),
        ]),
    );
    vm.global("Object", Value::Class(object));
    let env = Vm::class("Env", None, Object::empty(), Vm::methods(&[("localObject", Some(env_local_object as NativeFn))]));
    vm.global("Env", Value::Class(env));
}

fn self_(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    this(args).into()
}

// ---- String ----

fn target_str(args: &Args) -> Str {
    match &args.target {
        Some(Value::Str(s)) => s.clone(),
        _ => Str::empty(),
    }
}

fn string_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_str(args).len() as i64).into()
}
fn string_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let at = match args.get(0) {
        None | Some(Value::Null) => Some(0),
        v => at_offset(v, s.len()),
    };
    match at {
        Some(at) if at < s.len() => Value::Str(s.sub(at, 1)).into(),
        _ => Value::undef().into(),
    }
}
fn string_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let first = tl_int_or(args.get(0), 1);
    let last = tl_int_or(args.get(1), -1);
    let (offset, len) = sub_offset(first, last, s.len());
    if len == 0 {
        return Value::Str(Str::empty()).into();
    }
    Value::Str(s.sub(offset, len)).into()
}
fn string_starts_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn string_ends_with(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let s = target_str(args);
    let Some(Value::Str(p)) = args.get(0) else { return vm.fail("endsWith expects a String") };
    Value::Bool(s.as_str().ends_with(p.as_str())).into()
}
fn string_cat(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut s = target_str(args).to_string();
    for v in args.positional() {
        s.push_str(crate::print::text_of(&v).as_str());
    }
    Value::string(s).into()
}
fn string_code(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn string_upper(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(target_str(args).as_str().to_uppercase()).into()
}
fn string_lower(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::string(target_str(args).as_str().to_lowercase()).into()
}
fn string_trim(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::str(target_str(args).as_str().trim()).into()
}

// ---- numbers ----

fn number_round(vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn number_floor(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::floor_ceil(&this(args), false).into()
}
fn number_ceil(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::floor_ceil(&this(args), true).into()
}
fn number_trunc(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    number::trunc(&this(args)).into()
}
fn number_abs(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = this(args);
    if value_cmp(&v, &Value::Int(0)) == Some(Ordering::Less) {
        return number::neg(&v).into();
    }
    v.into()
}
fn number_to_char(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let n = number::to_i64(&this(args));
    match char::from_u32(n as u32) {
        Some(c) if n >= 0 => Value::string(c.to_string()).into(),
        _ => vm.fail(format!("{} is not a code point", n)),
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
fn number_op_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "add")
}
fn number_op_sub(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "sub")
}
fn number_op_mul(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "mul")
}
fn number_op_div(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "div")
}
fn number_lt(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "lt")
}
fn number_lte(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "lte")
}
fn number_gt(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "gt")
}
fn number_gte(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "gte")
}

// ---- List ----

fn target_list(args: &Args) -> Vec<Value> {
    list_items(&this(args)).unwrap_or_default()
}
fn list_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &this(args) {
        Value::List(l) => Value::Int(l.items.len() as i64).into(),
        _ => Value::Int(0).into(),
    }
}
fn list_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::List(l) = this(args) else { return Value::undef().into() };
    match at_offset(args.get(0), l.items.len()) {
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
fn list_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    slice_of(&target_list(args), args).into()
}
fn list_first(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_list(args).first().cloned().unwrap_or_else(Value::undef).into()
}
fn list_last(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_list(args).last().cloned().unwrap_or_else(Value::undef).into()
}
/// what add adds: its argument, null for none or undefined (as the C VM does)
fn add_value(args: &Args) -> Value {
    match args.get(0) {
        None | Some(Value::Undef(_)) => Value::Null,
        Some(v) => v.clone(),
    }
}
/// the capacity of a list made by changing one: room to grow, for when it changes in place later
fn grow(n: usize) -> usize {
    (n + n / 2).max(4)
}
fn list_add(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::List(l) = this(args) else { return Value::list(vec![add_value(args)]).into() };
    let mut items = Vec::with_capacity(grow(l.items.len() + 1));
    items.extend(l.items.iter().cloned());
    items.push(add_value(args));
    Value::list(items).into()
}
fn list_add_inplace(_vm: &mut Vm, a: &mut Args) -> Option<Value> {
    if a.names.is_some() {
        return None;
    }
    let v = add_value(a);
    let Some(Value::List(l)) = &mut a.target else { return None };
    let list = Gc::get_mut(l)?;
    list.items.push(v);
    a.target.take()
}
fn list_slice_inplace(_vm: &mut Vm, a: &mut Args) -> Option<Value> {
    if a.names.is_some() {
        return None;
    }
    let first = tl_int_or(a.get(0), 0);
    let last = tl_int_or(a.get(1), -1);
    let Some(Value::List(l)) = &mut a.target else { return None };
    let list = Gc::get_mut(l)?;
    let (offset, len) = sub_offset(first, last, list.items.len());
    list.items.truncate(offset + len);
    list.items.drain(..offset);
    a.target.take()
}

// ---- Map ----

fn map_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match &this(args) {
        Value::Map(m) => Value::Int(m.table.len() as i64).into(),
        _ => Value::Int(0).into(),
    }
}
fn map_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Value::Map(m) = this(args) else { return Value::undef().into() };
    match m.table.get(&args.arg(0)) {
        Some(v) => v.clone().into(),
        None => args.get(1).cloned().unwrap_or_else(Value::undef).into(),
    }
}
fn map_has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn args_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_args(args).size() as i64).into()
}
fn args_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn args_slice(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    slice_of(&target_args(args).positional(), args).into()
}
fn args_block(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).block().cloned().unwrap_or(Value::Null).into()
}
fn args_this(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    target_args(args).target.clone().unwrap_or(Value::Null).into()
}
fn args_names(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let names: Vec<Value> = target_args(args).named_pairs().into_iter().map(|(k, _)| Value::Str(k)).collect();
    Value::list(names).into()
}
fn args_namesmap(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn mlist_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_mlist(args).map_or(0, |l| l.items.borrow().len()) as i64).into()
}
fn mlist_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return Value::undef().into() };
    let items = l.items.borrow();
    match at_offset(args.get(0), items.len()) {
        Some(at) => items[at].clone().into(),
        None => args.get(1).cloned().unwrap_or_else(Value::undef).into(),
    }
}
fn mlist_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("set expects a MutableList") };
    let at = tl_int_or(args.get(0), 0);
    let v = args.arg(1);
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
    l.changed();
    v.into()
}
fn mlist_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("add expects a MutableList") };
    let n = {
        let mut items = l.items.borrow_mut();
        items.extend(args.positional());
        items.len()
    };
    l.changed();
    Value::Result(gc(vec![Value::MList(l), Value::Int(n as i64)])).into()
}
fn mlist_pop(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(l) = target_mlist(args) else { return vm.fail("pop expects a MutableList") };
    let v = l.items.borrow_mut().pop();
    l.changed();
    v.unwrap_or_else(Value::undef).into()
}
fn mlist_to_list(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::list(target_mlist(args).map(|l| l.items.borrow().clone()).unwrap_or_default()).into()
}
fn array_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::MList(gc(MList::new(args.positional()))).into()
}

// ---- MutableMap ----

fn target_mmap(args: &Args) -> Option<Gc<MMap>> {
    match &args.target {
        Some(Value::MMap(m)) => Some(m.clone()),
        _ => None,
    }
}
fn mmap_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(target_mmap(args).map_or(0, |m| m.table.borrow().len()) as i64).into()
}
fn mmap_get(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return Value::undef().into() };
    let t = m.table.borrow();
    match t.get(&args.arg(0)) {
        Some(v) => v.clone().into(),
        None => args.get(1).cloned().or_else(|| m.default.clone()).unwrap_or_else(Value::undef).into(),
    }
}
fn mmap_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("set expects a MutableMap") };
    let v = args.arg(1);
    m.table.borrow_mut().set(args.arg(0), v.clone());
    m.changed();
    v.into()
}
fn mmap_has(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Bool(target_mmap(args).map_or(false, |m| m.table.borrow().has(&args.arg(0)))).into()
}
fn mmap_del(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = target_mmap(args) else { return vm.fail("del expects a MutableMap") };
    let v = m.table.borrow_mut().del(&args.arg(0));
    m.changed();
    v.unwrap_or_else(Value::undef).into()
}
fn hashmap_new(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::MMap(gc(MMap::new())).into()
}

// ---- Buffer ----

fn buffer_read_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match buffer_of(args) {
        Some(b) => Value::string(b.take_string()).into(),
        None => vm.fail("readString expects a Buffer"),
    }
}
fn buffer_size(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(buffer_of(args).map_or(0, |b| b.bytes().len()) as i64).into()
}

// ---- Object ----

fn object_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let Some(Value::Str(k)) = args.get(1) else { return vm.fail("Expected a String") };
    o.get(&k.intern()).unwrap_or_else(Value::undef).into()
}
fn object_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn object_inherit(vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
fn object_keys(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    Value::list(o.pairs().into_iter().map(|(k, _)| Value::Str(k)).collect()).into()
}
fn object_has(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Object(o)) = args.get(0) else { return vm.fail("Expected an Object") };
    let Some(Value::Str(k)) = args.get(1) else { return vm.fail("Expected a String") };
    Value::Bool(o.get(&k.intern()).is_some()).into()
}
fn object_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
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
