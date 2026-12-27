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
use hotel::memfs::{MemFs, Want};
use hotel::value::{Str, Value};
use hotel::vm::Vm;

#[global_allocator]
static POOL: hotel::pool::Pool = hotel::pool::Pool::new();

#[link(wasm_import_module = "env")]
extern "C" {
    /// milliseconds, monotonic (performance.now)
    fn hotel_now() -> f64;
    /// milliseconds since the epoch (Date.now)
    fn hotel_wall() -> f64;
    /// a panic: the VM is broken, its message (utf8) for the console
    fn hotel_panic(ptr: *const u8, len: usize);
    /// fill len bytes at ptr from a secure random source (crypto.getRandomValues): 1, or 0 when
    /// there is none
    fn hotel_random(ptr: *mut u8, len: usize) -> i32;
    /// a new canvas of width by height pixels: its handle, or -1 when there are none here
    fn hotel_canvas_new(width: u32, height: u32) -> i32;
    /// do canvas commands: per command its canvas (u32), its length (u32), the command (see
    /// hotel::natives::canvas::enc)
    fn hotel_canvas_draw(ptr: *const u8, len: usize);
    /// do a command that reads back: the length of its result, which hotel_canvas_take gives
    fn hotel_canvas_read(handle: u32, ptr: *const u8, len: usize) -> usize;
    /// copy the result of the last read to ptr
    fn hotel_canvas_take(ptr: *mut u8);
    /// the canvas is no longer used
    fn hotel_canvas_release(handle: u32);
}

/// the canvases of the page (hotel.js): commands are batched until something reads back, or the VM
/// stops running (hotel_run)
#[derive(Default)]
struct PageCanvas {
    batch: Vec<u8>,
}

impl hotel::natives::canvas::CanvasHost for PageCanvas {
    fn create(&mut self, width: u32, height: u32) -> Result<u32, String> {
        match unsafe { hotel_canvas_new(width, height) } {
            h if h >= 0 => Ok(h as u32),
            _ => Err("this page has no canvas".into()),
        }
    }
    fn draw(&mut self, handle: u32, cmd: &[u8]) {
        self.batch.extend_from_slice(&handle.to_le_bytes());
        self.batch.extend_from_slice(&(cmd.len() as u32).to_le_bytes());
        self.batch.extend_from_slice(cmd);
        if self.batch.len() > 1 << 20 {
            self.flush();
        }
    }
    fn read(&mut self, handle: u32, cmd: &[u8]) -> Vec<u8> {
        self.flush();
        let n = unsafe { hotel_canvas_read(handle, cmd.as_ptr(), cmd.len()) };
        let mut out = vec![0u8; n];
        unsafe { hotel_canvas_take(out.as_mut_ptr()) };
        out
    }
    fn release(&mut self, handle: u32) {
        self.flush();
        unsafe { hotel_canvas_release(handle) };
    }
    fn flush(&mut self) {
        if !self.batch.is_empty() {
            unsafe { hotel_canvas_draw(self.batch.as_ptr(), self.batch.len()) };
            self.batch.clear();
        }
    }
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
fn entropy(buf: &mut [u8]) -> bool {
    unsafe { hotel_random(buf.as_mut_ptr(), buf.len()) == 1 }
}

struct State {
    vm: Option<Vm>,
    fs: MemFs,
    out: Vec<u8>,
    /// commands that need something the page has to get first (see MemFs::wants), and what it was asked for
    waiting: Vec<hotel::host::Command>,
    wanted: Vec<Want>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { vm: None, fs: MemFs::new(), out: vec![], waiting: vec![], wanted: vec![] });
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// bytes JavaScript wrote at ptr
unsafe fn bytes(ptr: *mut u8, len: usize) -> Vec<u8> {
    if len == 0 {
        return vec![];
    }
    Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)).into_vec()
}
unsafe fn text(ptr: *mut u8, len: usize) -> String {
    String::from_utf8_lossy(&bytes(ptr, len)).into_owned()
}

/// room for len bytes, which the call it is passed to takes over
#[no_mangle]
pub extern "C" fn hotel_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::NonNull::<u8>::dangling().as_ptr();
    }
    Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8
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
///
/// # Safety
/// path and data are from hotel_alloc with that length, written, and not used again
#[no_mangle]
pub unsafe extern "C" fn hotel_put_file(path: *mut u8, path_len: usize, data: *mut u8, data_len: usize) {
    let path = text(path, path_len);
    let data = bytes(data, data_len);
    with(|s| {
        s.wanted.retain(|w| *w != Want::File(path.clone()));
        s.fs.put(&path, data)
    });
}

/// the files below path are elsewhere: the page gets them when they are needed (hotel_wanted). Again to forget
/// what it gave
///
/// # Safety
/// path is from hotel_alloc with that length, written, and not used again
#[no_mangle]
pub unsafe extern "C" fn hotel_mount(path: *mut u8, path_len: usize) {
    let path = text(path, path_len);
    with(|s| s.fs.mount(&path));
}

/// what the page has to get, once each, in the out buffer: lines of "names <directory>", to answer with
/// hotel_put_names, or "file <path>", with hotel_put_file or hotel_no_file; and then hotel_run. The number of bytes
#[no_mangle]
pub extern "C" fn hotel_wanted() -> usize {
    with(|s| {
        let mut asked: Vec<Want> = vec![];
        for want in s.waiting.iter().filter_map(|c| s.fs.wants(&c.op)) {
            if !s.wanted.contains(&want) && !asked.contains(&want) {
                asked.push(want);
            }
        }
        let lines: Vec<String> = asked
            .iter()
            .map(|w| match w {
                Want::Names(dir) => format!("names {}", dir),
                Want::File(path) => format!("file {}", path),
            })
            .collect();
        s.wanted.extend(asked);
        s.out = lines.join("\n").into_bytes();
        s.out.len()
    })
}

/// what is in a directory below hotel_mount: lines of "d name" and "<size> name"
///
/// # Safety
/// path and names are from hotel_alloc with that length, written, and not used again
#[no_mangle]
pub unsafe extern "C" fn hotel_put_names(path: *mut u8, path_len: usize, names: *mut u8, names_len: usize) {
    let path = text(path, path_len);
    let names = text(names, names_len);
    let entries = names.lines().filter_map(|l| l.split_once(' ')).map(|(size, name)| (name.to_string(), size.parse().ok()));
    with(|s| {
        s.wanted.retain(|w| *w != Want::Names(path.clone()));
        s.fs.put_dir(&path, entries.collect())
    });
}

/// a file hotel_wanted asked for that the page could not get
///
/// # Safety
/// path is from hotel_alloc with that length, written, and not used again
#[no_mangle]
pub unsafe extern "C" fn hotel_no_file(path: *mut u8, path_len: usize) {
    let path = text(path, path_len);
    with(|s| {
        s.wanted.retain(|w| *w != Want::File(path.clone()));
        s.fs.gone(&path)
    });
}

/// a file of the file system in memory, in the out buffer; -1 when there is none
///
/// # Safety
/// path is from hotel_alloc with that length, written, and not used again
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
///
/// # Safety
/// args is from hotel_alloc with that length, written, and not used again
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
        vm.entropy = entropy;
        vm.canvas = Some(Box::new(PageCanvas::default()));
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
            // what was drawn shows when the page gets its turn
            hotel::natives::canvas::flush(vm);
            // the file system is in memory: commands are done at once
            // (but those below hotel_mount wait until the page got what they need)
            let mut commands = std::mem::take(&mut s.waiting);
            commands.extend(vm.take_commands());
            let (waiting, commands): (Vec<_>, Vec<_>) = commands.into_iter().partition(|c| s.fs.wants(&c.op).is_some());
            s.waiting = waiting;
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
///
/// # Safety
/// url and body are from hotel_alloc with that length, written, and not used again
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

/// how many commands canvas src was given (what it shows changes with it), -1 when there is no
/// canvas src: the page draws a canvas again as it changes (see index.html renderDrawing)
#[no_mangle]
pub extern "C" fn hotel_canvas_version(src: u32) -> f64 {
    hotel::natives::canvas::version_of(src).map_or(-1.0, |v| v as f64)
}

/// draw canvas src on canvas dst (one of the page, see hotel.js showCanvas) as it was after its
/// first upto commands (all when upto < 0), or as it is now when it no longer has them; 0, or -1
/// when there is no canvas src
#[no_mangle]
pub extern "C" fn hotel_canvas_show(src: u32, upto: f64, dst: u32) -> i32 {
    with(|s| match s.vm.as_mut() {
        Some(vm) => {
            let upto = (upto >= 0.0).then_some(upto as usize);
            if hotel::natives::canvas::show(vm, src, upto, dst) { 0 } else { -1 }
        }
        None => -1,
    })
}
