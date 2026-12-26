// What http.tl needs that is too slow in hotel.

use crate::args::Args;
use crate::heap::Gc;
use crate::vm::{Flow, Vm};

use super::buffers::{bytes_of, bytes_value};

pub fn install(vm: &mut Vm) {
    vm.native("_ws_unmask", unmask);
}

// _ws_unmask(bytes, mask): the data of a WebSocket frame, its bytes xor the 4 of the mask in turn
fn unmask(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (Some(data), Some(mask)) = (args.get(0).and_then(bytes_of), args.get(1).and_then(bytes_of)) else {
        return vm.fail("_ws_unmask: expected Bytes and a mask");
    };
    let &[a, b, c, d] = &mask.0[..] else { return vm.fail("_ws_unmask: expected a mask of 4 bytes") };
    let mut out = data.0.to_vec();
    for four in out.chunks_mut(4) {
        for (x, m) in four.iter_mut().zip([a, b, c, d]) {
            *x ^= m;
        }
    }
    bytes_value(out).into()
}
