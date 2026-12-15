// Files, directories and their streams (evio.c, var.c and journal.c of the C VM), on the host
// interface of host.rs: a File is a handle of the host; reading and writing are commands, and a
// task that would block waits in io.tl's io loop (_io_waitread, _io_waitwrite) as with the C VM.

use std::any::Any;
use std::cell::{Cell, RefCell};

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::host::{open_flags, Op, Reply};
use crate::natives::kinds::Buffer;
use crate::natives::tasks;
use crate::value::Value;
use crate::vm::{downcast_opaque, Delivery, Flow, NativeFn, NativeFrame, Opaque, Step, Vm};

use super::core::is_jump;

// ---- streams ----

/// the state of a host handle, shared by its File, Reader and Writer
pub struct Stream {
    pub handle: u64,
    closed: Cell<bool>,
    // reading
    inbox: RefCell<Vec<u8>>,
    eof: Cell<bool>,
    reading: Cell<bool>,
    rclosed: Cell<bool>,
    read_msg: RefCell<Option<Value>>,
    read_error: RefCell<Option<String>>,
    // writing
    writing: Cell<bool>,
    wclosed: Cell<bool>,
    write_msg: RefCell<Option<Value>>,
    write_error: RefCell<Option<String>>,
    /// closed while a write was still being done: the host closes it once that is done
    close_after_write: Cell<bool>,
}

pub struct File {
    pub stream: Gc<Stream>,
    reader: Value,
    writer: Value,
}
pub struct Reader(Gc<Stream>);
pub struct Writer(Gc<Stream>);

macro_rules! opaque_kind {
    ($t:ty, $name:expr) => {
        impl Opaque for $t {
            fn kind_name(&self) -> &'static str {
                $name
            }
            fn as_any(&self) -> &dyn Any {
                self
            }
        }
    };
}
impl Opaque for File {
    fn kind_name(&self) -> &'static str {
        "File"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn to_text(&self, _v: &Value) -> String {
        let fd = if self.stream.closed.get() { -1 } else { self.stream.handle as i64 };
        format!("<File@{}>", fd)
    }
}
opaque_kind!(Reader, "Reader");
opaque_kind!(Writer, "Writer");

pub fn file_value(handle: u64) -> Value {
    let stream = gc(Stream {
        handle,
        closed: Cell::new(false),
        inbox: RefCell::new(vec![]),
        eof: Cell::new(false),
        reading: Cell::new(false),
        rclosed: Cell::new(false),
        read_msg: RefCell::new(None),
        read_error: RefCell::new(None),
        writing: Cell::new(false),
        wclosed: Cell::new(false),
        write_msg: RefCell::new(None),
        write_error: RefCell::new(None),
        close_after_write: Cell::new(false),
    });
    let reader = Value::Opaque(crate::heap::gc_opaque(Reader(stream.clone())));
    let writer = Value::Opaque(crate::heap::gc_opaque(Writer(stream.clone())));
    Value::Opaque(crate::heap::gc_opaque(File { stream, reader, writer }))
}

fn of<T: 'static>(v: Option<&Value>) -> Option<Gc<T>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<T>(o),
        _ => None,
    }
}
fn file_of(v: Option<&Value>) -> Option<Gc<File>> {
    of::<File>(v)
}
fn buffer_arg(args: &Args) -> Option<Gc<Buffer>> {
    of::<Buffer>(args.get(0))
}

/// the reply to a Read or Write of a stream
pub fn stream_done(vm: &mut Vm, s: &Gc<Stream>, read: bool, reply: Reply) {
    if read {
        s.reading.set(false);
        match reply {
            Reply::Bytes(b) if b.is_empty() => s.eof.set(true),
            Reply::Bytes(b) => s.inbox.borrow_mut().extend_from_slice(&b),
            Reply::Error(e) => *s.read_error.borrow_mut() = Some(e),
            _ => s.eof.set(true),
        }
        if let Some(m) = s.read_msg.borrow_mut().take() {
            tasks::reply_message(vm, &m, Ok(Value::Null));
        }
    } else {
        s.writing.set(false);
        if s.close_after_write.replace(false) {
            vm.host_send(Op::Close { handle: s.handle });
        }
        if let Reply::Error(e) = reply {
            *s.write_error.borrow_mut() = Some(e);
        }
        if let Some(m) = s.write_msg.borrow_mut().take() {
            tasks::reply_message(vm, &m, Ok(Value::Null));
        }
    }
}

/// reader.read(buf): the bytes there are into buf, 0 at the end, null when it would block
fn reader_read(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.this()) else { return vm.fail("expected a Reader") };
    let Some(buf) = buffer_arg(args) else { return vm.fail("expected a locked Buffer") };
    let s = &r.0;
    if s.closed.get() || s.rclosed.get() {
        return Value::Int(0).into();
    }
    if let Some(e) = s.read_error.borrow_mut().take() {
        return vm.fail(format!("{}: read: failed: {}", s.handle, e));
    }
    let data = std::mem::take(&mut *s.inbox.borrow_mut());
    if !data.is_empty() {
        buf.write(&data);
        return Value::Int(data.len() as i64).into();
    }
    if s.eof.get() {
        s.rclosed.set(true);
        return Value::Int(0).into();
    }
    Value::Null.into()
}
fn reader_is_closed(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.this()) else { return vm.fail("expected a Reader") };
    Value::Bool(r.0.closed.get() || r.0.rclosed.get()).into()
}
fn reader_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.this()) else { return vm.fail("expected a Reader") };
    r.0.rclosed.set(true);
    Value::Null.into()
}

/// writer.write(buf): hands the bytes of buf to the host, null while an earlier write is going on
fn writer_write(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    let Some(buf) = buffer_arg(args) else { return vm.fail("expected a locked Buffer") };
    let s = w.0.clone();
    if s.closed.get() {
        return vm.fail("write: already closed");
    }
    if s.wclosed.get() {
        return vm.fail("writer: already closed");
    }
    if let Some(e) = s.write_error.borrow_mut().take() {
        return vm.fail(format!("{}: write: failed: {}", s.handle, e));
    }
    if buf.size() == 0 {
        return vm.fail("write: failed: buffer empty");
    }
    if s.writing.get() {
        return Value::Null.into();
    }
    let bytes = buf.take(buf.size());
    let len = bytes.len() as i64;
    if s.handle == 1 {
        vm.out.extend_from_slice(&bytes);
        if vm.out.len() > 4096 {
            vm.flush();
        }
    } else {
        s.writing.set(true);
        vm.host_stream(Op::Write { handle: s.handle, bytes }, s.clone(), false);
    }
    Value::Int(len).into()
}
fn writer_is_closed(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    Value::Bool(w.0.closed.get() || w.0.wclosed.get()).into()
}
fn writer_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    w.0.wclosed.set(true);
    Value::Null.into()
}

fn file_reader(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match file_of(args.this()) {
        Some(f) => f.reader.clone().into(),
        None => vm.fail("expected a File"),
    }
}
fn file_writer(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match file_of(args.this()) {
        Some(f) => f.writer.clone().into(),
        None => vm.fail("expected a File"),
    }
}
fn file_is_closed(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match file_of(args.this()) {
        Some(f) => Value::Bool(f.stream.closed.get()).into(),
        None => vm.fail("expected a File"),
    }
}
/// close a stream; tasks that wait for it go on
fn close_stream(vm: &mut Vm, s: &Gc<Stream>) {
    if s.closed.get() {
        return;
    }
    s.closed.set(true);
    if s.writing.get() {
        s.close_after_write.set(true);
    } else {
        vm.host_send(Op::Close { handle: s.handle });
    }
    for m in [s.read_msg.borrow_mut().take(), s.write_msg.borrow_mut().take()].into_iter().flatten() {
        tasks::reply_message(vm, &m, Ok(Value::Null));
    }
}
fn file_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = file_of(args.this()) else { return vm.fail("expected a File") };
    close_stream(vm, &f.stream);
    Value::Null.into()
}

// ---- the io loop's side (io.tl's ioloop) ----

fn io_waitread(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.get(0)) else { return vm.fail("expected a Reader") };
    let Some(msg) = args.get(1).cloned() else { return vm.fail("expect a Msg") };
    let s = r.0.clone();
    if s.closed.get() {
        return vm.fail("file is closed");
    }
    if !s.inbox.borrow().is_empty() || s.eof.get() || s.read_error.borrow().is_some() {
        tasks::reply_message(vm, &msg, Ok(Value::Null));
        return Value::Null.into();
    }
    *s.read_msg.borrow_mut() = Some(msg);
    if !s.reading.get() {
        s.reading.set(true);
        vm.host_stream(Op::Read { handle: s.handle }, s.clone(), true);
    }
    Value::Null.into()
}
fn io_waitwrite(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.get(0)) else { return vm.fail("expected a Writer") };
    let Some(msg) = args.get(1).cloned() else { return vm.fail("expect a Msg") };
    let s = w.0.clone();
    if s.closed.get() {
        return vm.fail("file is closed");
    }
    if !s.writing.get() {
        tasks::reply_message(vm, &msg, Ok(Value::Null));
    } else {
        *s.write_msg.borrow_mut() = Some(msg);
    }
    Value::Null.into()
}
fn io_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = file_of(args.get(0)) else { return vm.fail("expected a File") };
    close_stream(vm, &f.stream);
    Value::Null.into()
}

// ---- opening files and directories ----

fn str_arg(args: &Args, at: usize) -> Option<String> {
    match args.get(at)? {
        Value::Str(s) => Some(s.as_str().to_string()),
        _ => None,
    }
}

fn reply_fail(vm: &mut Vm, what: &str, reply: Reply) -> Value {
    match reply {
        Reply::Error(e) => vm.error(format!("{}: {}", what, e)),
        r => vm.error(format!("{}: unexpected reply from the host: {:?}", what, r)),
    }
}

fn file_open(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a file name") };
    let flags = match args.get(1) {
        Some(Value::Int(f)) if *f >= 0 => *f,
        _ => return vm.fail("expected flags"),
    };
    let path = vm.host_path(&name);
    vm.host_request(Op::Open { path, flags }, move |vm, reply| -> Delivery {
        match reply {
            Reply::Handle(h) => Ok(file_value(h)),
            Reply::Error(e) => Err(vm.error(format!("open: failed: {} file: '{}'", e, name))),
            r => Err(reply_fail(vm, "open", r)),
        }
    })
}
fn file_from(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.get(0) {
        Some(Value::Int(fd)) if *fd >= 0 => file_value(*fd as u64).into(),
        _ => vm.fail("espected a file descriptor"),
    }
}

/// a directory listing: read gives the names one by one, then null
pub struct Dir {
    names: RefCell<std::collections::VecDeque<String>>,
}
opaque_kind!(Dir, "Dir");

fn dir_open(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a String") };
    let path = vm.host_path(&name);
    vm.host_request(Op::ListDir { path }, move |vm, reply| -> Delivery {
        match reply {
            Reply::Names(mut names) => {
                names.insert(0, "..".into());
                names.insert(0, ".".into());
                Ok(Value::Opaque(crate::heap::gc_opaque(Dir { names: RefCell::new(names.into()) })))
            }
            Reply::Error(e) => Err(vm.error(format!("opendir: failed: {} for: '{}'", e, name))),
            r => Err(reply_fail(vm, "opendir", r)),
        }
    })
}
fn dir_read(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(d) = of::<Dir>(args.this()) else { return vm.fail("expected a Dir") };
    let n = d.names.borrow_mut().pop_front();
    n.map(Value::string).unwrap_or(Value::Null).into()
}
fn dir_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(d) = of::<Dir>(args.this()) else { return vm.fail("expected a Dir") };
    d.names.borrow_mut().clear();
    Value::Null.into()
}
fn dir_each(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(d) = of::<Dir>(args.this()) else { return vm.fail("expected a Dir") };
    let Some(block) = args.block().cloned() else { return Value::Null.into() };
    Flow::Push(Box::new(DirEach { dir: d, block }))
}
struct DirEach {
    dir: Gc<Dir>,
    block: Value,
}
impl DirEach {
    fn next(&mut self) -> Step {
        let n = self.dir.names.borrow_mut().pop_front();
        match n {
            None => Step::Done(Value::Null),
            Some(n) => Step::Call(gc(Args::new(self.block.clone(), vec![Value::string(n)]))),
        }
    }
}
impl NativeFrame for DirEach {
    fn name(&self) -> &str {
        "Dir.each"
    }
    fn resume(&mut self, _vm: &mut Vm, _value: Value) -> Step {
        self.next()
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        if is_jump(vm, &error, &vm.syms.continue_) {
            return self.next();
        }
        if is_jump(vm, &error, &vm.syms.break_) {
            return Step::Done(Value::Null);
        }
        Step::Pass(error)
    }
}

/// a file system operation that gives null: mkdir, rmdir, unlink
fn fs_op(vm: &mut Vm, args: &Gc<Args>, what: &'static str, op: fn(String) -> Op) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a String") };
    let path = vm.host_path(&name);
    vm.host_request(op(path), move |vm, reply| -> Delivery {
        match reply {
            Reply::Done => Ok(Value::Null),
            r => Err(reply_fail(vm, what, r)),
        }
    })
}
fn io_mkdir(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    fs_op(vm, args, "mkdir", |path| Op::Mkdir { path })
}
fn io_rmdir(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    fs_op(vm, args, "rmdir", |path| Op::Rmdir { path })
}
fn io_unlink(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    fs_op(vm, args, "unlink", |path| Op::Unlink { path })
}
/// _io_rename(from, to): rename a file or directory
fn io_rename(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (Some(from), Some(to)) = (str_arg(args, 0), str_arg(args, 1)) else { return vm.fail("expected a String") };
    let (from, to) = (vm.host_path(&from), vm.host_path(&to));
    vm.host_request(Op::Rename { from, to }, |vm, reply| -> Delivery {
        match reply {
            Reply::Done => Ok(Value::Null),
            r => Err(reply_fail(vm, "rename", r)),
        }
    })
}

fn io_readlink(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a String") };
    let otherwise = args.get(1).cloned().filter(|v| !v.is_undef()).unwrap_or(Value::Null);
    let path = vm.host_path(&name);
    vm.host_request(Op::Readlink { path }, move |vm, reply| -> Delivery {
        match reply {
            Reply::Link(Some(l)) => Ok(Value::string(l)),
            Reply::Link(None) => Ok(otherwise),
            r => Err(reply_fail(vm, "readlink", r)),
        }
    })
}
/// chdir(name): the working directory of the VM, once the host says it is a directory
fn io_chdir(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a String") };
    let path = normalize(&vm.host_path(&name));
    let p = path.clone();
    // the reply comes while another task may run: change the locals of this one
    let task = vm.task.clone();
    let locals = vm.task_locals();
    vm.host_request(Op::Stat { path }, move |vm, reply| -> Delivery {
        match reply {
            Reply::Stat(Some(s)) if s.mode & 0o170000 == 0o040000 => {
                let locals = locals.set(&crate::value::Str::sym("cwd"), Value::string(p));
                if Gc::ptr_eq(&vm.task, &task) {
                    vm.locals = Some(locals);
                } else {
                    task.inner.borrow_mut().locals = Some(locals);
                }
                Ok(Value::Null)
            }
            Reply::Stat(Some(_)) => Err(vm.error(format!("chdir: not a directory: {}", p))),
            Reply::Stat(None) => Err(vm.error("chdir: No such file or directory")),
            r => Err(reply_fail(vm, "chdir", r)),
        }
    })
}
/// a path without . and .. parts
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = vec![];
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}

// ---- Var, tapes, _unique ----

pub struct Var(RefCell<Value>);
opaque_kind!(Var, "Var");

fn var_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.get(0).cloned().unwrap_or(Value::Null);
    Value::Opaque(crate::heap::gc_opaque(Var(RefCell::new(v)))).into()
}
/// _var_get(var) and var.get
fn var_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(v) = of::<Var>(args.this()).or_else(|| of::<Var>(args.get(0))) else { return vm.fail("expected a Var") };
    let x = v.0.borrow().clone();
    x.into()
}
fn var_set_fn(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(v) = of::<Var>(args.get(0)) else { return vm.fail("expected a Var") };
    let x = args.get(1).cloned().unwrap_or(Value::Null);
    *v.0.borrow_mut() = x.clone();
    x.into()
}
fn var_set_method(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(v) = of::<Var>(args.this()) else { return vm.fail("expected a Var") };
    let x = args.get(0).cloned().unwrap_or(Value::Null);
    *v.0.borrow_mut() = x.clone();
    x.into()
}

thread_local! {
    static UNIQUE: Cell<i64> = Cell::new(0);
}
fn unique(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Int(UNIQUE.with(|u| {
        u.set(u.get() + 1);
        u.get()
    }))
    .into()
}

pub fn install(vm: &mut Vm) {
    let natives: &[(&str, NativeFn)] = &[
        ("_io_waitread", io_waitread),
        ("_io_waitwrite", io_waitwrite),
        ("_io_close", io_close),
        ("_File_open", file_open),
        ("_File_from", file_from),
        ("_Dir_open", dir_open),
        ("_io_mkdir", io_mkdir),
        ("_io_rmdir", io_rmdir),
        ("_io_unlink", io_unlink),
        ("_io_rename", io_rename),
        ("_io_readlink", io_readlink),
        ("_io_chdir", io_chdir),
        ("_Var_new", var_new),
        ("_var_get", var_get),
        ("_var_set", var_set_fn),
        ("isVar", |_, a| Value::Bool(of::<Var>(a.get(0)).is_some()).into()),
        ("_unique", unique),
        ("_tty_is", |_, _| Value::Bool(false).into()),
    ];
    vm.natives(natives);
    for (name, v) in [
        ("_File_RDONLY", open_flags::RDONLY),
        ("_File_WRONLY", open_flags::WRONLY),
        ("_File_RDWR", open_flags::RDWR),
        ("_File_APPEND", open_flags::APPEND),
        ("_File_CREAT", open_flags::CREAT),
        ("_File_TRUNC", open_flags::TRUNC),
        ("_File_EXCL", open_flags::EXCL),
        ("_Stat_IFMT", 0o170000),
        ("_Stat_IFREG", 0o100000),
        ("_Stat_IFDIR", 0o040000),
        ("_Stat_IFLNK", 0o120000),
    ] {
        vm.global(name, Value::Int(v));
    }
    let todo = Some(super::todo as NativeFn);
    super::kinds::install_kind(vm, "File", &[
        ("port", todo),
        ("ip", todo),
        ("peer_port", todo),
        ("peer_ip", todo),
        ("isClosed", Some(file_is_closed)),
        ("close", Some(file_close)),
        ("reader", Some(file_reader)),
        ("writer", Some(file_writer)),
    ]);
    super::kinds::install_kind(vm, "Reader", &[
        ("read", Some(reader_read)),
        ("accept", todo),
        ("isClosed", Some(reader_is_closed)),
        ("close", Some(reader_close)),
    ]);
    super::kinds::install_kind(vm, "Writer", &[
        ("write", Some(writer_write)),
        ("isClosed", Some(writer_is_closed)),
        ("close", Some(writer_close)),
    ]);
    super::kinds::install_kind(vm, "Dir", &[("read", Some(dir_read)), ("each", Some(dir_each)), ("close", Some(dir_close))]);
    super::kinds::install_kind(vm, "Var", &[("get", Some(var_get)), ("set", Some(var_set_method))]);
    vm.global("Var", Value::Object(Vm::methods(&[("new", Some(var_new))])));
    // not in the Rust VM yet: sockets, terminals
    for name in [
        "_Socket_sendto", "_Socket_recvfrom", "_Socket_resolve", "_Socket_connect",
        "_ServerSocket_listen", "_Socket_connect_unix", "_Socket_udp", "_tty_setRaw", "_tty_setup",
        "_tty_restore", "_tty_size", "_tty_echoOff", "_tty_echoOn",
    ] {
        vm.native(name, super::todo);
    }
}

// ---- what the collector sees (heap.rs) ----

impl crate::heap::Trace for Dir {
    const MAY_CYCLE: bool = false;
}
impl crate::heap::Trace for Stream {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        for c in [&self.read_msg, &self.write_msg] {
            if let Ok(v) = c.try_borrow() {
                t.values(v.iter())
            }
        }
    }
    fn clear_cells(&self) {
        for c in [&self.read_msg, &self.write_msg] {
            if let Ok(mut v) = c.try_borrow_mut() {
                *v = None;
            }
        }
    }
}
impl crate::heap::Trace for File {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.stream);
        t.value(&self.reader);
        t.value(&self.writer);
    }
}
impl crate::heap::Trace for Reader {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.0)
    }
}
impl crate::heap::Trace for Writer {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.0)
    }
}
impl crate::heap::Trace for Var {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(v) = self.0.try_borrow() {
            t.value(&v)
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut v) = self.0.try_borrow_mut() {
            *v = Value::Null;
        }
    }
}
