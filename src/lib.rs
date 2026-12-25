// hotel: a bytecode VM for the hotel language.

pub mod args;
pub mod code;
pub mod collections;
pub mod color;
pub mod decode;
pub mod deep;
pub mod env;
pub mod heap;
pub mod host;
#[cfg(not(target_arch = "wasm32"))]
pub mod native_host;
#[cfg(not(target_arch = "wasm32"))]
pub mod net;
#[cfg(not(target_arch = "wasm32"))]
pub mod tty;
#[cfg(unix)]
pub(crate) mod posix;
pub mod natives;
pub mod number;
pub mod ops;
pub mod parser;
pub mod journal;
pub mod memfs;
#[cfg(not(target_arch = "wasm32"))]
pub mod raster;
pub mod regex;
pub mod trace;
pub mod userclass;
pub mod pool;
pub mod preview;
pub mod print;
pub mod task;
pub mod undefined;
pub mod value;
pub mod vm;
