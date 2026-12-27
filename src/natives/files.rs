// Files, directories and their streams, on the host interface of host.rs: a File is a handle of
// the host; reading and writing are commands, and a task that would block waits in io.tl's io loop
// (_io_waitread, _io_waitwrite).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::host::{open_flags, Op, Reply, TtyOp};
use crate::natives::kinds::Buffer;
use crate::natives::tasks;
use crate::task::Lock;
use crate::value::Value;
use crate::vm::{downcast_opaque, Delivery, Flow, NativeFn, NativeFrame, Opaque, Step, Vm};

use super::core::is_jump;

// ---- streams ----

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Byte,
    Listener,
    Udp,
}

/// the state of a host handle, shared by its File, Reader and Writer
pub struct Stream {
    pub handle: u64,
    pub kind: StreamKind,
    /// opened by its path: losing a write to it is an error, also when it is closed
    is_file: bool,
    /// several writes may go out as one: not for datagrams, nor stderr and what else is not ours, which other
    /// processes may write to as well
    merges: Cell<bool>,
    closed: Cell<bool>,
    // reading
    inbox: RefCell<Vec<u8>>,
    accepted: RefCell<VecDeque<u64>>,
    datagrams: RefCell<VecDeque<(Vec<u8>, String, u16)>>,
    eof: Cell<bool>,
    /// the id of the command that reads, 0 when there is none
    reading: Cell<u64>,
    rclosed: Cell<bool>,
    /// who waits to read, longest first
    read_msgs: RefCell<Vec<Value>>,
    read_error: RefCell<Option<String>>,
    // writing
    /// the id of the command that writes, 0 when there is none
    writing: Cell<u64>,
    wclosed: Cell<bool>,
    /// who waits until the write is done: the task writing, and the ones that close it
    write_msgs: RefCell<Vec<Value>>,
    write_error: RefCell<Option<String>>,
    /// closed while a write was still being done: the host closes it once that is done
    close_after_write: Cell<bool>,
    /// the last bytes to write, given while a write was still being done
    last: RefCell<Vec<u8>>,
    /// writer half-closed while a write was still being done
    shutdown_after_write: Cell<bool>,
    /// when (Vm::clock) the write being done started, or last got some of its bytes out
    wrote: Cell<f64>,
    /// where its handle goes for the host to close when nothing refers to the stream any more; None for
    /// one that is not ours to close (stdin, stdout, stderr)
    unused: Option<Unused>,
}
/// the handles the host has to close (Vm::take_commands)
pub type Unused = std::rc::Rc<RefCell<Vec<u64>>>;

impl Drop for Stream {
    fn drop(&mut self) {
        let Some(unused) = &self.unused else { return };
        let mut unused = unused.borrow_mut();
        // connections nobody took
        unused.extend(self.accepted.get_mut().drain(..));
        if !self.closed.get() {
            unused.push(self.handle);
        }
    }
}

impl Stream {
    /// the message of task when it waits to read (or write), which it does no more
    pub fn take_message(&self, task: &Gc<crate::task::Task>, read: bool) -> Option<Value> {
        let ours = |m: &Value| tasks::message_sender(m).is_some_and(|t| Gc::ptr_eq(&t, task));
        let mut waiting = if read { &self.read_msgs } else { &self.write_msgs }.borrow_mut();
        let at = waiting.iter().position(ours)?;
        Some(waiting.remove(at))
    }
    pub fn has_readers(&self) -> bool {
        !self.read_msgs.borrow().is_empty()
    }
    pub fn wrote(&self, now: f64) {
        self.wrote.set(now);
    }
    pub fn last_wrote(&self) -> f64 {
        self.wrote.get()
    }
    /// abort any lingering write after close; returns the handle to close if it was still pending
    pub fn force_close(&self) -> Option<u64> {
        if self.close_after_write.replace(false) {
            self.last.borrow_mut().clear();
            Some(self.handle)
        } else {
            None
        }
    }
}

pub struct File {
    pub stream: Gc<Stream>,
    reader: Value,
    writer: Value,
}
pub struct Reader(Gc<Stream>, Lock);
pub struct Writer(Gc<Stream>, Lock);

macro_rules! opaque_kind {
    ($t:ty, $name:expr) => {
        impl Opaque for $t {
            fn kind_name(&self) -> &'static str {
                $name
            }
        }
    };
}
impl Opaque for File {
    fn kind_name(&self) -> &'static str {
        "File"
    }
    fn to_text(&self, _v: &Value) -> String {
        let fd = if self.stream.closed.get() { -1 } else { self.stream.handle as i64 };
        format!("<File@{}>", fd)
    }
}
impl Opaque for Reader {
    fn kind_name(&self) -> &'static str {
        "Reader"
    }
    fn lock(&self) -> Option<&Lock> {
        Some(&self.1)
    }
}
impl Opaque for Writer {
    fn kind_name(&self) -> &'static str {
        "Writer"
    }
    fn lock(&self) -> Option<&Lock> {
        Some(&self.1)
    }
}

pub fn file_value(vm: &Vm, handle: u64) -> Value {
    file_value_kind(vm, handle, StreamKind::Byte)
}

fn file_value_kind(vm: &Vm, handle: u64, kind: StreamKind) -> Value {
    new_file(handle, kind, false, Some(vm.host.unused.clone()))
}

fn new_file(handle: u64, kind: StreamKind, is_file: bool, unused: Option<Unused>) -> Value {
    let stream = gc(Stream {
        handle,
        kind,
        is_file,
        merges: Cell::new(kind == StreamKind::Byte && unused.is_some()),
        closed: Cell::new(false),
        inbox: RefCell::new(vec![]),
        accepted: RefCell::new(VecDeque::new()),
        datagrams: RefCell::new(VecDeque::new()),
        eof: Cell::new(false),
        reading: Cell::new(0),
        rclosed: Cell::new(false),
        read_msgs: RefCell::new(vec![]),
        read_error: RefCell::new(None),
        writing: Cell::new(0),
        wclosed: Cell::new(false),
        write_msgs: RefCell::new(vec![]),
        write_error: RefCell::new(None),
        close_after_write: Cell::new(false),
        last: RefCell::new(vec![]),
        shutdown_after_write: Cell::new(false),
        wrote: Cell::new(0.0),
        unused,
    });
    let reader = Value::Opaque(crate::heap::gc_opaque(Reader(stream.clone(), Lock::default())));
    let writer = Value::Opaque(crate::heap::gc_opaque(Writer(stream.clone(), Lock::default())));
    Value::Opaque(crate::heap::gc_opaque(File { stream, reader, writer }))
}

fn of<T: crate::vm::Opaque>(v: Option<&Value>) -> Option<Gc<T>> {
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

/// the reply to a Read, Accept, RecvFrom or Write of a stream
pub fn stream_done(vm: &mut Vm, s: &Gc<Stream>, read: bool, reply: Reply) {
    if read {
        s.reading.set(0);
        match reply {
            // somebody else may wait to read since
            Reply::Cancelled if s.has_readers() && !s.closed.get() => return start_read(vm, s),
            Reply::Cancelled => {}
            Reply::Bytes(b) if b.is_empty() => s.eof.set(true),
            Reply::Bytes(b) => s.inbox.borrow_mut().extend_from_slice(&b),
            Reply::Handle(h) if s.closed.get() => vm.host_send(Op::Close { handle: h }),
            Reply::Handle(h) => s.accepted.borrow_mut().push_back(h),
            Reply::Datagram { bytes, ip, port } => s.datagrams.borrow_mut().push_back((bytes, ip, port)),
            Reply::Error(e) => *s.read_error.borrow_mut() = Some(e),
            _ => s.eof.set(true),
        }
        go_on(vm, &s.read_msgs);
    } else {
        s.writing.set(0);
        let last = std::mem::take(&mut *s.last.borrow_mut());
        if !last.is_empty() && !matches!(reply, Reply::Error(_)) {
            host_write(vm, s, last);
            s.write_msgs.borrow().iter().for_each(|m| awaits(m, s.writing.get()));
            return;
        }
        if s.close_after_write.replace(false) {
            vm.close_write_done(s);
            vm.host_send(Op::Close { handle: s.handle });
        } else if s.shutdown_after_write.replace(false) {
            vm.host_send(Op::ShutdownWrite { handle: s.handle });
        }
        if let Reply::Error(e) = reply {
            *s.write_error.borrow_mut() = Some(e);
        }
        go_on(vm, &s.write_msgs);
    }
}
/// all that wait try again, in the order they came. Those that find nothing wait again: waking only the
/// first could lose what came, when that one is aborted before it runs
fn go_on(vm: &mut Vm, waiting: &RefCell<Vec<Value>>) {
    let waiting = std::mem::take(&mut *waiting.borrow_mut());
    for m in waiting {
        tasks::reply_message(vm, &m, Ok(Value::Null));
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
fn reader_accept(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.this()) else { return vm.fail("expected a Reader") };
    let s = &r.0;
    if s.closed.get() || s.rclosed.get() {
        return Value::Null.into();
    }
    if let Some(e) = s.read_error.borrow_mut().take() {
        return vm.fail(format!("{}: accept: failed: {}", s.handle, e));
    }
    if let Some(h) = s.accepted.borrow_mut().pop_front() {
        return file_value(vm, h).into();
    }
    if s.eof.get() {
        s.rclosed.set(true);
    }
    Value::Null.into()
}
fn reader_is_closed(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.this()) else { return vm.fail("expected a Reader") };
    Value::Bool(r.0.closed.get() || r.0.rclosed.get()).into()
}
/// lock-free check for Stream.readClosed so it does not block on a task waiting to read
fn reader_closed_fn(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.get(0)) else { return vm.fail("expected a Reader") };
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
    let size = buf.size();
    if s.writing.get() != 0 {
        let Some(bytes) = room(vm, &s, size) else { return Value::Null.into() };
        bytes.extend_from_slice(&buf.take(size));
    } else {
        host_write(vm, &s, buf.take(size));
    }
    Value::Int(size as i64).into()
}
/// how many bytes writes may be put together to
const MOST_MERGED: usize = 64 * 1024;
/// where size more bytes can go that are written with those of the write that still waits for the host
fn room<'a>(vm: &'a mut Vm, s: &Stream, size: usize) -> Option<&'a mut Vec<u8>> {
    if !s.merges.get() {
        return None;
    }
    vm.host_last_write(s.writing.get()).filter(|b| b.len() + size <= MOST_MERGED)
}
/// writer.put(wbuf, values): write strings and Bytes at once, without waiting, when nothing is in the way; how many
/// bytes, or null when it did nothing and it has to go the long way (Stream._write in io.tl)
fn writer_put(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    let (Some(wbuf), Some(Value::List(values))) = (buffer_arg(args), args.get(1)) else {
        return vm.fail("expected a Buffer and a list");
    };
    let s = &w.0;
    let ours = wbuf.lock.is_free() || wbuf.lock.owned_by(&vm.task);
    if !ours || wbuf.size() != 0 || s.handle == 1 || s.closed.get() || s.wclosed.get() || s.write_error.borrow().is_some() {
        return Value::Null.into();
    }
    fn part(v: &Value) -> Option<&[u8]> {
        match v {
            Value::Str(s) => Some(s.as_str().as_bytes()),
            v => crate::vm::opaque::<super::buffers::Bytes>(v).map(|b| &b.0[..]),
        }
    }
    let Some(size) = values.items.iter().map(|v| part(v).map(<[u8]>::len)).sum::<Option<usize>>() else {
        return Value::Null.into();
    };
    if size == 0 {
        return Value::Null.into();
    }
    let parts = values.items.iter().filter_map(part);
    if s.writing.get() != 0 {
        let Some(bytes) = room(vm, s, size) else { return Value::Null.into() };
        parts.for_each(|p| bytes.extend_from_slice(p));
    } else {
        let mut bytes = Vec::with_capacity(size);
        parts.for_each(|p| bytes.extend_from_slice(p));
        host_write(vm, s, bytes);
    }
    Value::Int(size as i64).into()
}
fn host_write(vm: &mut Vm, s: &Gc<Stream>, bytes: Vec<u8>) {
    if s.handle == 1 {
        vm.out.extend_from_slice(&bytes);
        if vm.out.len() > 4096 {
            vm.flush();
        }
    } else {
        s.wrote((vm.clock)());
        s.writing.set(vm.host_stream(Op::Write { handle: s.handle, bytes }, s.clone(), false));
    }
}
/// what is in buf goes out before the stream is closed, without waiting: after a write that is still going on.
/// Also what another task is in the middle of writing: each write is in buf as a whole. Not after one that failed
fn write_last(vm: &mut Vm, s: &Gc<Stream>, buf: &Buffer) {
    if buf.size() == 0 || s.closed.get() || s.wclosed.get() || s.write_error.borrow().is_some() {
        return;
    }
    let bytes = buf.take(buf.size());
    if s.writing.get() != 0 {
        s.last.borrow_mut().extend_from_slice(&bytes);
    } else {
        host_write(vm, s, bytes);
    }
}
/// writer.last(buf): write what is in buf, and take no more, as the stream is about to be closed
fn writer_last(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    let Some(buf) = buffer_arg(args) else { return vm.fail("expected a Buffer") };
    write_last(vm, &w.0, &buf);
    w.0.wclosed.set(true);
    Value::Null.into()
}
/// lock-free writer.last(buf) for Stream.close so closing does not wait for a hung writer
fn writer_last_fn(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.get(0)) else { return vm.fail("expected a Writer") };
    let Some(buf) = of::<Buffer>(args.get(1)) else { return vm.fail("expected a Buffer") };
    write_last(vm, &w.0, &buf);
    w.0.wclosed.set(true);
    Value::Null.into()
}
/// writer.isBusy: whether the host is still writing to a file; not when it was closed meanwhile, and not for a
/// connection or pipe: who reads the other end may first want this program to read
fn writer_is_busy(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    Value::Bool(w.0.is_file && w.0.writing.get() != 0 && !w.0.closed.get()).into()
}
/// _writer_moving(writer, seconds): whether the host is still writing to a connection or pipe, and the other side
/// took some of it in the last seconds
fn writer_moving(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.get(0)) else { return vm.fail("expected a Writer") };
    let Some(seconds) = args.get(1).filter(|v| v.is_number()).map(crate::number::to_f64) else { return vm.fail("expected a number") };
    let moving = w.0.writing.get() != 0 && (vm.clock)() - w.0.last_wrote() < seconds;
    Value::Bool(moving).into()
}
/// _write_stall(seconds): sets how long a closed socket or pipe waits for who takes nothing (WRITE_STALL), for tests;
/// returns what it was
fn write_stall(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(seconds) = args.get(0).filter(|v| v.is_number()).map(crate::number::to_f64) else { return vm.fail("expected a number") };
    let was = std::mem::replace(&mut vm.write_stall, seconds);
    Value::Float(was).into()
}
/// writer.check: throws the error of an earlier write to a file that nobody was told about yet; that of a
/// connection or pipe is for the next write
fn writer_check(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    check_writer(vm, &w.0)
}
/// lock-free writer.check for Stream.close
fn writer_check_fn(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.get(0)) else { return vm.fail("expected a Writer") };
    check_writer(vm, &w.0)
}
fn check_writer(vm: &mut Vm, s: &Gc<Stream>) -> Flow {
    let error = if s.is_file { s.write_error.borrow_mut().take() } else { None };
    match error {
        Some(e) => vm.fail(format!("{}: write: failed: {}", s.handle, e)),
        None => Value::Null.into(),
    }
}
fn writer_is_closed(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    Value::Bool(w.0.closed.get() || w.0.wclosed.get()).into()
}
/// lock-free writer.isClosed for buffered writes
fn writer_closed_fn(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.get(0)) else { return vm.fail("expected a Writer") };
    Value::Bool(w.0.closed.get() || w.0.wclosed.get()).into()
}
/// writer.close(buf): say that no more will be written, after what is in buf
fn writer_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.this()) else { return vm.fail("expected a Writer") };
    let s = &w.0;
    if let Some(buf) = buffer_arg(args) {
        write_last(vm, s, &buf);
    }
    if !s.wclosed.replace(true) && !s.closed.get() {
        if s.writing.get() != 0 {
            s.shutdown_after_write.set(true);
        } else {
            vm.host_send(Op::ShutdownWrite { handle: s.handle });
        }
    }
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
/// how long a closed socket or pipe that still writes may have nothing go out, before it is closed all the same and
/// the rest is lost. Each time some goes out it starts again. Long enough for a program that is slow to start
/// reading, and for a network that is gone for a moment. The system takes more only when a good part of its
/// buffer is free, so who reads just a few KB a second can still be cut off
pub const WRITE_STALL: f64 = 30.0;

/// close a stream; tasks that wait for it go on
fn close_stream(vm: &mut Vm, s: &Gc<Stream>) {
    if s.closed.get() {
        // a second close while a write is still stalled forces an immediate close
        if s.close_after_write.replace(false) {
            s.last.borrow_mut().clear();
            vm.close_write_done(s);
            vm.host_send(Op::Close { handle: s.handle });
        }
        return;
    }
    s.closed.set(true);
    if s.reading.get() != 0 {
        vm.host_send(Op::CancelRead { handle: s.handle });
    }
    if s.writing.get() != 0 {
        s.close_after_write.set(true);
        if !s.is_file {
            vm.schedule_close_write(s.clone());
        }
    } else {
        vm.host_send(Op::Close { handle: s.handle });
    }
    go_on(vm, &s.read_msgs);
    go_on(vm, &s.write_msgs);
}
fn file_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = file_of(args.this()) else { return vm.fail("expected a File") };
    close_stream(vm, &f.stream);
    Value::Null.into()
}

/// _with_close(file, fn): run fn(), closing file on return, error, or abort (even with quota=0)
fn with_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(file) = file_of(args.get(0)) else { return vm.fail("expected a File") };
    let Some(block) = args.block().cloned().or_else(|| args.get(1).cloned()) else {
        close_stream(vm, &file.stream);
        return Value::Null.into();
    };
    Flow::Push(Box::new(CloseFrame { file, block: Some(block) }))
}

struct CloseFrame {
    file: Gc<File>,
    block: Option<Value>,
}

impl NativeFrame for CloseFrame {
    fn name(&self) -> &str {
        "_with_close"
    }
    fn hidden(&self) -> bool {
        true
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if let Some(b) = self.block.take() {
            return Step::Call(gc(Args::new(b, vec![])));
        }
        close_stream(vm, &self.file.stream);
        Step::Done(value)
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        close_stream(vm, &self.file.stream);
        Step::Pass(error)
    }
    fn unwound(&mut self, vm: &mut Vm) {
        close_stream(vm, &self.file.stream);
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.file);
        if let Some(b) = &self.block {
            t.value(b);
        }
    }
}

// ---- the io loop's side (io.tl's ioloop) ----

fn io_waitread(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(r) = of::<Reader>(args.get(0)) else { return vm.fail("expected a Reader") };
    let Some(msg) = args.get(1).cloned() else { return vm.fail("expect a Msg") };
    if vm.refuse_aborted(&msg) {
        return Value::Null.into();
    }
    let s = r.0.clone();
    if s.closed.get() {
        if s.kind == StreamKind::Udp {
            return vm.fail("file is closed");
        }
        // closed just before this: reading again gives the end
        tasks::reply_message(vm, &msg, Ok(Value::Null));
        return Value::Null.into();
    }
    let has_data = match s.kind {
        StreamKind::Byte => !s.inbox.borrow().is_empty(),
        StreamKind::Listener => !s.accepted.borrow().is_empty(),
        StreamKind::Udp => !s.datagrams.borrow().is_empty(),
    };
    if has_data || s.eof.get() || s.read_error.borrow().is_some() {
        tasks::reply_message(vm, &msg, Ok(Value::Null));
        return Value::Null.into();
    }
    awaits(&msg, s.reading.get());
    s.read_msgs.borrow_mut().push(msg);
    if s.reading.get() == 0 {
        start_read(vm, &s);
    } else {
        vm.host_await(s.reading.get());
    }
    Value::Null.into()
}
/// have the host read for the messages that wait
fn start_read(vm: &mut Vm, s: &Gc<Stream>) {
    let op = match s.kind {
        StreamKind::Byte => Op::Read { handle: s.handle },
        StreamKind::Listener => Op::Accept { handle: s.handle },
        StreamKind::Udp => Op::RecvFrom { handle: s.handle },
    };
    s.reading.set(vm.host_stream(op, s.clone(), true));
    s.read_msgs.borrow().iter().for_each(|m| awaits(m, s.reading.get()));
}
/// the sender of a message waits for command id
fn awaits(msg: &Value, id: u64) {
    if let Some(task) = tasks::message_sender(msg) {
        task.awaits.set(id);
    }
}
fn io_waitwrite(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(w) = of::<Writer>(args.get(0)) else { return vm.fail("expected a Writer") };
    let Some(msg) = args.get(1).cloned() else { return vm.fail("expect a Msg") };
    if vm.refuse_aborted(&msg) {
        return Value::Null.into();
    }
    let s = w.0.clone();
    if s.closed.get() {
        return vm.fail("file is closed");
    }
    if s.writing.get() == 0 {
        tasks::reply_message(vm, &msg, Ok(Value::Null));
    } else {
        awaits(&msg, s.writing.get());
        s.write_msgs.borrow_mut().push(msg);
    }
    Value::Null.into()
}
/// _io_close(file, msg): close it, and reply, for a file once the host is done writing; who else waits for it goes on at once
fn io_close(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(f) = file_of(args.get(0)) else { return vm.fail("expected a File") };
    let Some(msg) = args.get(1).cloned() else { return vm.fail("expect a Msg") };
    close_stream(vm, &f.stream);
    if f.stream.is_file && f.stream.writing.get() != 0 {
        awaits(&msg, f.stream.writing.get());
        f.stream.write_msgs.borrow_mut().push(msg);
    } else {
        tasks::reply_message(vm, &msg, Ok(Value::Null));
    }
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
        Reply::Unsupported => vm.error(format!("{}: not supported on this platform", what)),
        r => vm.error(format!("{}: unexpected reply from the host: {:?}", what, r)),
    }
}

// ---- sockets ----

fn file_addr(vm: &mut Vm, args: &Gc<Args>, peer: bool, want_port: bool) -> Flow {
    let Some(f) = file_of(args.this()) else { return vm.fail("expected a File") };
    let what = match (peer, want_port) {
        (false, true) => "file.port",
        (false, false) => "file.ip",
        (true, true) => "file.peer_port",
        (true, false) => "file.peer_ip",
    };
    if f.stream.closed.get() {
        return vm.fail(format!("{}: Bad file descriptor", what));
    }
    vm.host_request(Op::SocketAddr { handle: f.stream.handle, peer }, move |vm, reply| match reply {
        Reply::Addr { ip, port } => Ok(if want_port { Value::Int(port as i64) } else { Value::string(ip) }),
        r => Err(reply_fail(vm, what, r)),
    })
}

fn file_port(vm: &mut Vm, args: &Gc<Args>) -> Flow { file_addr(vm, args, false, true) }
fn file_ip(vm: &mut Vm, args: &Gc<Args>) -> Flow { file_addr(vm, args, false, false) }
fn file_peer_port(vm: &mut Vm, args: &Gc<Args>) -> Flow { file_addr(vm, args, true, true) }
fn file_peer_ip(vm: &mut Vm, args: &Gc<Args>) -> Flow { file_addr(vm, args, true, false) }

fn socket_resolve(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(host) = str_arg(args, 0) else { return vm.fail("expected a String") };
    vm.host_request(Op::Resolve { host }, |vm, reply| match reply {
        Reply::Link(Some(ip)) => Ok(Value::string(ip)),
        Reply::Link(None) => Ok(Value::Null),
        r => Err(reply_fail(vm, "resolve: getaddrinfo failed", r)),
    })
}

fn socket_connect(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(address) = str_arg(args, 0) else { return vm.fail("expected a ip address") };
    let Some(port) = args.get(1).and_then(|v| v.as_int()).filter(|&p| (0..=65535).contains(&p)) else {
        return vm.fail("expected a port");
    };
    vm.host_request(Op::Connect { address, port: port as u16 }, |vm, reply| match reply {
        Reply::Handle(h) => Ok(file_value(vm, h)),
        r => Err(reply_fail(vm, "tcp_connect", r)),
    })
}

fn socket_connect_unix(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(path) = str_arg(args, 0) else { return vm.fail("expected a unix path") };
    let dgram = args.get(1).is_some_and(|v| v.truthy());
    vm.host_request(Op::ConnectUnix { path, dgram }, move |vm, reply| match reply {
        Reply::Handle(h) => {
            let file = file_value(vm, h);
            if let (true, Some(f)) = (dgram, file_of(Some(&file))) {
                f.stream.merges.set(false);
            }
            Ok(file)
        }
        r => Err(reply_fail(vm, "unix_connect", r)),
    })
}

fn server_socket_listen(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let port = args.get(0).and_then(|v| v.as_int()).unwrap_or(0);
    if !(0..=65535).contains(&port) {
        return vm.fail("expected a port");
    }
    let backlog = args.get(1).and_then(|v| v.as_int()).unwrap_or(256) as i32;
    let host = args.named("host").and_then(|v| match v {
        Value::Str(s) => Some(s.as_str().to_string()),
        _ => None,
    });
    vm.host_request(Op::Listen { host, port: port as u16, backlog }, |vm, reply| match reply {
        Reply::Handle(h) => Ok(file_value_kind(vm, h, StreamKind::Listener)),
        r => Err(reply_fail(vm, "tcp_listen", r)),
    })
}

fn socket_udp(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let port = match args.get(0) {
        Some(v) if v.as_int().is_some() => {
            let p = v.as_int().unwrap();
            if !(0..=65535).contains(&p) {
                return vm.fail("expected a port");
            }
            Some(p as u16)
        }
        _ => None,
    };
    let broadcast = args.get(1).is_some_and(|v| v.truthy());
    let host = args.named("host").and_then(|v| match v {
        Value::Str(s) => Some(s.as_str().to_string()),
        _ => None,
    });
    vm.host_request(Op::Udp { host, port, broadcast }, |vm, reply| match reply {
        Reply::Handle(h) => Ok(file_value_kind(vm, h, StreamKind::Udp)),
        r => Err(reply_fail(vm, "udp socket", r)),
    })
}

fn socket_sendto(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(file) = file_of(args.get(0)) else { return vm.fail("expected a udp socket") };
    let Some(host) = str_arg(args, 1) else { return vm.fail("expected a host") };
    let Some(port) = args.get(2).and_then(|v| v.as_int()).filter(|&p| (0..=65535).contains(&p)) else {
        return vm.fail("expected a port");
    };
    let Some(buf) = of::<Buffer>(args.get(3)) else { return vm.fail("expected a buffer") };
    if file.stream.closed.get() {
        return vm.fail("sendto: Bad file descriptor");
    }
    let bytes = buf.bytes();
    let len = bytes.len();
    vm.host_request(Op::SendTo { handle: file.stream.handle, host, port: port as u16, bytes }, move |vm, reply| match reply {
        Reply::Done => {
            let _ = buf.take(len);
            Ok(Value::Int(len as i64))
        }
        r => Err(reply_fail(vm, "sendto: failed", r)),
    })
}

fn socket_recvfrom(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(file) = file_of(args.get(0)) else { return vm.fail("expected a udp socket") };
    let Some(buf) = of::<Buffer>(args.get(1)) else { return vm.fail("expected a buffer") };
    let s = &file.stream;
    if s.closed.get() || s.rclosed.get() {
        return Value::Null.into();
    }
    if let Some(e) = s.read_error.borrow_mut().take() {
        return vm.fail(format!("{}: recvfrom: failed: {}", s.handle, e));
    }
    if let Some((bytes, ip, port)) = s.datagrams.borrow_mut().pop_front() {
        buf.write(&bytes);
        return Value::Result(gc(vec![
            args.get(1).unwrap().clone(),
            Value::string(ip),
            Value::Int(port as i64),
        ]))
        .into();
    }
    if s.eof.get() {
        s.rclosed.set(true);
    }
    Value::Null.into()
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
            Reply::Handle(h) => Ok(new_file(h, StreamKind::Byte, true, Some(vm.host.unused.clone()))),
            Reply::Error(e) => Err(vm.error(format!("open: failed: {} file: '{}'", e, name))),
            r => Err(reply_fail(vm, "open", r)),
        }
    })
}
fn file_from(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.get(0) {
        Some(Value::Int(fd)) if *fd >= 0 => new_file(*fd as u64, StreamKind::Byte, false, None).into(),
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
    let Some(block) = args.block().cloned().or_else(|| args.get(0).cloned()) else { return Value::Null.into() };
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
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.dir);
        t.value(&self.block);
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

//. io.readlink(path, otherwise=null): the path a symbolic link points to, or `otherwise` if it is not a link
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

//. object Var: holds one value that can be replaced; a `var` is often simpler
//. Var.new(value): a new one, holding `value`
//. Var.get: the value it holds now
//. Var.set(value): replace the value; returns it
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

// ---- terminals ----

fn tty_req(vm: &mut Vm, args: &Gc<Args>, op: TtyOp) -> Flow {
    let Some(file) = file_of(args.get(0)) else { return vm.fail("expect a File") };
    if file.stream.closed.get() {
        return Value::Bool(false).into();
    }
    vm.host_request(Op::Tty { handle: file.stream.handle, op }, |vm, reply| match reply {
        Reply::Bool(b) => Ok(Value::Bool(b)),
        Reply::Done => Ok(Value::Null),
        Reply::TtySize { cols, rows } => Ok(Value::Result(gc(vec![Value::Int(cols), Value::Int(rows)]))),
        Reply::Unsupported => Ok(Value::Bool(false)),
        Reply::Error(e) => Err(vm.error(e)),
        r => Err(reply_fail(vm, "tty", r)),
    })
}

fn tty_is(vm: &mut Vm, args: &Gc<Args>) -> Flow { tty_req(vm, args, TtyOp::IsTty) }
fn tty_set_raw(vm: &mut Vm, args: &Gc<Args>) -> Flow { tty_req(vm, args, TtyOp::SetRaw) }
fn tty_restore(vm: &mut Vm, args: &Gc<Args>) -> Flow { tty_req(vm, args, TtyOp::Restore) }
fn tty_echo_off(vm: &mut Vm, args: &Gc<Args>) -> Flow { tty_req(vm, args, TtyOp::EchoOff) }
fn tty_echo_on(vm: &mut Vm, args: &Gc<Args>) -> Flow { tty_req(vm, args, TtyOp::EchoOn) }
fn tty_size(vm: &mut Vm, args: &Gc<Args>) -> Flow { tty_req(vm, args, TtyOp::Size) }

fn tty_setup(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let rate = args.get(1).and_then(|v| v.as_int()).unwrap_or(19200);
    let bytesize = args.get(2).and_then(|v| v.as_int()).unwrap_or(8);
    let parity = args.get(3).and_then(|v| v.as_int()).unwrap_or(0);
    let stopbits = args.get(4).and_then(|v| v.as_int()).unwrap_or(1);
    tty_req(vm, args, TtyOp::Setup { rate, bytesize, parity, stopbits })
}

thread_local! {
    static UNIQUE: Cell<i64> = const { Cell::new(0) };
}
// _unique(): a number that was not returned before; to tell objects apart in effect keys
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
        ("_reader_closed", reader_closed_fn),
        ("_writer_closed", writer_closed_fn),
        ("_writer_last", writer_last_fn),
        ("_writer_check", writer_check_fn),
        ("_writer_moving", writer_moving),
        ("_write_stall", write_stall),
        ("_with_close", with_close),
        ("_File_open", file_open),
        ("_File_from", file_from),
        ("_Socket_resolve", socket_resolve),
        ("_Socket_connect", socket_connect),
        ("_Socket_connect_unix", socket_connect_unix),
        ("_ServerSocket_listen", server_socket_listen),
        ("_Socket_udp", socket_udp),
        ("_Socket_sendto", socket_sendto),
        ("_Socket_recvfrom", socket_recvfrom),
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
        ("_tty_is", tty_is),
        ("_tty_setRaw", tty_set_raw),
        ("_tty_setup", tty_setup),
        ("_tty_restore", tty_restore),
        ("_tty_size", tty_size),
        ("_tty_echoOff", tty_echo_off),
        ("_tty_echoOn", tty_echo_on),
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
    super::kinds::install_kind(vm, "File", &[
        ("port", Some(file_port)),
        ("ip", Some(file_ip)),
        ("peer_port", Some(file_peer_port)),
        ("peer_ip", Some(file_peer_ip)),
        ("isClosed", Some(file_is_closed)),
        ("close", Some(file_close)),
        ("reader", Some(file_reader)),
        ("writer", Some(file_writer)),
    ]);
    super::kinds::install_kind(vm, "Reader", &[
        ("read", Some(reader_read)),
        ("accept", Some(reader_accept)),
        ("isClosed", Some(reader_is_closed)),
        ("close", Some(reader_close)),
    ]);
    super::kinds::install_kind(vm, "Writer", &[
        ("write", Some(writer_write)),
        ("isClosed", Some(writer_is_closed)),
        ("isBusy", Some(writer_is_busy)),
        ("check", Some(writer_check)),
        ("last", Some(writer_last)),
        ("put", Some(writer_put)),
        ("close", Some(writer_close)),
    ]);
    super::kinds::install_kind(vm, "Dir", &[("read", Some(dir_read)), ("each", Some(dir_each)), ("close", Some(dir_close))]);
    super::kinds::install_kind(vm, "Var", &[("get", Some(var_get)), ("set", Some(var_set_method))]);
    vm.global("Var", Value::Object(Vm::methods(&[("new", Some(var_new))])));
}

// ---- what the collector sees (heap.rs) ----

impl crate::heap::Trace for Dir {
    const MAY_CYCLE: bool = false;
}
impl crate::heap::Trace for Stream {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(v) = self.read_msgs.try_borrow() {
            t.values(v.iter())
        }
        if let Ok(v) = self.write_msgs.try_borrow() {
            t.values(v.iter())
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut v) = self.read_msgs.try_borrow_mut() {
            v.clear();
        }
        if let Ok(mut v) = self.write_msgs.try_borrow_mut() {
            v.clear();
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
