// zlib: deflate and inflate (zlib and gzip framing).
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

const DEFAULT_MAX_INFLATE: u64 = 64 * 1024 * 1024;

/// zlib.inflate(bytes, gzip=false, maxSize=67108864) -> Bytes
fn inflate(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(input) = args.get(0).and_then(bytes_of) else {
        return vm.fail("require input binary as arg[1]");
    };
    let gzip = args.get(1).is_some_and(|v| v.truthy());
    let max_size = match args.get(2).or_else(|| args.named("maxSize")) {
        None | Some(Value::Null) | Some(Value::Undef(_)) => DEFAULT_MAX_INFLATE,
        Some(v) => match v.as_int() {
            Some(n) if n >= 0 => n as u64,
            _ => return vm.fail("zlib.inflate: maxSize must be a non-negative integer"),
        },
    };
    let data: &[u8] = &input.0;
    let limit = max_size.saturating_add(1);
    let mut out = Vec::new();
    let res = if gzip {
        GzDecoder::new(data).take(limit).read_to_end(&mut out)
    } else {
        ZlibDecoder::new(data).take(limit).read_to_end(&mut out)
    };
    match res {
        Ok(n) if n as u64 >= limit => {
            vm.fail(format!("unable to inflate: output exceeds maximum size of {} bytes", max_size))
        }
        Ok(_) => bytes_value(out).into(),
        Err(e) => vm.fail(format!("unable to inflate: {}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::gc;

    #[test]
    fn inflate_respects_max_size_against_zip_bomb() {
        let mut vm = Vm::new();
        // 10 MB of zeros compresses to ~10 KB (1000:1 zip bomb)
        let zeros = bytes_value(vec![0u8; 10 * 1024 * 1024]);
        let def_args = gc(Args::new(Value::Null, vec![zeros, Value::Int(9), Value::Bool(false)]));
        let Flow::Value(compressed) = deflate(&mut vm, &def_args) else {
            panic!("deflate failed");
        };
        let inf_args = gc(Args::new(Value::Null, vec![compressed, Value::Bool(false), Value::Int(1024 * 1024)]));
        match inflate(&mut vm, &inf_args) {
            Flow::Throw(_) => {}
            Flow::Value(v) => {
                let n = bytes_of(&v).map(|b| b.0.len()).unwrap_or(0);
                panic!("zlib.inflate ignored max size and inflated {} bytes from zip bomb", n);
            }
            _ => panic!("unexpected flow"),
        }
    }
}
