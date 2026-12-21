// The posix platform of the native host: does the commands of host.rs event driven.
//
// A command either completes at once (the file system: regular files are always ready, as for the
// C VM), or waits for an event: a read of a pipe or tty until there is something to read, a write
// to a pipe until all is written, a Wait until the process ends. mio gives the readiness of file
// descriptors (kqueue on macOS and the BSDs, epoll on Linux). A handle is registered only while a
// command waits for it, which also asks for its readiness as it is then.
//
// Processes end as events too: on macOS and the BSDs an EVFILT_PROC of a kqueue of our own (whose
// own fd is registered with mio), on Linux a pidfd. Where neither works, the loop wakes every 50ms
// to ask the processes still running (try_wait).

use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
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

enum Handle {
    /// stdin of the VM: blocking, not ours to change; read when poll(2) says it is ready
    Stdin,
    /// a regular file: always ready
    File(File),
    /// a pipe (of a process), non blocking
    Pipe(OwnedFd),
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
    /// what a process that could not start wrote (as the C VM, whose child writes why)
    Text(Vec<u8>),
}

/// a command waiting for its handle to be ready
#[derive(Default)]
struct Waits {
    read: Option<u64>,
    /// the command, and what is still to be written
    write: Option<(u64, Vec<u8>)>,
    /// a non-blocking TCP connect waiting for WRITABLE
    connect: Option<u64>,
    registered: bool,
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
    async_done: Arc<Mutex<Vec<(u64, Reply)>>>,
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
        Platform {
            poll,
            waker,
            async_done: Arc::new(Mutex::new(vec![])),
            events: Events::with_capacity(64),
            handles: HashMap::from([(0, Handle::Stdin)]),
            waits: HashMap::new(),
            next: 2,
            procs: HashMap::new(),
            kqueue,
            done: vec![],
        }
    }

    /// whether commands wait for an event
    pub fn waiting(&self) -> bool {
        self.waits.values().any(|w| w.read.is_some() || w.write.is_some() || w.connect.is_some())
            || self.procs.values().any(|p| !p.waiters.is_empty())
    }

    fn add(&mut self, h: Handle) -> u64 {
        self.next += 1;
        self.handles.insert(self.next, h);
        self.next
    }

    /// start command id: its reply, or None when it waits for an event (see wait)
    pub fn execute(&mut self, id: u64, op: Op) -> Option<Reply> {
        match op {
            Op::Open { path, flags } => Some(match open(&path, flags) {
                Ok(f) => Reply::Handle(self.add(Handle::File(f))),
                Err(e) => Reply::Error(reason(&e)),
            }),
            Op::Read { handle } => self.read(id, handle),
            Op::Write { handle, bytes } => self.write(id, handle, bytes),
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
                if host.parse::<std::net::IpAddr>().is_ok() {
                    return Some(Reply::Link(Some(host)));
                }
                let q = self.async_done.clone();
                let waker = self.waker.clone();
                std::thread::spawn(move || {
                    let reply = net::resolve_sync(&host);
                    q.lock().unwrap().push((id, reply));
                    let _ = waker.wake();
                });
                None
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
                    0 => Some(0),
                    1 => Some(1),
                    2 => Some(2),
                    h => match self.handles.get(&h) {
                        Some(Handle::File(f)) => Some(f.as_raw_fd()),
                        Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) => Some(fd.as_raw_fd()),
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
                let p = self.procs.get_mut(&process)?;
                match p.exit {
                    Some(code) => Some(Reply::Exit(code)),
                    None => {
                        p.waiters.push(id);
                        None
                    }
                }
            }
            op => Some(execute_path(&op)),
        }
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
        let mut buf = vec![0u8; 65535];
        loop {
            match sock.recv_from(&mut buf) {
                Ok((n, peer)) => {
                    buf.truncate(n);
                    return Some(Reply::Datagram { bytes: buf, ip: peer.ip().to_string(), port: peer.port() });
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
        let Some(h) = self.handles.get_mut(&handle) else { return Some(Reply::Error("Bad file descriptor".into())) };
        match h {
            Handle::Null => return Some(Reply::Bytes(vec![])),
            Handle::Text(t) => return Some(Reply::Bytes(std::mem::take(t))),
            Handle::File(f) => return Some(read_from(f)),
            Handle::Tcp(_) => {
                if let Some(r) = self.read_now(handle) {
                    return Some(r);
                }
                self.waits.entry(handle).or_default().read = Some(id);
                self.register_handle(handle);
                return None;
            }
            Handle::Listener(_) | Handle::Udp(_) => return Some(Reply::Error("Operation not supported on socket".into())),
            Handle::Stdin => {
                if ready(0, libc::POLLIN) {
                    if let Some(r) = self.read_now(handle) {
                        return Some(r);
                    }
                }
            }
            Handle::Pipe(fd) | Handle::Unix(fd) => {
                if ready(fd.as_raw_fd(), libc::POLLIN) {
                    if let Some(r) = self.read_now(handle) {
                        return Some(r);
                    }
                }
            }
        }
        self.waits.entry(handle).or_default().read = Some(id);
        self.register_handle(handle);
        None
    }

    /// read what there is of a ready handle; None when there is nothing after all
    fn read_now(&mut self, handle: u64) -> Option<Reply> {
        match self.handles.get_mut(&handle) {
            Some(Handle::Stdin) => read_fd(0),
            Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) => read_fd(fd.as_raw_fd()),
            Some(Handle::Tcp(s)) => {
                if let Ok(Some(e)) = s.take_error() {
                    return Some(Reply::Error(reason(&e)));
                }
                let mut buf = vec![0u8; READ_SIZE];
                loop {
                    match s.read(&mut buf) {
                        Ok(n) => {
                            buf.truncate(n);
                            return Some(Reply::Bytes(buf));
                        }
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) if net::is_pending_connect(&e) => return None,
                        Err(e) => return Some(Reply::Error(reason(&e))),
                    }
                }
            }
            Some(Handle::File(f)) => Some(read_from(f)),
            Some(Handle::Text(t)) => Some(Reply::Bytes(std::mem::take(t))),
            Some(Handle::Null) | Some(Handle::Listener(_)) | Some(Handle::Udp(_)) | None => Some(Reply::Bytes(vec![])),
        }
    }

    fn write(&mut self, id: u64, handle: u64, bytes: Vec<u8>) -> Option<Reply> {
        match self.handles.get_mut(&handle) {
            None if handle == 1 => return Some(done(write_all(&mut std::io::stdout(), &bytes))),
            None if handle == 2 => return Some(done(std::io::stderr().write_all(&bytes))),
            Some(Handle::Stdin) => return Some(done(write_all_fd(0, &bytes))),
            None | Some(Handle::Listener(_)) | Some(Handle::Udp(_)) => {
                return Some(Reply::Error("Bad file descriptor".into()))
            }
            Some(Handle::Null) | Some(Handle::Text(_)) => return Some(Reply::Done),
            Some(Handle::File(f)) => return Some(done(f.write_all(&bytes))),
            Some(Handle::Tcp(s)) => {
                if let Ok(Some(e)) = s.take_error() {
                    return Some(Reply::Error(reason(&e)));
                }
                match write_tcp_some(s, &bytes) {
                    Err(e) if net::is_pending_connect(&e) => {
                        self.waits.entry(handle).or_default().write = Some((id, bytes));
                        self.register_handle(handle);
                        return None;
                    }
                    Err(e) => return Some(Reply::Error(reason(&e))),
                    Ok(n) if n == bytes.len() => return Some(Reply::Done),
                    Ok(n) => {
                        self.waits.entry(handle).or_default().write = Some((id, bytes[n..].to_vec()));
                        self.register_handle(handle);
                        return None;
                    }
                }
            }
            Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) => {
                let fd = fd.as_raw_fd();
                match write_some(fd, &bytes) {
                    Err(e) => return Some(Reply::Error(reason(&e))),
                    Ok(n) if n == bytes.len() => return Some(Reply::Done),
                    Ok(n) => {
                        self.waits.entry(handle).or_default().write = Some((id, bytes[n..].to_vec()));
                        self.register_handle(handle);
                        return None;
                    }
                }
            }
        }
    }

    fn close(&mut self, handle: u64) {
        let is_non_byte = matches!(self.handles.get(&handle), Some(Handle::Listener(_) | Handle::Udp(_)));
        if let Some(w) = self.waits.remove(&handle) {
            if w.registered {
                match self.handles.get_mut(&handle) {
                    Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) => {
                        let _ = self.poll.registry().deregister(&mut SourceFd(&fd.as_raw_fd()));
                    }
                    Some(Handle::Stdin) => {
                        let _ = self.poll.registry().deregister(&mut SourceFd(&0));
                    }
                    Some(Handle::Tcp(s)) => {
                        let _ = self.poll.registry().deregister(s);
                    }
                    Some(Handle::Listener(l)) => {
                        let _ = self.poll.registry().deregister(l);
                    }
                    Some(Handle::Udp(u)) => {
                        let _ = self.poll.registry().deregister(u);
                    }
                    _ => {}
                }
            }
            if let Some(r) = w.read {
                self.done.push((r, if is_non_byte { Reply::Done } else { Reply::Bytes(vec![]) }));
            }
            if let Some((w, _)) = w.write {
                self.done.push((w, Reply::Error("Bad file descriptor".into())));
            }
        }
        if handle != 0 {
            self.handles.remove(&handle);
        }
    }

    /// (re)register handle for what its waiting commands need
    fn register_handle(&mut self, handle: u64) {
        let w = self.waits.entry(handle).or_default();
        let interest = match (w.read.is_some(), w.write.is_some() || w.connect.is_some()) {
            (true, true) => Some(Interest::READABLE | Interest::WRITABLE),
            (true, false) => Some(Interest::READABLE),
            (false, true) => Some(Interest::WRITABLE),
            (false, false) => None,
        };
        let registered = w.registered;
        let token = Token(handle as usize);
        let reg_res = match self.handles.get_mut(&handle) {
            Some(Handle::Tcp(s)) => match interest {
                Some(i) if registered => self.poll.registry().reregister(s, token, i),
                Some(i) => self.poll.registry().register(s, token, i),
                None => {
                    if registered {
                        let _ = self.poll.registry().deregister(s);
                    }
                    self.waits.get_mut(&handle).unwrap().registered = false;
                    return;
                }
            },
            Some(Handle::Listener(l)) => match interest {
                Some(i) if registered => self.poll.registry().reregister(l, token, i),
                Some(i) => self.poll.registry().register(l, token, i),
                None => {
                    if registered {
                        let _ = self.poll.registry().deregister(l);
                    }
                    self.waits.get_mut(&handle).unwrap().registered = false;
                    return;
                }
            },
            Some(Handle::Udp(u)) => match interest {
                Some(i) if registered => self.poll.registry().reregister(u, token, i),
                Some(i) => self.poll.registry().register(u, token, i),
                None => {
                    if registered {
                        let _ = self.poll.registry().deregister(u);
                    }
                    self.waits.get_mut(&handle).unwrap().registered = false;
                    return;
                }
            },
            Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) => {
                let raw = fd.as_raw_fd();
                match interest {
                    Some(i) if registered => self.poll.registry().reregister(&mut SourceFd(&raw), token, i),
                    Some(i) => self.poll.registry().register(&mut SourceFd(&raw), token, i),
                    None => {
                        if registered {
                            let _ = self.poll.registry().deregister(&mut SourceFd(&raw));
                        }
                        self.waits.get_mut(&handle).unwrap().registered = false;
                        return;
                    }
                }
            }
            Some(Handle::Stdin) => match interest {
                Some(i) if registered => self.poll.registry().reregister(&mut SourceFd(&0), token, i),
                Some(i) => self.poll.registry().register(&mut SourceFd(&0), token, i),
                None => {
                    if registered {
                        let _ = self.poll.registry().deregister(&mut SourceFd(&0));
                    }
                    self.waits.get_mut(&handle).unwrap().registered = false;
                    return;
                }
            },
            _ => return,
        };
        match reg_res {
            Ok(()) => self.waits.get_mut(&handle).unwrap().registered = true,
            // not something to wait for (epoll refuses regular files): it is ready
            Err(_) => {
                let w = self.waits.get_mut(&handle).unwrap();
                w.registered = false;
                let (read, write) = (w.read.take(), w.write.take());
                if let Some(r) = read {
                    let reply = self.read_now(handle).unwrap_or(Reply::Bytes(vec![]));
                    self.done.push((r, reply));
                }
                if let Some((wid, bytes)) = write {
                    let fd = match self.handles.get(&handle) {
                        Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) => Some(fd.as_raw_fd()),
                        Some(Handle::Stdin) => Some(0),
                        _ => None,
                    };
                    let r = match fd {
                        Some(fd) => match write_all_fd(fd, &bytes) {
                            Ok(()) => Reply::Done,
                            Err(e) => Reply::Error(reason(&e)),
                        },
                        None => Reply::Error("Bad file descriptor".into()),
                    };
                    self.done.push((wid, r));
                }
            }
        }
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
            // as the C VM: a process that ends with 255, having written why where its stderr goes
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
        let Ok(Some(status)) = child.try_wait() else { return };
        use std::os::unix::process::ExitStatusExt;
        let code = status.code().map(|c| c as i64).or(status.signal().map(|s| 128 + s as i64)).unwrap_or(-1);
        p.exit = Some(code);
        if let Some(fd) = p.pidfd.take() {
            let _ = self.poll.registry().deregister(&mut SourceFd(&fd.as_raw_fd()));
        }
        for w in p.waiters.drain(..) {
            self.done.push((w, Reply::Exit(code)));
        }
    }

    /// wait for events, at most timeout (None: until there is one); the replies of the commands
    /// that waited for them
    pub fn wait(&mut self, timeout: Option<Duration>) -> Vec<(u64, Reply)> {
        self.drain_async();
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
                    self.drain_async();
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
            self.drain_async();
            if unwatched {
                let ps: Vec<u64> = self.procs.keys().copied().collect();
                for p in ps {
                    self.reap(p);
                }
            }
        }
        std::mem::take(&mut self.done)
    }

    fn drain_async(&mut self) {
        let mut q = self.async_done.lock().unwrap();
        if !q.is_empty() {
            self.done.extend(q.drain(..));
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
        if let Some((id, bytes)) = write {
            match self.handles.get_mut(&handle) {
                Some(Handle::Tcp(s)) => {
                    if let Ok(Some(e)) = s.take_error() {
                        self.done.push((id, Reply::Error(reason(&e))));
                    } else {
                        match write_tcp_some(s, &bytes) {
                            Err(e) if net::is_pending_connect(&e) => {
                                self.waits.get_mut(&handle).unwrap().write = Some((id, bytes));
                            }
                            Err(e) => self.done.push((id, Reply::Error(reason(&e)))),
                            Ok(n) if n == bytes.len() => self.done.push((id, Reply::Done)),
                            Ok(n) => self.waits.get_mut(&handle).unwrap().write = Some((id, bytes[n..].to_vec())),
                        }
                    }
                }
                Some(Handle::Pipe(fd)) | Some(Handle::Unix(fd)) => {
                    match write_some(fd.as_raw_fd(), &bytes) {
                        Err(e) => self.done.push((id, Reply::Error(reason(&e)))),
                        Ok(n) if n == bytes.len() => self.done.push((id, Reply::Done)),
                        Ok(n) => self.waits.get_mut(&handle).unwrap().write = Some((id, bytes[n..].to_vec())),
                    }
                }
                _ => self.done.push((id, Reply::Error("Bad file descriptor".into()))),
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

fn write_tcp_some(s: &mut TcpStream, bytes: &[u8]) -> std::io::Result<usize> {
    let mut at = 0;
    while at < bytes.len() {
        match s.write(&bytes[at..]) {
            Ok(0) => return Err(std::io::Error::new(ErrorKind::WriteZero, "write zero")),
            Ok(n) => at += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if net::is_pending_connect(&e) => {
                if at > 0 {
                    return Ok(at);
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(at)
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
    let fd = unsafe { libc::socket(libc::AF_UNIX, kind, 0) };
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

fn open(path: &str, flags: i64) -> std::io::Result<File> {
    let mut o = std::fs::OpenOptions::new();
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

fn write_all(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(bytes)?;
    w.flush()
}

/// read what there is now (blocks only for what poll said is ready)
fn read_from(r: &mut impl Read) -> Reply {
    let mut buf = vec![0u8; READ_SIZE];
    loop {
        match r.read(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                return Reply::Bytes(buf);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Reply::Bytes(vec![]),
            Err(e) => return Reply::Error(reason(&e)),
        }
    }
}

/// read what there is now of fd (std's stdin would buffer, which poll cannot see); None when
/// there is nothing yet
fn read_fd(fd: RawFd) -> Option<Reply> {
    let mut buf = vec![0u8; READ_SIZE];
    loop {
        // SAFETY: a valid buffer of that size
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n >= 0 {
            buf.truncate(n as usize);
            return Some(Reply::Bytes(buf));
        }
        let e = std::io::Error::last_os_error();
        match e.kind() {
            ErrorKind::Interrupted => continue,
            ErrorKind::WouldBlock => return None,
            _ => return Some(Reply::Error(reason(&e))),
        }
    }
}

/// whether fd is ready for events (POLLIN, POLLOUT) now
fn ready(fd: RawFd, events: libc::c_short) -> bool {
    let mut p = libc::pollfd { fd, events, revents: 0 };
    // SAFETY: one pollfd, no waiting
    let n = unsafe { libc::poll(&mut p, 1, 0) };
    n > 0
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
