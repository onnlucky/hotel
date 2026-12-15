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
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use mio::unix::SourceFd;
use mio::{Events, Interest, Poll, Token};

use crate::host::{open_flags, Op, Reply};
use crate::native_host::{execute_path, reason};

const READ_SIZE: usize = 64 * 1024;
/// the tokens of handles are their number; process exits use these
const PROC_TOKEN: usize = 1 << 40;
const KQUEUE_TOKEN: usize = (1 << 41) - 1;
/// how long the loop waits at most while a process has no exit event
const PROC_POLL: Duration = Duration::from_millis(50);

enum Handle {
    /// stdin of the VM: blocking, not ours to change; read when poll(2) says it is ready
    Stdin,
    /// a regular file: always ready
    File(File),
    /// a pipe (of a process), non blocking
    Pipe(OwnedFd),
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
        let kqueue = proc_kqueue(&poll);
        Platform {
            poll,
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
        self.waits.values().any(|w| w.read.is_some() || w.write.is_some())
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

    fn read(&mut self, id: u64, handle: u64) -> Option<Reply> {
        let Some(h) = self.handles.get_mut(&handle) else { return Some(Reply::Error("Bad file descriptor".into())) };
        let fd = match h {
            Handle::Null => return Some(Reply::Bytes(vec![])),
            Handle::Text(t) => return Some(Reply::Bytes(std::mem::take(t))),
            Handle::File(f) => return Some(read_from(f)),
            Handle::Stdin => 0,
            Handle::Pipe(fd) => fd.as_raw_fd(),
        };
        if ready(fd, libc::POLLIN) {
            if let Some(r) = self.read_now(handle) {
                return Some(r);
            }
        }
        self.waits.entry(handle).or_default().read = Some(id);
        self.register(handle, fd);
        None
    }

    /// read what there is of a ready handle; None when there is nothing after all
    fn read_now(&mut self, handle: u64) -> Option<Reply> {
        match self.handles.get_mut(&handle) {
            Some(Handle::Stdin) => read_fd(0),
            Some(Handle::Pipe(fd)) => read_fd(fd.as_raw_fd()),
            Some(Handle::File(f)) => Some(read_from(f)),
            Some(Handle::Text(t)) => Some(Reply::Bytes(std::mem::take(t))),
            Some(Handle::Null) | None => Some(Reply::Bytes(vec![])),
        }
    }

    fn write(&mut self, id: u64, handle: u64, bytes: Vec<u8>) -> Option<Reply> {
        let fd = match self.handles.get_mut(&handle) {
            None if handle == 1 => return Some(done(write_all(&mut std::io::stdout(), &bytes))),
            None if handle == 2 => return Some(done(std::io::stderr().write_all(&bytes))),
            None | Some(Handle::Stdin) => return Some(Reply::Error("Bad file descriptor".into())),
            Some(Handle::Null) | Some(Handle::Text(_)) => return Some(Reply::Done),
            Some(Handle::File(f)) => return Some(done(f.write_all(&bytes))),
            Some(Handle::Pipe(fd)) => fd.as_raw_fd(),
        };
        match write_some(fd, &bytes) {
            Err(e) => Some(Reply::Error(reason(&e))),
            Ok(n) if n == bytes.len() => Some(Reply::Done),
            Ok(n) => {
                self.waits.entry(handle).or_default().write = Some((id, bytes[n..].to_vec()));
                self.register(handle, fd);
                None
            }
        }
    }

    fn close(&mut self, handle: u64) {
        if let Some(w) = self.waits.remove(&handle) {
            let fd = match self.handles.get(&handle) {
                Some(Handle::Pipe(fd)) => Some(fd.as_raw_fd()),
                Some(Handle::Stdin) => Some(0),
                _ => None,
            };
            if let (true, Some(fd)) = (w.registered, fd) {
                let _ = self.poll.registry().deregister(&mut SourceFd(&fd));
            }
            if let Some(r) = w.read {
                self.done.push((r, Reply::Bytes(vec![])));
            }
            if let Some((w, _)) = w.write {
                self.done.push((w, Reply::Error("Bad file descriptor".into())));
            }
        }
        if handle != 0 {
            self.handles.remove(&handle);
        }
    }

    /// (re)register fd of handle for what its waiting commands need
    fn register(&mut self, handle: u64, fd: RawFd) {
        let w = self.waits.entry(handle).or_default();
        let interest = match (w.read.is_some(), w.write.is_some()) {
            (true, true) => Interest::READABLE | Interest::WRITABLE,
            (true, false) => Interest::READABLE,
            (false, true) => Interest::WRITABLE,
            (false, false) => {
                if w.registered {
                    w.registered = false;
                    let _ = self.poll.registry().deregister(&mut SourceFd(&fd));
                }
                return;
            }
        };
        let r = if w.registered {
            self.poll.registry().reregister(&mut SourceFd(&fd), Token(handle as usize), interest)
        } else {
            self.poll.registry().register(&mut SourceFd(&fd), Token(handle as usize), interest)
        };
        match r {
            Ok(()) => w.registered = true,
            // not something to wait for (epoll refuses regular files): it is ready
            Err(_) => {
                w.registered = false;
                let (read, write) = (w.read.take(), w.write.take());
                if let Some(r) = read {
                    // a blocking read: there is no way to wait for it here
                    let reply = self.read_now(handle).unwrap_or(Reply::Bytes(vec![]));
                    self.done.push((r, reply));
                }
                if let Some((w, bytes)) = write {
                    let r = match write_all_fd(fd, &bytes) {
                        Ok(()) => Reply::Done,
                        Err(e) => Reply::Error(reason(&e)),
                    };
                    self.done.push((w, r));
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
                if token == KQUEUE_TOKEN {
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
            if unwatched {
                let ps: Vec<u64> = self.procs.keys().copied().collect();
                for p in ps {
                    self.reap(p);
                }
            }
        }
        std::mem::take(&mut self.done)
    }

    fn handle_ready(&mut self, handle: u64, readable: bool, writable: bool) {
        let fd = match self.handles.get(&handle) {
            Some(Handle::Pipe(fd)) => fd.as_raw_fd(),
            Some(Handle::Stdin) => 0,
            _ => return,
        };
        let Some(w) = self.waits.get_mut(&handle) else { return };
        let read = if readable { w.read.take() } else { None };
        if writable {
            if let Some((id, bytes)) = w.write.take() {
                match write_some(fd, &bytes) {
                    Err(e) => self.done.push((id, Reply::Error(reason(&e)))),
                    Ok(n) if n == bytes.len() => self.done.push((id, Reply::Done)),
                    Ok(n) => self.waits.get_mut(&handle).unwrap().write = Some((id, bytes[n..].to_vec())),
                }
            }
        }
        if let Some(id) = read {
            match self.read_now(handle) {
                Some(reply) => self.done.push((id, reply)),
                None => self.waits.get_mut(&handle).unwrap().read = Some(id),
            }
        }
        self.register(handle, fd);
    }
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
