// What http.tl needs that is too slow in hotel, or that the public natives do not do.

use std::io::Read;

use flate2::read::{GzDecoder, ZlibDecoder};

use crate::args::Args;
use crate::heap::Gc;
use crate::vm::{Flow, Vm};

use super::buffers::{bytes_of, bytes_value};

pub fn install(vm: &mut Vm) {
    vm.native("_ws_unmask", unmask);
    vm.native("_http_inflate", inflate);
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

// _http_inflate(bytes, gzip, max): as zlib.inflate, but throws when more than max bytes come out
fn inflate(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (Some(data), Some(max)) = (args.get(0).and_then(bytes_of), args.get(2).and_then(|v| v.as_int())) else {
        return vm.fail("_http_inflate: expected Bytes and a size");
    };
    let data: &[u8] = &data.0;
    let limit = max.max(0) as u64 + 1;
    let mut out = vec![];
    let res = if args.get(1).is_some_and(|v| v.truthy()) {
        GzDecoder::new(data).take(limit).read_to_end(&mut out)
    } else {
        ZlibDecoder::new(data).take(limit).read_to_end(&mut out)
    };
    match res {
        Ok(n) if n as u64 >= limit => vm.fail("the body is too large"),
        Ok(_) => bytes_value(out).into(),
        Err(e) => vm.fail(format!("unable to inflate: {}", e)),
    }
}
