// zlib: deflate and inflate (zlib and gzip framing), matching cmodules/zlib.c of the C VM.
// Built on flate2's pure-Rust miniz_oxide backend so it works identically on POSIX, Windows and wasm.

use std::io::{Read, Write};

use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::{GzEncoder, ZlibEncoder};
use flate2::Compression;

use crate::args::Args;
use crate::heap::Gc;
use crate::value::Value;
use crate::vm::{Flow, Vm};

use super::buffers::{bytes_of, bytes_value};

pub fn install(vm: &mut Vm) {
    vm.global(
        "zlib",
        Value::Object(Vm::methods(&[
            ("deflate", Some(deflate)),
            ("inflate", Some(inflate)),
        ])),
    );
}

/// zlib.deflate(bytes, level=-1, gzip=false) -> Bytes
fn deflate(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(input) = args.get(0).and_then(bytes_of) else {
        return vm.fail("require input binary as arg[1]");
    };
    let level = match args.get(1).and_then(|v| v.as_int()) {
        None => Compression::default(),
        Some(n) if n < 0 => Compression::default(),
        Some(n) if n > 9 => Compression::best(),
        Some(n) => Compression::new(n as u32),
    };
    let gzip = args.get(2).is_some_and(|v| v.truthy());
    let data = &input.0;
    let res = if gzip {
        let mut enc = GzEncoder::new(Vec::new(), level);
        enc.write_all(data).and_then(|()| enc.finish())
    } else {
        let mut enc = ZlibEncoder::new(Vec::new(), level);
        enc.write_all(data).and_then(|()| enc.finish())
    };
    match res {
        Ok(out) => bytes_value(out).into(),
        Err(e) => vm.fail(format!("unable to deflate: {}", e)),
    }
}

/// zlib.inflate(bytes, gzip=false) -> Bytes
fn inflate(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(input) = args.get(0).and_then(bytes_of) else {
        return vm.fail("require input binary as arg[1]");
    };
    let gzip = args.get(1).is_some_and(|v| v.truthy());
    let data: &[u8] = &input.0;
    let mut out = Vec::new();
    let res = if gzip {
        GzDecoder::new(data).read_to_end(&mut out)
    } else {
        ZlibDecoder::new(data).read_to_end(&mut out)
    };
    match res {
        Ok(_) => bytes_value(out).into(),
        Err(e) => vm.fail(format!("unable to inflate: {}", e)),
    }
}
