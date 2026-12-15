// The natives: functions of the VM itself, as globals and as the methods of its kinds of values.

pub mod boot;
pub mod buffers;
pub mod core;
pub mod files;
pub mod functions;
pub mod io;
pub mod kinds;
pub mod lists;
pub mod maps;
pub mod numbers;
pub mod objects;
pub mod sets;
pub mod strings;
pub mod tables;
pub mod tasks;

use crate::heap::Gc;
use crate::value::{Sym, Value};
use crate::vm::{Opaque, Vm};

pub fn install(vm: &mut Vm) {
    core::install(vm);
    kinds::install(vm);
    tasks::install(vm);
    boot::install(vm);
    io::install(vm);
    files::install(vm);
    objects::install(vm);
    vm.native("parse", crate::parser::parse);
    // globals of the C VM that are not here yet: calling one throws
    for name in [
        "_class_members", "_module_frame", "random", "_json_parse", "_bytes_text", "_names_of",
        "_fields_of", "_map_from_pairs", "dlopen",
    ] {
        if vm.get_global(name).is_none() {
            vm.native(name, todo);
        }
    }
    if vm.get_global("Debugger").is_none() {
        vm.global("Debugger", Value::Object(Vm::methods(&[("new", Some(todo))])));
    }
    core::allow_undefineds(vm);
}

/// the members of opaque values that are not methods of their kind
pub fn opaque_resolve(_vm: &Vm, o: &Gc<dyn Opaque>, _v: &Value, _name: &Sym) -> Option<Value> {
    tasks::msg_queue_input_resolve(o)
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
