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
pub mod image;
pub mod math;
pub mod mutable;
pub mod numbers;
pub mod objects;
pub mod regex;
pub mod sets;
pub mod strings;
pub mod tables;
pub mod tasks;
pub mod time;
#[cfg(not(target_arch = "wasm32"))]
pub mod tls;
pub mod weakmap;
pub mod zlib;

use crate::heap::Gc;
use crate::value::{Sym, Value};
use crate::vm::{Opaque, Vm};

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
    #[cfg(not(target_arch = "wasm32"))]
    tls::install(vm);
    zlib::install(vm);
    files::install(vm);
    math::install(vm);
    objects::install(vm);
    classes::install(vm);
    frames::install(vm);
    journals::install(vm);
    process::install(vm);
    process::install_system(vm);
    crate::trace::install(vm);
    vm.natives(&[
        ("_sum_plain", iterate::sum_plain),
        ("_flatten_plain", iterate::flatten_plain),
        ("_fill", iterate::fill),
        ("_plain_text", strings::plain_text),
        ("_entry_cmp", iterate::entry_cmp_native),
    ]);
    iterate::allow_undefineds(vm);
    vm.native("parse", crate::parser::parse);
    vm.native("_json_parse", crate::parser::json_parse);
    vm.native("_json_number", json::json_number);
    vm.native("_json_text", json::json_text);
    vm.native("_xml_parse", crate::parser::xml_parse);
    vm.native("_bytes_text", buffers::bytes_text);
    vm.native("_names_of", maps::names_of);
    if vm.get_global("Debugger").is_none() {
        vm.global("Debugger", Value::Object(Vm::methods(&[("new", Some(todo))])));
    }
    core::allow_undefineds(vm);
}

/// the members of opaque values that are not methods of their kind
pub fn opaque_resolve(_vm: &Vm, o: &Gc<dyn Opaque>, _v: &Value, name: &Sym) -> Option<Value> {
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
