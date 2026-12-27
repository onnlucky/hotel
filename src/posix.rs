// The posix platform of the native host: does the commands of host.rs event driven.
//
// A command either completes at once (the file system: regular files are always ready), or waits for an event: a read of a pipe or tty until there is something to read, a write
// to a pipe until all is written, a Wait until the process ends. mio gives the readiness of file
// descriptors (kqueue on macOS and the BSDs, epoll on Linux). A handle is registered the first time a
// command waits for it, which also asks for its readiness as it is then, and stays so until it is closed.
//
// What has no event is done in threads (Event): looking up host names, opening a fifo (until its other
// end is opened), and waiting for a terminal kqueue refuses (/dev/tty).
//
// Processes end as events too: on macOS and the BSDs an EVFILT_PROC of a kqueue of our own (whose
// own fd is registered with mio), on Linux a pidfd. Where neither works, the loop wakes every 50ms
// to ask the processes still running (try_wait).

use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mio::net::{TcpListener, TcpStream, UdpSocket};
use mio::unix::SourceFd;
use mio::{Events, Interest, Poll, Token, Waker};

use crate::host::{open_flags, Op, Reply};
use crate::native_host::{execute_path, reason};
use crate::net;

const READ_SIZE: usize = 64 * 1024;
/// the tokens of handles are their number; process exits and waker use these
const PROC_TOKEN: usize = 1 << 40;
const KQUEUE_TOKEN: usize = (1 << 41) - 1;
const WAKER_TOKEN: usize = (1 << 41) - 2;
/// how long the loop waits at most while a process has no exit event
const PROC_POLL: Duration = Duration::from_millis(50);

/// what a helper thread did or saw
enum Event {
    Reply(u64, Reply),
    /// the fifo of an Open
    Opened(u64, std::io::Result<File>),
    /// a handle the event loop cannot watch can be read
    Readable(u64),
}

enum Handle {
    /// stdin of the VM: blocking, not ours to change; read when poll(2) says it is ready
    Stdin,
    /// a regular file: always ready
    File(File),
    /// a pipe (of a process, or a fifo), non blocking
    Pipe(OwnedFd),
    /// a pipe, device or socket that is not non blocking and shared with others: a copy of a descriptor
    /// (/dev/stdout, /dev/fd/3). Making it non blocking would do so for all of them, so it is read and
    /// written when ready says so
    Shared(OwnedFd),
    /// a connected TCP socket (mio)
    Tcp(TcpStream),
    /// a listening TCP socket (mio)
    Listener(TcpListener),
    /// a UDP socket (mio)
    Udp(UdpSocket),
    /// a Unix domain socket (stream or dgram), non blocking
    Unix(OwnedFd),
    /// a stream of a process that was not asked for: reads end at once, writes go nowhere
    Null,
    /// what a process that could not start wrote (its child writes why)
    Text(Vec<u8>),
}

impl Handle {
    /// for a pipe, device or socket opened by its path
    fn special(f: File) -> Handle {
        // SAFETY: fcntl on an fd we own
        let flags = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETFL) };
        if flags & libc::O_NONBLOCK != 0 {
            Handle::Pipe(f.into())
        } else {
            Handle::Shared(f.into())
        }
    }

    /// the file descriptor of what can be waited for
    fn fd(&self) -> Option<RawFd> {
        match self {
            Handle::Stdin => Some(0),
            Handle::Pipe(fd) | Handle::Unix(fd) | Handle::Shared(fd) => Some(fd.as_raw_fd()),
            Handle::Tcp(s) => Some(s.as_raw_fd()),
            Handle::Listener(l) => Some(l.as_raw_fd()),
            Handle::Udp(u) => Some(u.as_raw_fd()),
            Handle::File(_) | Handle::Null | Handle::Text(_) => None,
        }
    }
}

/// a command waiting for its handle to be ready
#[derive(Default)]
struct Waits {
    read: Option<u64>,
    /// the command, its bytes and how many of those are written
    write: Option<(u64, Vec<u8>, usize)>,
    /// a non-blocking TCP connect waiting for WRITABLE
    connect: Option<u64>,
    /// what it is registered for. That stays so when nothing waits any more: an event comes only when
    /// there is something new, and each command first tries whether it can go on without one
    registered: Option<Interest>,
    /// a thread waits until it can be read
    watched: bool,
    /// write end of a pipe closed to wake and terminate the watch_in_thread helper immediately
    cancel: Option<OwnedFd>,
}

struct Proc {
    /// None: it could not start, and ended with 255 at once
    child: Option<Child>,
    /// its exit code, once it ended
    exit: Option<i64>,
    /// the Wait commands
    waiters: Vec<u64>,
    /// its end comes as an event (kqueue or pidfd)
    watched: bool,
    pidfd: Option<OwnedFd>,
}

pub struct Platform {
    poll: Poll,
    waker: Arc<Waker>,
    /// of the helper threads
    threads: Arc<Mutex<Vec<Event>>>,
    resolver: net::Resolver,
    /// what a read reads into, before it is copied to a Vec of its size
    buffer: Vec<u8>,
    events: Events,
    handles: HashMap<u64, Handle>,
    waits: HashMap<u64, Waits>,
    next: u64,
    procs: HashMap<u64, Proc>,
    /// macOS and the BSDs: the kqueue process exits come in
    kqueue: Option<OwnedFd>,
    /// replies of waiting commands, for the VM
    done: Vec<(u64, Reply)>,
}

impl Platform {
    pub fn new() -> Platform {
        let poll = Poll::new().expect("cannot make an event loop");
        let waker = Arc::new(Waker::new(poll.registry(), Token(WAKER_TOKEN)).expect("cannot make a waker"));
        let kqueue = proc_kqueue(&poll);
        let threads = Arc::new(Mutex::new(vec![]));
        let resolver = {
            let (threads, waker) = (threads.clone(), waker.clone());
            net::Resolver::new(move |id, reply| {
                threads.lock().unwrap().push(Event::Reply(id, reply));
                let _ = waker.wake();
            })
        };
        Platform {
            poll,
            waker,
            threads,
            resolver,
            buffer: vec![0; READ_SIZE],
            events: Events::with_capacity(64),
            handles: HashMap::from([(0, Handle::Stdin)]),
            waits: HashMap::new(),
            next: 2,
            procs: HashMap::new(),
            kqueue,
            done: vec![],
        }
    }

    fn add(&mut self, h: Handle) -> u64 {
        self.next += 1;
        self.handles.insert(self.next, h);
        self.next
    }

    /// start command id: its reply, or None when it waits for an event (see wait)
    pub fn execute(&mut self, id: u64, op: Op) -> Option<Reply> {
        match op {
            Op::Open { path, flags } => self.open(id, path, flags),
            // reading a fifo or a terminal takes until the other side is done
            op @ (Op::ReadFile { .. } | Op::WriteFile { .. }) => {
                let (Op::ReadFile { path } | Op::WriteFile { path, .. }) = &op else { unreachable!() };
                if matches!(special(path), Special::No) {
                    return Some(execute_path(&op));
                }
                self.in_thread(move || Event::Reply(id, execute_path(&op)))
            }
            Op::Read { handle } => self.read(id, handle),
            Op::Write { handle, bytes } => self.write(id, handle, bytes),
            Op::Cancel { command } => {
                if self.resolver.cancel(command) {
                    self.done.push((command, Reply::Cancelled));
                }
                None
            }
            Op::CancelRead { handle } => {
                if let Some(w) = self.waits.get_mut(&handle) {
                    if let Some(id) = w.read.take() {
                        self.done.push((id, Reply::Cancelled));
                    }
                    w.cancel = None;
                    w.watched = false;
                }
                None
            }
            Op::CancelWrite { handle } => {
                if let Some((id, ..)) = self.waits.get_mut(&handle).and_then(|w| w.write.take()) {
                    self.close(handle);
                    self.done.push((id, Reply::Cancelled));
                }
                None
            }
            Op::Close { handle } => {
                self.close(handle);
                Some(Reply::Done)
            }
            Op::ShutdownWrite { handle } => {
                match self.handles.get(&handle) {
                    Some(Handle::Tcp(s)) => { let _ = s.shutdown(Shutdown::Write); }
                    Some(Handle::Unix(fd)) => { unsafe { libc::shutdown(fd.as_raw_fd(), libc::SHUT_WR); } }
                    _ => {}
                }
                Some(Reply::Done)
            }
            Op::Resolve { host } => {
                self.resolver.resolve(id, host)
            }
            Op::Connect { address, port } => self.connect(id, &address, port),
            Op::ConnectUnix { path, dgram } => Some(match connect_unix(&path, dgram) {
                Ok(fd) => Reply::Handle(self.add(Handle::Unix(fd))),
                Err(e) => Reply::Error(e),
            }),
            Op::Listen { host, port, backlog } => Some(match net::listen_tcp(host.as_deref(), port, backlog) {
                Ok(l) => Reply::Handle(self.add(Handle::Listener(l))),
                Err(e) => Reply::Error(e),
            }),
            Op::Accept { handle } => self.accept(id, handle),
            Op::Udp { host, port, broadcast } => Some(match net::bind_udp(host.as_deref(), port, broadcast) {
                Ok(u) => Reply::Handle(self.add(Handle::Udp(u))),
                Err(e) => Reply::Error(e),
            }),
            Op::SendTo { handle, host, port, bytes } => Some(self.sendto(handle, &host, port, &bytes)),
            Op::RecvFrom { handle } => self.recvfrom(id, handle),
            Op::SocketAddr { handle, peer } => Some(self.socket_addr(handle, peer)),
            Op::Tty { handle, op } => {
                let fd = match handle {
                    0..=2 => Some(handle as RawFd),
                    h => match self.handles.get(&h) {
                        Some(Handle::File(f)) => Some(f.as_raw_fd()),
                        Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) | Some(Handle::Shared(fd)) => Some(fd.as_raw_fd()),
                        _ => None,
                    },
                };
                Some(match fd {
                    Some(fd) => crate::tty::execute(fd, &op),
                    None => Reply::Bool(false),
                })
            }
            Op::Launch { cwd, argv, env, reset_env, stdin, stdout, stderr, join_err } => {
                Some(self.launch(cwd, argv, env, reset_env, stdin, stdout, stderr, join_err))
            }
            Op::Wait { process } => {
                if self.procs.get(&process).is_some_and(|p| !p.watched) {
                    self.reap(process); // it may have ended before it could be watched
                }
                let Some(p) = self.procs.get_mut(&process) else { return Some(Reply::Error("No child processes".into())) };
                match p.exit {
                    Some(code) => {
                        self.procs.remove(&process);
                        Some(Reply::Exit(code))
                    }
                    None => {
                        p.waiters.push(id);
                        None
                    }
                }
            }
            op => Some(execute_path(&op)),
        }
    }

    /// have a thread do work, which may take for ever; it does not keep tl from exiting
    fn in_thread(&self, work: impl FnOnce() -> Event + Send + 'static) -> Option<Reply> {
        let (threads, waker) = (self.threads.clone(), self.waker.clone());
        let started = std::thread::Builder::new().spawn(move || {
            let event = work();
            threads.lock().unwrap().push(event);
            let _ = waker.wake();
        });
        started.err().map(|e| Reply::Error(reason(&e)))
    }

    fn open(&mut self, id: u64, path: String, flags: i64) -> Option<Reply> {
        match special(&path) {
            Special::No => {}
            Special::Fifo => return self.in_thread(move || Event::Opened(id, open_fifo(&path, flags))),
            Special::Device => {
                return Some(match open(&path, flags, libc::O_NONBLOCK) {
                    Ok(f) => Reply::Handle(self.add(Handle::special(f))),
                    Err(e) => Reply::Error(reason(&e)),
                })
            }
        }
        Some(match open(&path, flags, 0) {
            Ok(f) => Reply::Handle(self.add(Handle::File(f))),
            Err(e) => Reply::Error(reason(&e)),
        })
    }

    fn connect(&mut self, id: u64, address: &str, port: u16) -> Option<Reply> {
        let s = match net::connect_tcp(address, port) {
            Ok(s) => s,
            Err(e) => return Some(Reply::Error(e)),
        };
        if let Ok(Some(e)) = s.take_error() {
            return Some(Reply::Error(reason(&e)));
        }
        if s.peer_addr().is_ok() {
            return Some(Reply::Handle(self.add(Handle::Tcp(s))));
        }
        let handle = self.add(Handle::Tcp(s));
        self.waits.entry(handle).or_default().connect = Some(id);
        self.register_handle(handle);
        None
    }

    fn accept(&mut self, id: u64, handle: u64) -> Option<Reply> {
        let Some(Handle::Listener(l)) = self.handles.get(&handle) else {
            return Some(Reply::Error("Bad file descriptor".into()));
        };
        loop {
            match l.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nodelay(true);
                    return Some(Reply::Handle(self.add(Handle::Tcp(stream))));
                }
                // (aborted: the other side was gone before it was accepted)
                Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::ConnectionAborted) => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    self.waits.entry(handle).or_default().read = Some(id);
                    self.register_handle(handle);
                    return None;
                }
                Err(e) => return Some(Reply::Error(reason(&e))),
            }
        }
    }

    fn sendto(&self, handle: u64, host: &str, port: u16, bytes: &[u8]) -> Reply {
        let Some(Handle::Udp(sock)) = self.handles.get(&handle) else {
            return Reply::Error("Bad file descriptor".into());
        };
        let local = match sock.local_addr() {
            Ok(a) => a,
            Err(e) => return Reply::Error(reason(&e)),
        };
        let target = match net::resolve_udp_target(local, host, port) {
            Ok(a) => a,
            Err(e) => return Reply::Error(e),
        };
        match sock.send_to(bytes, target) {
            Ok(_) => Reply::Done,
            Err(e) => Reply::Error(reason(&e)),
        }
    }

    fn recvfrom(&mut self, id: u64, handle: u64) -> Option<Reply> {
        let Some(Handle::Udp(sock)) = self.handles.get(&handle) else {
            return Some(Reply::Error("Bad file descriptor".into()));
        };
        loop {
            match sock.recv_from(&mut self.buffer) {
                Ok((n, peer)) => {
                    let bytes = self.buffer[..n].to_vec();
                    return Some(Reply::Datagram { bytes, ip: peer.ip().to_string(), port: peer.port() });
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    self.waits.entry(handle).or_default().read = Some(id);
                    self.register_handle(handle);
                    return None;
                }
                Err(e) => return Some(Reply::Error(reason(&e))),
            }
        }
    }

    fn socket_addr(&self, handle: u64, peer: bool) -> Reply {
        match self.handles.get(&handle) {
            Some(Handle::Tcp(s)) => net::addr_reply(if peer { s.peer_addr() } else { s.local_addr() }),
            Some(Handle::Listener(l)) => {
                if peer {
                    Reply::Error("Socket is not connected".into())
                } else {
                    net::addr_reply(l.local_addr())
                }
            }
            Some(Handle::Udp(u)) => net::addr_reply(if peer { u.peer_addr() } else { u.local_addr() }),
            _ => Reply::Error("Socket operation on non-socket".into()),
        }
    }

    fn read(&mut self, id: u64, handle: u64) -> Option<Reply> {
        let reply = match self.handles.get(&handle) {
            None => Some(Reply::Error("Bad file descriptor".into())),
            Some(Handle::Listener(_) | Handle::Udp(_)) => Some(Reply::Error("Operation not supported on socket".into())),
            Some(_) => self.read_now(handle),
        };
        if reply.is_none() {
            self.waits.entry(handle).or_default().read = Some(id);
            self.register_handle(handle);
        }
        reply
    }

    /// read what there is of a handle now; None when that is nothing yet
    fn read_now(&mut self, handle: u64) -> Option<Reply> {
        let buf = &mut self.buffer[..];
        let res = match self.handles.get_mut(&handle) {
            Some(Handle::Stdin) if !ready(0, libc::POLLIN) => return None,
            Some(Handle::Stdin) => read_fd(0, buf),
            Some(Handle::Shared(fd)) if !ready(fd.as_raw_fd(), libc::POLLIN) => return None,
            Some(Handle::Pipe(fd) | Handle::Unix(fd) | Handle::Shared(fd)) => read_fd(fd.as_raw_fd(), buf),
            Some(Handle::Tcp(s)) => read_fd(s.as_raw_fd(), buf),
            Some(Handle::File(f)) => read_fd(f.as_raw_fd(), buf),
            Some(Handle::Text(t)) => return Some(Reply::Bytes(std::mem::take(t))),
            Some(Handle::Null | Handle::Listener(_) | Handle::Udp(_)) | None => return Some(Reply::Bytes(vec![])),
        };
        match res {
            Ok(n) => Some(Reply::Bytes(self.buffer[..n].to_vec())),
            Err(e) if e.kind() == ErrorKind::WouldBlock => None,
            Err(e) => Some(Reply::Error(reason(&e))),
        }
    }

    fn write(&mut self, id: u64, handle: u64, bytes: Vec<u8>) -> Option<Reply> {
        match self.handles.get_mut(&handle) {
            None if handle == 1 => Some(done(write_std(1, &bytes))),
            None if handle == 2 => Some(done(write_std(2, &bytes))),
            Some(Handle::Stdin) => Some(done(write_all_fd(0, &bytes))),
            None | Some(Handle::Listener(_)) | Some(Handle::Udp(_)) => Some(Reply::Error("Bad file descriptor".into())),
            Some(Handle::Null) | Some(Handle::Text(_)) => Some(Reply::Done),
            Some(Handle::File(f)) => Some(done(f.write_all(&bytes))),
            Some(Handle::Tcp(_) | Handle::Pipe(_) | Handle::Unix(_) | Handle::Shared(_)) => {
                let reply = self.write_now(id, handle, bytes, 0);
                if reply.is_none() {
                    self.register_handle(handle);
                }
                reply
            }
        }
    }

    /// write what a handle takes now of bytes from at on; None when it has to wait to write the rest
    fn write_now(&mut self, id: u64, handle: u64, bytes: Vec<u8>, at: usize) -> Option<Reply> {
        let Some(h) = self.handles.get(&handle) else { return Some(Reply::Error("Bad file descriptor".into())) };
        let Some(fd) = h.fd() else { return Some(Reply::Error("Bad file descriptor".into())) };
        let written = match h {
            Handle::Shared(_) => write_ready(fd, &bytes[at..]),
            _ => write_some(fd, &bytes[at..]),
        };
        match written {
            Err(e) => Some(Reply::Error(reason(&e))),
            Ok(n) if at + n == bytes.len() => Some(Reply::Done),
            Ok(n) => {
                self.waits.entry(handle).or_default().write = Some((id, bytes, at + n));
                None
            }
        }
    }

    fn close(&mut self, handle: u64) {
        let is_non_byte = matches!(self.handles.get(&handle), Some(Handle::Listener(_) | Handle::Udp(_)));
        if let Some(w) = self.waits.remove(&handle) {
            if let (Some(_), Some(fd)) = (w.registered, self.handles.get(&handle).and_then(Handle::fd)) {
                let _ = self.poll.registry().deregister(&mut SourceFd(&fd));
            }
            if let Some(r) = w.read {
                self.done.push((r, if is_non_byte { Reply::Done } else { Reply::Bytes(vec![]) }));
            }
            if let Some((w, ..)) = w.write {
                self.done.push((w, Reply::Error("Bad file descriptor".into())));
            }
        }
        if handle != 0 {
            self.handles.remove(&handle);
        }
    }

    /// register or update handle for what its waiting commands need, clearing WRITABLE once done
    fn register_handle(&mut self, handle: u64) {
        let Some(w) = self.waits.get_mut(&handle) else { return };
        let need_write = w.write.is_some() || w.connect.is_some();
        let need_read = (w.read.is_some() && !w.watched) || w.registered.is_some_and(|i| i.is_readable());
        let interest = match (need_read, need_write) {
            (true, true) => Some(Interest::READABLE | Interest::WRITABLE),
            (true, false) => Some(Interest::READABLE),
            (false, true) => Some(Interest::WRITABLE),
            (false, false) => None,
        };
        if interest == w.registered {
            return;
        }
        let Some(fd) = self.handles.get(&handle).and_then(Handle::fd) else { return };
        let Some(interest) = interest else {
            let _ = self.poll.registry().deregister(&mut SourceFd(&fd));
            w.registered = None;
            return;
        };
        let token = Token(handle as usize);
        let res = match w.registered {
            Some(_) => self.poll.registry().reregister(&mut SourceFd(&fd), token, interest),
            None => self.poll.registry().register(&mut SourceFd(&fd), token, interest),
        };
        if res.is_ok() {
            w.registered = Some(interest);
            return;
        }
        // not something to wait for: ready (epoll refuses regular files), or a terminal kqueue refuses
        if w.registered.take().is_some() {
            let _ = self.poll.registry().deregister(&mut SourceFd(&fd));
        }
        if let Some((id, bytes, at)) = w.write.take() {
            self.done.push((id, done(write_all_fd(fd, &bytes[at..]))));
        }
        self.watch_in_thread(handle, fd);
    }

    /// a read of handle waits: read, or have a thread tell when that can be done
    fn watch_in_thread(&mut self, handle: u64, fd: RawFd) {
        let Some(id) = self.waits.get_mut(&handle).filter(|w| !w.watched).and_then(|w| w.read.take()) else { return };
        if let Some(reply) = self.read_now(handle) {
            self.done.push((id, reply));
            return;
        }
        // SAFETY: fd is open; a copy of it, as it may be closed before the thread is done
        let copy = match unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) }.try_clone_to_owned() {
            Ok(copy) => copy,
            Err(e) => return self.done.push((id, Reply::Error(reason(&e)))),
        };
        let (cancel_r, cancel_w) = match cancel_pipe() {
            Ok(pair) => pair,
            Err(e) => return self.done.push((id, Reply::Error(reason(&e)))),
        };
        let failed = self.in_thread(move || {
            let _ = readable_or_cancel(copy.as_raw_fd(), cancel_r.as_raw_fd());
            drop(copy);
            drop(cancel_r);
            Event::Readable(handle)
        });
        if let Some(error) = failed {
            return self.done.push((id, error));
        }
        let w = self.waits.entry(handle).or_default();
        w.read = Some(id);
        w.watched = true;
        w.cancel = Some(cancel_w);
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(
        &mut self,
        cwd: String,
        argv: Vec<String>,
        env: Vec<(String, String)>,
        reset_env: bool,
        want_in: bool,
        want_out: bool,
        want_err: bool,
        join_err: bool,
    ) -> Reply {
        let Some(program) = argv.first() else { return Reply::Error("no command to run".into()) };
        let mut cmd = Command::new(program);
        cmd.args(&argv[1..]).current_dir(&cwd);
        if reset_env {
            cmd.env_clear();
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.stdin(if want_in { Stdio::piped() } else { Stdio::null() });
        // stdout, and stderr joined to it: one pipe written by both
        let mut joined = None;
        if join_err {
            let (r, w) = match std::io::pipe() {
                Ok(p) => p,
                Err(e) => return Reply::Error(reason(&e)),
            };
            let w2 = match w.try_clone() {
                Ok(w2) => w2,
                Err(e) => return Reply::Error(reason(&e)),
            };
            if want_out {
                cmd.stdout(w).stderr(w2);
                joined = Some(OwnedFd::from(r));
            } else {
                cmd.stdout(Stdio::null()).stderr(Stdio::null());
            }
        } else {
            cmd.stdout(if want_out { Stdio::piped() } else { Stdio::null() });
            cmd.stderr(if want_err { Stdio::piped() } else { Stdio::null() });
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            // a process that could not start ends with 255, having written why where its stderr goes
            Err(e) => {
                drop(cmd);
                let why = format!("execvp failed: {}\n", reason(&e)).into_bytes();
                let mut text = |wanted: bool| self.add(if wanted { Handle::Text(why.clone()) } else { Handle::Null });
                let stdin = text(false);
                let stdout = text(join_err && want_out);
                let stderr = text(!join_err && want_err);
                self.next += 1;
                let process = self.next;
                self.procs.insert(process, Proc { child: None, exit: Some(255), waiters: vec![], watched: true, pidfd: None });
                return Reply::Launched { process, pid: 0, stdin, stdout, stderr };
            }
        };
        drop(cmd); // closes our copies of the write ends of a joined pipe
        let pid = child.id() as i64;
        let stdin = child.stdin.take().map(OwnedFd::from);
        let stdout = child.stdout.take().map(OwnedFd::from).or(joined);
        let stderr = child.stderr.take().map(OwnedFd::from);
        let mut pipe = |fd: Option<OwnedFd>| match fd {
            Some(fd) => {
                nonblock(fd.as_raw_fd());
                self.add(Handle::Pipe(fd))
            }
            None => self.add(Handle::Null),
        };
        let (stdin, stdout, stderr) = (pipe(stdin), pipe(stdout), pipe(stderr));
        self.next += 1;
        let process = self.next;
        let mut proc = Proc { child: Some(child), exit: None, waiters: vec![], watched: false, pidfd: None };
        self.watch(process, &mut proc);
        self.procs.insert(process, proc);
        Reply::Launched { process, pid, stdin, stdout, stderr }
    }

    /// have the end of a process come as an event, where the platform can
    fn watch(&mut self, process: u64, proc: &mut Proc) {
        let Some(child) = &proc.child else { return };
        let pid = child.id() as libc::pid_t;
        if let Some(kq) = &self.kqueue {
            proc.watched = kqueue_watch(kq.as_raw_fd(), pid, process);
            return;
        }
        if let Some(fd) = pidfd_open(pid) {
            let token = Token(PROC_TOKEN | process as usize);
            if self.poll.registry().register(&mut SourceFd(&fd.as_raw_fd()), token, Interest::READABLE).is_ok() {
                proc.watched = true;
                proc.pidfd = Some(fd);
            }
        }
    }

    /// a process may have ended: reply to who waits for it
    fn reap(&mut self, process: u64) {
        let Some(p) = self.procs.get_mut(&process) else { return };
        if p.exit.is_some() {
            return;
        }
        let Some(child) = p.child.as_mut() else { return };
        let code = match child.try_wait() {
            Ok(Some(status)) => {
                use std::os::unix::process::ExitStatusExt;
                status.code().map(|c| c as i64).or(status.signal().map(|s| 128 + s as i64)).unwrap_or(-1)
            }
            // its event can come just before it can be waited for (macOS), and comes once: ask it again
            // every PROC_POLL
            Ok(None) => {
                p.watched = false;
                return;
            }
            Err(_) => -1,
        };
        p.exit = Some(code);
        if let Some(fd) = p.pidfd.take() {
            let _ = self.poll.registry().deregister(&mut SourceFd(&fd.as_raw_fd()));
        }
        if !p.waiters.is_empty() {
            for w in p.waiters.drain(..) {
                self.done.push((w, Reply::Exit(code)));
            }
            self.procs.remove(&process);
        }
    }

    /// wait for events, at most timeout (None: until there is one); the replies of the commands
    /// that waited for them
    pub fn wait(&mut self, timeout: Option<Duration>) -> Vec<(u64, Reply)> {
        self.drain_threads();
        if self.done.is_empty() {
            let mut timeout = timeout;
            let unwatched = self.procs.values().any(|p| p.exit.is_none() && !p.watched && !p.waiters.is_empty());
            if unwatched {
                timeout = Some(timeout.map_or(PROC_POLL, |t| t.min(PROC_POLL)));
            }
            match self.poll.poll(&mut self.events, timeout) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => panic!("event loop: {}", e),
            }
            let tokens: Vec<(usize, bool, bool)> = self
                .events
                .iter()
                .map(|e| (e.token().0, e.is_readable() || e.is_read_closed() || e.is_error(), e.is_writable() || e.is_write_closed() || e.is_error()))
                .collect();
            for (token, readable, writable) in tokens {
                if token == WAKER_TOKEN {
                    self.drain_threads();
                } else if token == KQUEUE_TOKEN {
                    let kq = self.kqueue.as_ref().map(|k| k.as_raw_fd()).unwrap();
                    for process in kqueue_exits(kq) {
                        self.reap(process);
                    }
                } else if token & PROC_TOKEN != 0 {
                    self.reap((token & !PROC_TOKEN) as u64);
                } else {
                    self.handle_ready(token as u64, readable, writable);
                }
            }
            self.drain_threads();
            if unwatched {
                let ps: Vec<u64> = self
                    .procs
                    .iter()
                    .filter(|(_, p)| p.exit.is_none() && !p.watched && !p.waiters.is_empty())
                    .map(|(&k, _)| k)
                    .collect();
                for p in ps {
                    self.reap(p);
                }
            }
        }
        std::mem::take(&mut self.done)
    }

    /// what the threads did since
    fn drain_threads(&mut self) {
        let events = std::mem::take(&mut *self.threads.lock().unwrap());
        for event in events {
            match event {
                Event::Reply(id, reply) => self.done.push((id, reply)),
                Event::Opened(id, Ok(f)) => {
                    let handle = self.add(Handle::special(f));
                    self.done.push((id, Reply::Handle(handle)));
                }
                Event::Opened(id, Err(e)) => self.done.push((id, Reply::Error(reason(&e)))),
                Event::Readable(handle) => {
                    if let Some(w) = self.waits.get_mut(&handle) {
                        w.watched = false;
                        w.cancel = None;
                        self.handle_ready(handle, true, false);
                    }
                }
            }
        }
    }

    fn handle_ready(&mut self, handle: u64, readable: bool, writable: bool) {
        let Some(w) = self.waits.get_mut(&handle) else { return };
        if writable || readable {
            if let Some(id) = w.connect.take() {
                let outcome = match self.handles.get(&handle) {
                    Some(Handle::Tcp(s)) => match s.take_error() {
                        Ok(Some(e)) => Err(reason(&e)),
                        Err(e) => Err(reason(&e)),
                        Ok(None) => match s.peer_addr() {
                            Ok(_) => Ok(true),
                            Err(e) if net::is_pending_connect(&e) => Ok(false),
                            Err(e) => Err(reason(&e)),
                        },
                    },
                    _ => Err("Bad file descriptor".into()),
                };
                match outcome {
                    Ok(true) => {
                        self.register_handle(handle);
                        self.done.push((id, Reply::Handle(handle)));
                    }
                    Ok(false) => {
                        self.waits.get_mut(&handle).unwrap().connect = Some(id);
                        self.register_handle(handle);
                    }
                    Err(e) => {
                        self.close(handle);
                        self.done.push((id, Reply::Error(e)));
                    }
                }
                return;
            }
        }
        let read = if readable { w.read.take() } else { None };
        let write = if writable { w.write.take() } else { None };
        if let Some((id, bytes, at)) = write {
            if let Some(reply) = self.write_now(id, handle, bytes, at) {
                self.register_handle(handle);
                self.done.push((id, reply));
            } else if self.waits.get(&handle).and_then(|w| w.write.as_ref()).is_some_and(|w| w.2 > at) {
                self.done.push((id, Reply::Wrote));
            }
        }
        if let Some(id) = read {
            match self.handles.get(&handle) {
                Some(Handle::Listener(_)) => {
                    if let Some(reply) = self.accept(id, handle) {
                        self.done.push((id, reply));
                    }
                }
                Some(Handle::Udp(_)) => {
                    if let Some(reply) = self.recvfrom(id, handle) {
                        self.done.push((id, reply));
                    }
                }
                _ => match self.read_now(handle) {
                    Some(reply) => self.done.push((id, reply)),
                    None => self.waits.get_mut(&handle).unwrap().read = Some(id),
                },
            }
        }
        self.register_handle(handle);
    }
}

fn connect_unix(path: &str, dgram: bool) -> Result<OwnedFd, String> {
    let mut sa: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    sa.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let bytes = path.as_bytes();
    if bytes.len() >= sa.sun_path.len() {
        return Err(format!("unix path too long, max={}", sa.sun_path.len()));
    }
    for (i, &b) in bytes.iter().enumerate() {
        sa.sun_path[i] = b as libc::c_char;
    }
    let kind = if dgram { libc::SOCK_DGRAM } else { libc::SOCK_STREAM };
    let fd = crate::net::socket(libc::AF_UNIX, kind, 0);
    if fd < 0 {
        return Err(format!("failed: {}", reason(&std::io::Error::last_os_error())));
    }
    nonblock(fd);
    let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    let r = unsafe { libc::connect(fd, &sa as *const _ as *const libc::sockaddr, len) };
    if r < 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::EINPROGRESS) {
            unsafe { libc::close(fd) };
            return Err(format!("connect failed: {}", reason(&e)));
        }
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// files that can block
enum Special {
    No,
    Fifo,
    Device,
}

fn special(path: &str) -> Special {
    use std::os::unix::fs::FileTypeExt;
    match std::fs::metadata(path).map(|m| m.file_type()) {
        Ok(t) if t.is_fifo() => Special::Fifo,
        Ok(t) if t.is_char_device() || t.is_socket() => Special::Device,
        _ => Special::No,
    }
}

/// open a fifo, which takes until its other end is open; non blocking, unless it is a copy of a descriptor
fn open_fifo(path: &str, flags: i64) -> std::io::Result<File> {
    let f = open(path, flags, 0)?;
    // the first one keeps the other end from seeing nobody meanwhile
    Ok(open(path, flags, libc::O_NONBLOCK).unwrap_or(f))
}

fn open(path: &str, flags: i64, more: libc::c_int) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut o = std::fs::OpenOptions::new();
    o.custom_flags(more);
    match flags & open_flags::ACCMODE {
        open_flags::WRONLY => o.write(true),
        open_flags::RDWR => o.read(true).write(true),
        _ => o.read(true),
    };
    o.append(flags & open_flags::APPEND != 0).truncate(flags & open_flags::TRUNC != 0);
    if flags & open_flags::CREAT != 0 {
        if flags & open_flags::EXCL != 0 {
            o.create_new(true);
        } else {
            o.create(true);
        }
    }
    o.open(path)
}

fn done(r: std::io::Result<()>) -> Reply {
    match r {
        Ok(()) => Reply::Done,
        Err(e) => Reply::Error(reason(&e)),
    }
}

/// read what there is now of fd (std's stdin would buffer, which poll cannot see)
fn read_fd(fd: RawFd, buf: &mut [u8]) -> std::io::Result<usize> {
    loop {
        // SAFETY: a valid buffer of that size
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// whether fd is ready for events (POLLIN, POLLOUT) now
fn ready(fd: RawFd, events: libc::c_short) -> bool {
    let mut p = libc::pollfd { fd, events, revents: 0 };
    // SAFETY: one pollfd, no waiting
    let n = unsafe { libc::poll(&mut p, 1, 0) };
    if n > 0 && p.revents & libc::POLLNVAL != 0 && events == libc::POLLIN {
        return readable(fd, false); // macOS: poll does not do devices
    }
    n > 0
}

/// whether fd can be read; uses poll(2) (no FD_SETSIZE limit) and falls back to select(2) on macOS
/// devices where poll(2) returns POLLNVAL
fn readable(fd: RawFd, wait: bool) -> bool {
    if fd < 0 {
        return true;
    }
    let timeout = if wait { -1 } else { 0 };
    loop {
        let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let n = unsafe { libc::poll(&mut p, 1, timeout) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return true;
        }
        if n > 0 && p.revents & libc::POLLNVAL != 0 {
            return readable_select(fd, None, wait);
        }
        return n > 0;
    }
}

/// wait until fd is readable or cancel_fd becomes readable/closed (returns true if fd is ready)
fn readable_or_cancel(fd: RawFd, cancel_fd: RawFd) -> bool {
    if fd < 0 {
        return true;
    }
    loop {
        let mut pfds = [
            libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: cancel_fd, events: libc::POLLIN, revents: 0 },
        ];
        let n = unsafe { libc::poll(pfds.as_mut_ptr(), 2, -1) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return false;
        }
        if pfds[1].revents != 0 {
            return false;
        }
        if pfds[0].revents & libc::POLLNVAL != 0 {
            return readable_select(fd, Some(cancel_fd), true);
        }
        if pfds[0].revents != 0 {
            return true;
        }
    }
}

fn readable_select(fd: RawFd, cancel_fd: Option<RawFd>, wait: bool) -> bool {
    let max_fd = cancel_fd.map_or(fd, |c| fd.max(c));
    if fd < 0 || max_fd as usize >= libc::FD_SETSIZE {
        return true;
    }
    loop {
        let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
        let timeout = if wait { std::ptr::null_mut() } else { &mut now as *mut _ };
        // SAFETY: all fds are >= 0 and < FD_SETSIZE
        let (n, ready_fd) = unsafe {
            let mut set: libc::fd_set = std::mem::zeroed();
            libc::FD_SET(fd, &mut set);
            if let Some(c) = cancel_fd {
                libc::FD_SET(c, &mut set);
            }
            let n = libc::select(max_fd + 1, &mut set, std::ptr::null_mut(), std::ptr::null_mut(), timeout);
            let cancelled = cancel_fd.is_some_and(|c| n > 0 && libc::FD_ISSET(c, &set));
            (n, n > 0 && !cancelled && libc::FD_ISSET(fd, &set))
        };
        if n >= 0 || std::io::Error::last_os_error().kind() != ErrorKind::Interrupted {
            return ready_fd;
        }
    }
}

fn cancel_pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    use std::os::fd::FromRawFd;
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    for &fd in &fds {
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// write to a non blocking fd what it takes now
fn write_some(fd: RawFd, bytes: &[u8]) -> std::io::Result<usize> {
    let mut at = 0;
    while at < bytes.len() {
        // SAFETY: a valid buffer of that size
        let n = unsafe { libc::write(fd, bytes[at..].as_ptr() as *const libc::c_void, bytes.len() - at) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            match e.kind() {
                ErrorKind::Interrupted => continue,
                ErrorKind::WouldBlock => return Ok(at),
                _ => return Err(e),
            }
        }
        at += n as usize;
    }
    Ok(at)
}

/// write to a blocking fd what it takes now: that is ready takes at least PIPE_BUF bytes
fn write_ready(fd: RawFd, bytes: &[u8]) -> std::io::Result<usize> {
    let mut at = 0;
    while at < bytes.len() && ready(fd, libc::POLLOUT) {
        let n = write_some(fd, &bytes[at..bytes.len().min(at + libc::PIPE_BUF)])?;
        if n == 0 {
            break;
        }
        at += n;
    }
    Ok(at)
}

/// write all to stdout or stderr, also when another program made it non blocking
pub fn write_std(fd: RawFd, bytes: &[u8]) -> std::io::Result<()> {
    if fd == 1 {
        std::io::stdout().flush()?;
    }
    write_all_fd(fd, bytes)
}

fn write_all_fd(fd: RawFd, bytes: &[u8]) -> std::io::Result<()> {
    let mut at = 0;
    while at < bytes.len() {
        at += write_some(fd, &bytes[at..])?;
        if at < bytes.len() {
            ready_wait(fd, libc::POLLOUT);
        }
    }
    Ok(())
}

fn ready_wait(fd: RawFd, events: libc::c_short) {
    let mut p = libc::pollfd { fd, events, revents: 0 };
    // SAFETY: one pollfd
    unsafe { libc::poll(&mut p, 1, -1) };
}

fn nonblock(fd: RawFd) {
    // SAFETY: fcntl on an fd we own
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
}

// ---- process exits: kqueue (macOS and the BSDs) ----

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
fn proc_kqueue(poll: &Poll) -> Option<OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: a new kqueue, owned from here on
    let kq = unsafe { libc::kqueue() };
    if kq < 0 {
        return None;
    }
    let kq = unsafe { OwnedFd::from_raw_fd(kq) };
    poll.registry().register(&mut SourceFd(&kq.as_raw_fd()), Token(KQUEUE_TOKEN), Interest::READABLE).ok()?;
    Some(kq)
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
fn kqueue_watch(kq: RawFd, pid: libc::pid_t, process: u64) -> bool {
    // SAFETY: a zeroed kevent is valid; one change, no events asked for
    unsafe {
        let mut ev: libc::kevent = std::mem::zeroed();
        ev.ident = pid as _;
        ev.filter = libc::EVFILT_PROC;
        ev.flags = libc::EV_ADD | libc::EV_ONESHOT;
        ev.fflags = libc::NOTE_EXIT;
        ev.udata = process as _;
        let r = libc::kevent(kq, &ev, 1, std::ptr::null_mut(), 0, std::ptr::null());
        // ESRCH: it ended already; not watched, so the loop asks it
        r == 0
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
fn kqueue_exits(kq: RawFd) -> Vec<u64> {
    let mut out = vec![];
    loop {
        // SAFETY: room for 16 events, no waiting
        let mut evs: [libc::kevent; 16] = unsafe { std::mem::zeroed() };
        let zero = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        let n = unsafe { libc::kevent(kq, std::ptr::null(), 0, evs.as_mut_ptr(), 16, &zero) };
        if n <= 0 {
            return out;
        }
        for ev in &evs[..n as usize] {
            out.push(ev.udata as u64);
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly")))]
fn proc_kqueue(_poll: &Poll) -> Option<OwnedFd> {
    None
}
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly")))]
fn kqueue_watch(_kq: RawFd, _pid: libc::pid_t, _process: u64) -> bool {
    false
}
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly")))]
fn kqueue_exits(_kq: RawFd) -> Vec<u64> {
    vec![]
}

// ---- process exits: pidfd (Linux 5.3 and later) ----

#[cfg(any(target_os = "linux", target_os = "android"))]
fn pidfd_open(pid: libc::pid_t) -> Option<OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: pidfd_open gives a new fd, or -1
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return None;
    }
    Some(unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn pidfd_open(_pid: libc::pid_t) -> Option<OwnedFd> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;

    fn make_pipe() -> (OwnedFd, OwnedFd) {
        let mut fds = [0 as libc::c_int; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
    }

    fn pipe_write_end_sees_closed_reader(w: RawFd) -> bool {
        let mut pfd = libc::pollfd { fd: w, events: libc::POLLOUT, revents: 0 };
        let _ = unsafe { libc::poll(&mut pfd, 1, 50) };
        (pfd.revents & (libc::POLLERR | libc::POLLHUP)) != 0
    }

    #[test]
    fn watch_in_thread_does_not_leak_dup_fd_on_close() {
        let mut p = Platform::new();
        let (r, w) = make_pipe();
        nonblock(r.as_raw_fd());
        let handle = p.add(Handle::Pipe(r));
        let fd = p.handles.get(&handle).unwrap().fd().unwrap();
        p.waits.entry(handle).or_default().read = Some(1);
        p.watch_in_thread(handle, fd);
        assert!(p.waits.get(&handle).is_some_and(|w| w.watched));

        // closing the handle must close the underlying pipe read end, not leave a dup'd fd in a thread
        let _ = p.execute(2, Op::Close { handle });
        std::thread::sleep(Duration::from_millis(20));
        let closed = pipe_write_end_sees_closed_reader(w.as_raw_fd());
        // unblock the leaked thread (if any) before asserting so the test process exits cleanly
        if !closed {
            let b = [0u8; 1];
            let _ = unsafe { libc::write(w.as_raw_fd(), b.as_ptr() as *const libc::c_void, 1) };
        }
        assert!(closed, "watch_in_thread leaked a dup'd fd keeping the pipe open after Op::Close");
    }

    #[test]
    fn readable_handles_fd_above_fd_setsize() {
        // macOS defaults RLIMIT_NOFILE soft limit to 256; raise it if hard limit allows
        let mut rl = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut rl) } == 0 {
            let need = (libc::FD_SETSIZE as libc::rlim_t) + 64;
            if rl.rlim_cur < need && rl.rlim_max >= need {
                rl.rlim_cur = need;
                let _ = unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &rl) };
            }
        }
        let (r, _w) = make_pipe();
        // dup the empty pipe's read end to an fd >= FD_SETSIZE (1024)
        let high = unsafe { libc::fcntl(r.as_raw_fd(), libc::F_DUPFD_CLOEXEC, libc::FD_SETSIZE as libc::c_int) };
        assert!(high >= libc::FD_SETSIZE as libc::c_int, "could not dup fd >= FD_SETSIZE (errno={})", std::io::Error::last_os_error());
        let high_fd = unsafe { OwnedFd::from_raw_fd(high) };
        assert!(
            !readable(high_fd.as_raw_fd(), false),
            "readable() returned true for an empty pipe with fd={} >= FD_SETSIZE ({})",
            high_fd.as_raw_fd(),
            libc::FD_SETSIZE
        );
    }

    #[test]
    fn unwatched_process_does_not_infect_watched_processes() {
        let mut p = Platform::new();
        let launch_sleep = |p: &mut Platform| {
            let Reply::Launched { process, .. } = p.launch(
                "/tmp".into(),
                vec!["sleep".into(), "10".into()],
                vec![],
                false,
                false,
                false,
                false,
                false,
            ) else {
                panic!("launch failed");
            };
            process
        };
        let p1 = launch_sleep(&mut p);
        let p2 = launch_sleep(&mut p);
        let p2_was_watched = p.procs.get(&p2).unwrap().watched;
        if !p2_was_watched {
            // platform has neither kqueue nor pidfd
            for id in [p1, p2] {
                if let Some(child) = p.procs.get_mut(&id).and_then(|pr| pr.child.as_mut()) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            return;
        }
        // simulate p1 becoming unwatched with a waiter
        {
            let pr1 = p.procs.get_mut(&p1).unwrap();
            pr1.watched = false;
            pr1.waiters.push(99);
        }
        let _ = p.wait(Some(Duration::from_millis(5)));
        let p2_still_watched = p.procs.get(&p2).unwrap().watched;
        for id in [p1, p2] {
            if let Some(child) = p.procs.get_mut(&id).and_then(|pr| pr.child.as_mut()) {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        assert!(p2_still_watched, "one unwatched process cleared watched=false on unrelated process p2");
    }

    #[test]
    fn writable_interest_is_cleared_after_write_completes() {
        let mut p = Platform::new();
        let (r, w) = make_pipe();
        nonblock(r.as_raw_fd());
        nonblock(w.as_raw_fd());
        let wh = p.add(Handle::Pipe(w));
        // write more than the OS pipe buffer so Op::Write parks with Interest::WRITABLE
        let payload = vec![b'x'; 256 * 1024];
        assert!(p.execute(1, Op::Write { handle: wh, bytes: payload }).is_none());
        assert!(p.waits.get(&wh).and_then(|w| w.registered).is_some_and(|i| i.is_writable()));

        // drain the read end until the write finishes
        let mut buf = [0u8; 16384];
        let mut done = false;
        let mut parts = 0;
        for _ in 0..50 {
            while unsafe { libc::read(r.as_raw_fd(), buf.as_mut_ptr() as *mut libc::c_void, buf.len()) } > 0 {}
            for (id, reply) in p.wait(Some(Duration::from_millis(10))) {
                assert_eq!(id, 1);
                match reply {
                    Reply::Wrote => parts += 1,
                    _ => done = true,
                }
            }
            if done {
                break;
            }
        }
        assert!(done, "write did not complete");
        assert!(parts > 0, "nothing told that the write went on");
        let still_writable = p.waits.get(&wh).and_then(|w| w.registered).is_some_and(|i| i.is_writable());
        assert!(!still_writable, "Interest::WRITABLE remained registered after write completed");
    }
}
