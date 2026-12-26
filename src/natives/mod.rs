// The natives: functions of the VM itself, as globals and as the methods of its kinds of values.

pub mod boot;
pub mod buffers;
pub mod core;
pub mod files;
pub mod functions;
pub mod io;
pub mod iterate;
pub mod json;
pub mod kinds;
pub mod lists;
pub mod maps;
pub mod classes;
pub mod frames;
pub mod journals;
pub mod process;
pub mod canvas;
pub mod crypto;
pub mod http;
pub mod image;
pub mod math;
pub mod mutable;
pub mod numbers;
pub mod objects;
pub mod params;
pub mod regex;
pub mod sets;
pub mod spread;
pub mod strings;
pub mod tables;
pub mod tasks;
pub mod time;
#[cfg(not(target_arch = "wasm32"))]
pub mod tls;
pub mod weakmap;
pub mod zlib;

use crate::heap::{AnyOpaque, Gc};
use crate::value::{Sym, Value};
use crate::vm::Vm;

pub fn install(vm: &mut Vm) {
    core::install(vm);
    kinds::install(vm);
    tasks::install(vm);
    boot::install(vm);
    io::install(vm);
    time::install(vm);
    mutable::install(vm);
    canvas::install(vm);
    crypto::install(vm);
    http::install(vm);
    #[cfg(not(target_arch = "wasm32"))]
    tls::install(vm);
    zlib::install(vm);
    files::install(vm);
    math::install(vm);
    objects::install(vm);
    classes::install(vm);
    frames::install(vm);
    journals::install(vm);
    spread::install(vm);
    process::install(vm);
    process::install_system(vm);
    crate::trace::install(vm);
    vm.natives(&[
        ("_sum_plain", iterate::sum_plain),
        ("_flatten_plain", iterate::flatten_plain),
        ("_fill", iterate::fill),
        ("_plain_text", strings::plain_text),
        ("_value_text", strings::value_text),
        ("_entry_cmp", iterate::entry_cmp_native),
    ]);
    iterate::allow_undefineds(vm);
    vm.native("parse", crate::parser::parse);
    vm.native("_json_parse", crate::parser::json_parse);
    vm.native("_json_number", json::json_number);
    vm.native("_json_text", json::json_text);
    vm.native("_xml_parse", crate::parser::xml_parse);
    vm.native("_bytes_text", buffers::bytes_text);
    vm.native("_buffer_size", buffers::buffer_size_now);
    vm.native("_stream_line", buffers::stream_line);
    vm.native("_names_of", maps::names_of);
    if vm.get_global("Debugger").is_none() {
        vm.global("Debugger", Value::Object(Vm::methods(&[("new", Some(todo))])));
    }
    core::allow_undefineds(vm);
    mark_leafs(vm);
    params::install(vm);
}

/// the methods of a kind
fn methods_of(vm: &mut Vm, kind: &'static str) -> Option<Gc<crate::collections::Object>> {
    let kind = vm.kind(kind);
    let cls = kind.cls.borrow().as_ref().map(|c| c.methods.borrow().clone());
    cls.or_else(|| kind.klass.borrow().clone())
}

/// the natives that scripts call most, of those that end at once: see Native::leaf
fn mark_leafs(vm: &mut Vm) {
    for name in [
        "bool", "not", "xor", "__list", "__map", "__set", "__object", "_values", "_unpack", "_args_rest", "_object_spread", "_map_spread", "eq", "neq", "compare", "lt", "lte", "gt", "gte",
        "add", "sub", "mul", "div", "idiv", "fdiv", "mod", "pow", "neg", "bnot", "band", "bor", "bxor", "lsh", "rsh",
        "rrsh", "sqrt", "isUndefined", "isDefined", "isNull", "isBool", "isInt", "isFloat", "isBignum", "isDecimal",
        "isNumber", "isString", "isList", "isObject", "isFunction", "isSet", "isMap", "isBytes", "isMutableBytes",
        "isMutableList", "isMutableMap", "isMutableSet", "isBuffer", "isRegex", "_settable", "_setindexop", "_same",
        "_type_name", "_setfield", "_seal", "_isa", "isUserClass", "_is_user_object", "isMutableObject",
        "_entry_cmp", "_plain_text", "_sum_plain", "_flatten_plain", "_json_text", "_json_number", "_stream_line",
    ] {
        if let Some(Value::Native(n)) = vm.get_global(name) {
            n.leaf.set(true);
            if name == "_settable" {
                n.op.set(crate::vm::OP_IS_SETTABLE);
            }
        }
    }
    let methods: &[(&'static str, &[&str])] = &[
        ("List", &["size", "get", "call", "first", "last", "set", "add", "prepend", "cat", "slice", "remove", "reverse",
                   "contains", "has", "toList", "toSet", "mutable", "isEmpty", "indexOf", "min", "max", "join"]),
        ("MutableList", &["size", "get", "call", "set", "add", "pop", "first", "last", "contains", "has", "slice", "toList", "toSet",
                          "isEmpty", "indexOf", "min", "max", "join"]),
        ("Map", &["size", "get", "call", "has", "set", "del", "keys", "values", "mutable", "isEmpty", "first", "last", "min",
                  "max", "toList"]),
        ("MutableMap", &["size", "get", "call", "set", "has", "keys", "values", "toMap", "isEmpty", "min", "max", "toList"]),
        ("Set", &["size", "has", "add", "del", "toList", "mutable", "isEmpty", "indexOf", "min", "max"]),
        ("MutableSet", &["size", "has", "add", "del", "toList", "toSet", "isEmpty", "indexOf", "min", "max"]),
        ("String", &["size", "byteSize", "get", "call", "code", "startsWith", "endsWith", "find", "slice", "cat", "lower",
                     "upper", "trim", "isEmpty", "split", "replace"]),
        ("Buffer", &["size", "readByte", "_line"]),
        ("Args", &["size", "get", "call", "block", "has", "slice", "isEmpty"]),
        ("Int", &["abs", "toChar", "toString", "floor", "round", "ceil", "trunc"]),
        ("Decimal", &["abs", "floor", "round", "ceil", "trunc"]),
        ("Float", &["abs", "floor", "round", "ceil", "trunc"]),
    ];
    for &(table_kind, names) in methods {
        let table = methods_of(vm, table_kind).expect("a kind without methods");
        for name in names {
            if let Some(Value::Native(n)) = table.get_str(name) {
                n.leaf.set(true);
                match (table_kind, *name) {
                    ("List", "get") => n.op.set(crate::vm::OP_IS_LIST_GET),
                    ("MutableList", "get") => n.op.set(crate::vm::OP_IS_MLIST_GET),
                    ("MutableList", "set") => n.op.set(crate::vm::OP_IS_MLIST_SET),
                    ("MutableList", "add") => n.op.set(crate::vm::OP_IS_MLIST_ADD),
                    _ => {}
                }
            }
        }
    }
}

/// the members of opaque values that are not methods of their kind
pub fn opaque_resolve(_vm: &Vm, o: &AnyOpaque, _v: &Value, name: &Sym) -> Option<Value> {
    tasks::msg_queue_input_resolve(o).or_else(|| mutable::resolve(o, name))
}

/// a native the Rust VM does not have yet (see tables.rs)
pub fn todo(vm: &mut Vm, args: &Gc<crate::args::Args>) -> crate::vm::Flow {
    let name = match (&args.target, &args.method) {
        (Some(t), Some(m)) => format!("{}.{}", t.kind_name(), m.as_str()),
        (_, Some(m)) => m.as_str().to_string(),
        _ => match &args.fn_ {
            Value::Native(n) => n.name.as_str().to_string(),
            f => crate::print::tl_str(f),
        },
    };
    vm.fail(format!("{} is not in the Rust VM yet", name))
}
