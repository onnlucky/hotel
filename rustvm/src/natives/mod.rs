// The natives: functions of the VM itself, as globals and as the methods of its kinds of values.

pub mod core;
pub mod kinds;
pub mod tasks;

use crate::heap::Gc;
use crate::value::{Sym, Value};
use crate::vm::{Opaque, Vm};

pub fn install(vm: &mut Vm) {
    core::install(vm);
    kinds::install(vm);
    tasks::install(vm);
}

/// the members of opaque values that are not methods of their kind
pub fn opaque_resolve(_vm: &Vm, o: &Gc<dyn Opaque>, _v: &Value, _name: &Sym) -> Option<Value> {
    tasks::msg_queue_input_resolve(o)
}
