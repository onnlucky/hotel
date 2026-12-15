// The hotel VM for the browser (wasm32-unknown-unknown): plain exported functions, no bindgen.
// JavaScript (web/hotel.js) drives it, as host.rs describes: it puts files in a file system in
// memory (the modules, the scratch file), boots init, calls run with a time budget, and asks
// scripts things with request; the VM never blocks.
//
// Strings and bytes go in through memory JavaScript gets with hotel_alloc; what comes out is put
// in an out buffer (hotel_out_ptr, hotel_out_len) that the next call replaces.

use std::cell::RefCell;

use hotel::args::Args;
use hotel::code::load_module;
use hotel::heap::gc;
use hotel::host::{Op, Reply, RunState};
use hotel::memfs::MemFs;
use hotel::value::{Str, Value};
use hotel::vm::Vm;

#[link(wasm_import_module = "env")]
extern "C" {
    /// milliseconds, monotonic (performance.now)
    fn hotel_now() -> f64;
    /// milliseconds since the epoch (Date.now)
    fn hotel_wall() -> f64;
    /// a panic: the VM is broken, its message (utf8) for the console
    fn hotel_panic(ptr: *const u8, len: usize);
}

fn panic_hook(info: &std::panic::PanicHookInfo) {
    let msg = info.to_string();
    unsafe { hotel_panic(msg.as_ptr(), msg.len()) };
}

fn clock() -> f64 {
    unsafe { hotel_now() / 1000.0 }
}
fn wall_clock() -> f64 {
    unsafe { hotel_wall() / 1000.0 }
}

struct State {
    vm: Option<Vm>,
    fs: MemFs,
    out: Vec<u8>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { vm: None, fs: MemFs::new(), out: vec![] });
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// bytes JavaScript wrote at ptr
unsafe fn bytes(ptr: *mut u8, len: usize) -> Vec<u8> {
    if len == 0 {
        return vec![];
    }
    Vec::from_raw_parts(ptr, len, len)
}
unsafe fn text(ptr: *mut u8, len: usize) -> String {
    String::from_utf8_lossy(&bytes(ptr, len)).into_owned()
}

/// room for len bytes, which the call it is passed to takes over
#[no_mangle]
pub extern "C" fn hotel_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[no_mangle]
pub extern "C" fn hotel_out_ptr() -> *const u8 {
    with(|s| s.out.as_ptr())
}

#[no_mangle]
pub extern "C" fn hotel_out_len() -> usize {
    with(|s| s.out.len())
}

/// put a file in the file system in memory
#[no_mangle]
pub unsafe extern "C" fn hotel_put_file(path: *mut u8, path_len: usize, data: *mut u8, data_len: usize) {
    let path = text(path, path_len);
    let data = bytes(data, data_len);
    with(|s| s.fs.put(&path, data));
}

/// a file of the file system in memory, in the out buffer; -1 when there is none
#[no_mangle]
pub unsafe extern "C" fn hotel_get_file(path: *mut u8, path_len: usize) -> i32 {
    let path = text(path, path_len);
    with(|s| match s.fs.get(&path) {
        Some(f) => {
            s.out = f.clone();
            0
        }
        None => -1,
    })
}

/// boot: run /modules/init.tlb with args (separated by newlines); 0, or -1 with the reason in the
/// out buffer
#[no_mangle]
pub unsafe extern "C" fn hotel_boot(args: *mut u8, args_len: usize) -> i32 {
    let args = text(args, args_len);
    std::panic::set_hook(Box::new(panic_hook));
    with(|s| {
        s.fs.now = wall_clock() as i64;
        let Some(init) = s.fs.get("/modules/init.tlb").cloned() else {
            s.out = b"no /modules/init.tlb".to_vec();
            return -1;
        };
        let module = match load_module(&init, Str::new("/modules/init.tlb")) {
            Ok(m) => m,
            Err(e) => {
                s.out = format!("error loading init: {}", e).into_bytes();
                return -1;
            }
        };
        let mut vm = Vm::new();
        vm.clock = clock;
        vm.wall_clock = wall_clock;
        vm.host.cwd = "/home".into();
        vm.host.env.insert("TL_MODULE_PATH".into(), "/modules".into());
        vm.host.env.insert("HOME".into(), "/home".into());
        vm.global("system", hotel::natives::io::system_object(None, "/"));
        vm.init_module = Some(module.clone());
        vm.compiler = s.fs.get("/modules/compiler.tlb").map(|c| c.clone().into());
        vm.link(&module);
        let script_args: Vec<Value> = args.split('\n').filter(|a| !a.is_empty()).map(Value::str).collect();
        vm.start_module(&module, gc(Args::new(Value::Null, script_args)));
        s.vm = Some(vm);
        0
    })
}

/// run for at most budget milliseconds: 0 more to run (call again soon), 1 everything waits (call
/// again at hotel_next_timer, or after a request), 2 done (the main task ended)
#[no_mangle]
pub extern "C" fn hotel_run(budget: f64) -> i32 {
    with(|s| {
        let Some(vm) = s.vm.as_mut() else { return 2 };
        let until = clock() + budget / 1000.0;
        loop {
            let left = (until - clock()).max(0.0);
            let state = vm.run(left);
            // the file system is in memory: commands are done at once
            let commands = vm.take_commands();
            let any = !commands.is_empty();
            for c in commands {
                let reply = match &c.op {
                    // stdout and stderr go to the output, stdin is empty
                    Op::Write { handle: 1 | 2, bytes } => {
                        vm.out.extend_from_slice(bytes);
                        Reply::Done
                    }
                    Op::Read { handle: 0 } => Reply::Bytes(vec![]),
                    Op::Close { handle: 0..=2 } => Reply::Done,
                    op => s.fs.execute(op),
                };
                vm.complete(c.id, reply);
            }
            match state {
                RunState::Done => return 2,
                _ if any && clock() < until => continue,
                RunState::Ready => return 0,
                RunState::Wait(_) => return if any { 0 } else { 1 },
            }
        }
    })
}

/// milliseconds until the next timer, -1 when there is none
#[no_mangle]
pub extern "C" fn hotel_next_timer() -> f64 {
    with(|s| match s.vm.as_ref().and_then(|vm| vm.next_timer()) {
        Some(due) => ((due - clock()) * 1000.0).max(0.0),
        None => -1.0,
    })
}

/// what was printed since the last call, in the out buffer; its length
#[no_mangle]
pub extern "C" fn hotel_take_output() -> usize {
    with(|s| {
        let out = s.vm.as_mut().map(|vm| vm.take_output()).unwrap_or_default();
        s.out = out;
        s.out.len()
    })
}

/// ask the script something (see host.rs): the id of the request
#[no_mangle]
pub unsafe extern "C" fn hotel_request(url: *mut u8, url_len: usize, body: *mut u8, body_len: usize) -> f64 {
    let url = text(url, url_len);
    let body = text(body, body_len);
    with(|s| match s.vm.as_mut() {
        Some(vm) => vm.request(&url, &body) as f64,
        None => -1.0,
    })
}

/// the replies since the last call, in the out buffer: per reply its id and length (u32, little
/// endian), then its text; how many there are
#[no_mangle]
pub extern "C" fn hotel_take_replies() -> usize {
    with(|s| {
        let replies = s.vm.as_mut().map(|vm| vm.take_replies()).unwrap_or_default();
        let mut out = vec![];
        for (id, text) in &replies {
            out.extend_from_slice(&(*id as u32).to_le_bytes());
            out.extend_from_slice(&(text.len() as u32).to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        s.out = out;
        replies.len()
    })
}

/// the result of the main task once done, as text, in the out buffer
#[no_mangle]
pub extern "C" fn hotel_result() -> usize {
    with(|s| {
        let text = match s.vm.as_ref().and_then(|vm| vm.result()) {
            Some(Ok(v)) => hotel::print::tl_str(&v),
            Some(Err(e)) => format!("Error: {}", hotel::print::tl_str(&e)),
            None => String::new(),
        };
        s.out = text.into_bytes();
        s.out.len()
    })
}
