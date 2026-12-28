// A host for the command line: does the commands of host.rs on the machine. On posix the commands
// that would block wait for events (posix.rs); elsewhere they are done as they come, and the VM
// cannot run processes yet.

use std::time::{Duration, UNIX_EPOCH};

use crate::host::{HostInfo, Op, Reply, RunState, StatInfo};
use crate::value::Value;
use crate::vm::{Delivery, Vm};

#[cfg(unix)]
use crate::posix::Platform;
#[cfg(not(unix))]
use sync::Platform;

/// how many seconds tasks run, or do commands that are done at once, before the host looks for events
const MOST_BUSY: f64 = 0.005;

/// write all bytes to stdout, also when another program made it non blocking
pub fn write_stdout(bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    return crate::posix::write_std(1, bytes);
    #[cfg(not(unix))]
    {
        use std::io::Write;
        let mut o = std::io::stdout();
        o.write_all(bytes)?;
        o.flush()
    }
}

impl Vm {
    /// run until the main task is done, doing what the host is asked to here
    pub fn run_blocking(&mut self) -> Delivery {
        if self.host.cwd.is_empty() {
            self.host.cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        }
        self.host.info = host_info();
        let mut platform = Platform::new();
        // when it last asked for events
        let mut asked = (self.clock)();
        loop {
            match self.run(MOST_BUSY) {
                RunState::Done => {
                    // what nobody waits for: writes and closes
                    for c in self.take_commands() {
                        let _ = platform.execute(c.id, c.op);
                    }
                    return self.result().unwrap_or(Ok(Value::Null));
                }
                state => {
                    // tasks that always have something to do may not keep the others from their events
                    let (mut replied, due) = match state {
                        RunState::Wait(due) => (false, due),
                        _ => (true, None),
                    };
                    for c in self.take_commands() {
                        if let Op::Write { handle: 2, .. } = c.op {
                            self.flush(); // stdout first
                        }
                        if let Some(reply) = platform.execute(c.id, c.op) {
                            self.complete(c.id, reply);
                            replied = true;
                        }
                    }
                    if replied && (self.clock)() - asked < MOST_BUSY {
                        continue;
                    }
                    let timeout = if replied { Some(Duration::ZERO) } else { due.map(|due| Duration::from_secs_f64((due - (self.clock)()).clamp(0.0, 86400.0))) };
                    for (id, reply) in platform.wait(timeout) {
                        self.complete(id, reply);
                    }
                    asked = (self.clock)();
                }
            }
        }
    }
}

/// what this host is and can do
fn host_info() -> HostInfo {
    let procname = std::env::args_os()
        .next()
        .map(|a| a.to_string_lossy().into_owned())
        .map(|a| a.rsplit(['/', '\\']).next().unwrap_or(&a).to_string())
        .unwrap_or_else(|| "tl".into());
    HostInfo { pid: std::process::id() as i64, procname, processes: true }
}

/// the reason of an error, as strerror says it
pub fn reason(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.find(" (os error") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

fn done(r: std::io::Result<()>) -> Reply {
    match r {
        Ok(()) => Reply::Done,
        Err(e) => Reply::Error(reason(&e)),
    }
}

/// the commands on paths, which complete at once
pub fn execute_path(op: &Op) -> Reply {
    match op {
        Op::Stat { path } => match std::fs::metadata(path) {
            Ok(m) => Reply::Stat(Some(stat_info(&m))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Reply::Stat(None),
            Err(e) if matches!(e.raw_os_error(), Some(20) | Some(267)) => Reply::Stat(None), // ENOTDIR / ERROR_DIRECTORY
            Err(e) => Reply::Error(format!("stat failed: {} for: '{}'", e, path)),
        },
        Op::ReadFile { path } => match std::fs::read(path) {
            Ok(b) => Reply::Bytes(b),
            Err(_) => Reply::Error(format!("unable to read file: '{}'", path)),
        },
        Op::WriteFile { path, bytes } => done(std::fs::write(path, bytes)),
        Op::ListDir { path } => match std::fs::read_dir(path) {
            Ok(entries) => Reply::Names(entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()),
            Err(e) => Reply::Error(reason(&e)),
        },
        Op::Mkdir { path } => done(std::fs::create_dir(path)),
        Op::Rmdir { path } => done(std::fs::remove_dir(path)),
        Op::Unlink { path } => done(std::fs::remove_file(path)),
        Op::Rename { from, to } => done(std::fs::rename(from, to)),
        Op::Readlink { path } => match std::fs::read_link(path) {
            Ok(l) => Reply::Link(Some(l.to_string_lossy().into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidInput || matches!(e.raw_os_error(), Some(22) | Some(4390)) => {
                Reply::Link(None) // EINVAL / ERROR_NOT_A_REPARSE_POINT: no link
            }
            Err(e) => Reply::Error(reason(&e)),
        },
        Op::Launch { .. } | Op::Wait { .. } | Op::ConnectUnix { .. } => Reply::Unsupported,
        Op::Open { .. }
        | Op::Read { .. }
        | Op::Write { .. }
        | Op::CancelRead { .. }
        | Op::Cancel { .. }
        | Op::Close { .. }
        | Op::ShutdownWrite { .. }
        | Op::CancelWrite { .. }
        | Op::Resolve { .. }
        | Op::Connect { .. }
        | Op::Listen { .. }
        | Op::Accept { .. }
        | Op::Udp { .. }
        | Op::SendTo { .. }
        | Op::RecvFrom { .. }
        | Op::SocketAddr { .. }
        | Op::Tty { .. } => Reply::Unsupported,
    }
}

#[cfg(unix)]
fn stat_info(m: &std::fs::Metadata) -> StatInfo {
    use std::os::unix::fs::MetadataExt;
    StatInfo {
        dev: m.dev() as i64,
        ino: m.ino() as i64,
        mode: m.mode() as i64,
        nlink: m.nlink() as i64,
        uid: m.uid() as i64,
        gid: m.gid() as i64,
        rdev: m.rdev() as i64,
        size: m.size() as i64,
        blksize: m.blksize() as i64,
        blocks: m.blocks() as i64,
        atime: m.atime(),
        mtime: m.mtime(),
    }
}

#[cfg(not(unix))]
fn stat_info(m: &std::fs::Metadata) -> StatInfo {
    let secs = |t: std::io::Result<std::time::SystemTime>| {
        t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
    };
    StatInfo { ino: 1, mode: if m.is_dir() { 0o040755 } else { 0o100644 }, size: m.len() as i64, atime: secs(m.accessed()), mtime: secs(m.modified()), ..Default::default() }
}

/// the time since the epoch, in seconds
pub fn wall_clock() -> f64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// the native host on non-unix (Windows): mio event loop for TCP/UDP sockets, waker+threads for
/// DNS, pipes, stdin and processes
#[cfg(not(unix))]
mod sync {
    use std::collections::HashMap;
    use std::fs::File;
    use std::io::{ErrorKind, Read, Write};
    use std::net::Shutdown;
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mio::net::{TcpListener, TcpStream, UdpSocket};
    use mio::{Events, Interest, Poll, Token, Waker};

    use super::{done, execute_path, reason};
    use crate::host::{open_flags, Op, Reply};
    use crate::net;

    const READ_SIZE: usize = 64 * 1024;
    /// a pipe is written in parts of this size, to tell that it goes on
    const PIPE_PART: usize = 16 * 1024;
    const WAKER_TOKEN: usize = (1 << 30) - 1;

    enum Handle {
        File(File),
        Tcp(TcpStream),
        Listener(TcpListener),
        Udp(UdpSocket),
        PipeRead(Arc<Mutex<Option<Box<dyn Read + Send>>>>),
        PipeWrite(Arc<Mutex<Option<Box<dyn Write + Send>>>>),
        Null,
        Text(Vec<u8>),
    }

    struct ProcState {
        exit: Option<i64>,
        waiters: Vec<u64>,
    }

    #[derive(Default)]
    struct Waits {
        read: Option<u64>,
        write: Option<(u64, Vec<u8>)>,
        connect: Option<u64>,
        registered: bool,
    }

    pub struct Platform {
        poll: Poll,
        waker: Arc<Waker>,
        async_done: Arc<Mutex<Vec<(u64, Reply)>>>,
        resolver: net::Resolver,
        proc_exits: Arc<Mutex<Vec<(u64, i64)>>>,
        events: Events,
        handles: HashMap<u64, Handle>,
        waits: HashMap<u64, Waits>,
        /// by handle: the Write a thread does to a pipe
        piping: HashMap<u64, u64>,
        procs: HashMap<u64, ProcState>,
        next: u64,
        done: Vec<(u64, Reply)>,
    }

    impl Platform {
        pub fn new() -> Platform {
            let poll = Poll::new().expect("cannot make an event loop");
            let waker = Arc::new(Waker::new(poll.registry(), Token(WAKER_TOKEN)).expect("cannot make a waker"));
            let async_done = Arc::new(Mutex::new(vec![]));
            let resolver = {
                let (async_done, waker) = (async_done.clone(), waker.clone());
                net::Resolver::new(move |id, reply| {
                    async_done.lock().unwrap().push((id, reply));
                    let _ = waker.wake();
                })
            };
            Platform {
                poll,
                waker,
                async_done,
                resolver,
                proc_exits: Arc::new(Mutex::new(vec![])),
                events: Events::with_capacity(64),
                handles: HashMap::new(),
                waits: HashMap::new(),
                piping: HashMap::new(),
                procs: HashMap::new(),
                next: 2,
                done: vec![],
            }
        }

        fn add(&mut self, h: Handle) -> u64 {
            self.next += 1;
            self.handles.insert(self.next, h);
            self.next
        }

        pub fn execute(&mut self, id: u64, op: Op) -> Option<Reply> {
            match op {
                Op::Open { path, flags } => {
                    let mut o = std::fs::OpenOptions::new();
                    match flags & open_flags::ACCMODE {
                        open_flags::WRONLY => o.write(true),
                        open_flags::RDWR => o.read(true).write(true),
                        _ => o.read(true),
                    };
                    o.append(flags & open_flags::APPEND != 0).truncate(flags & open_flags::TRUNC != 0);
                    if flags & open_flags::CREAT != 0 {
                        if flags & open_flags::EXCL != 0 { o.create_new(true); } else { o.create(true); }
                    }
                    Some(match o.open(&path) {
                        Ok(f) => Reply::Handle(self.add(Handle::File(f))),
                        Err(e) => Reply::Error(reason(&e)),
                    })
                }
                Op::Read { handle } => self.read(id, handle),
                Op::Write { handle, bytes } => self.write(id, handle, bytes),
                Op::CancelWrite { handle } => {
                    // it can be done already
                    self.drain_async();
                    let waits = self.waits.get_mut(&handle).and_then(|w| w.write.take()).map(|w| w.0);
                    if let Some(id) = self.piping.remove(&handle).or(waits) {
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
                    if let Some(Handle::Tcp(s)) = self.handles.get(&handle) {
                        let _ = s.shutdown(Shutdown::Write);
                    }
                    Some(Reply::Done)
                }
                Op::Resolve { host } => {
                    self.resolver.resolve(id, host)
                }
                Op::Cancel { command } => {
                    if self.resolver.cancel(command) {
                        self.done.push((command, Reply::Cancelled));
                    }
                    None
                }
                Op::Connect { address, port } => {
                    let s = match net::connect_tcp(&address, port) {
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
                Op::ConnectUnix { .. } => Some(Reply::Unsupported),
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
                Op::SocketAddr { handle, peer } => Some(match self.handles.get(&handle) {
                    Some(Handle::Tcp(s)) => net::addr_reply(if peer { s.peer_addr() } else { s.local_addr() }),
                    Some(Handle::Listener(l)) => {
                        if peer { Reply::Error("Socket is not connected".into()) } else { net::addr_reply(l.local_addr()) }
                    }
                    Some(Handle::Udp(u)) => net::addr_reply(if peer { u.peer_addr() } else { u.local_addr() }),
                    _ => Reply::Error("Socket operation on non-socket".into()),
                }),
                Op::Tty { handle, op } => Some(crate::tty::execute(handle, &op)),
                Op::Launch { cwd, argv, env, reset_env, stdin, stdout, stderr, join_err } => {
                    Some(self.launch(cwd, argv, env, reset_env, stdin, stdout, stderr, join_err))
                }
                Op::CancelRead { handle } => {
                    if let Some(id) = self.waits.get_mut(&handle).and_then(|w| w.read.take()) {
                        self.done.push((id, Reply::Cancelled));
                    }
                    None
                }
                Op::Wait { process } => {
                    let Some(p) = self.procs.get_mut(&process) else {
                        return Some(Reply::Exit(-1));
                    };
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
            let mut joined: Option<Box<dyn Read + Send>> = None;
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
                    joined = Some(Box::new(r));
                } else {
                    cmd.stdout(Stdio::null()).stderr(Stdio::null());
                }
            } else {
                cmd.stdout(if want_out { Stdio::piped() } else { Stdio::null() });
                cmd.stderr(if want_err { Stdio::piped() } else { Stdio::null() });
            }
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    drop(cmd);
                    let why = format!("execvp failed: {}\n", reason(&e)).into_bytes();
                    let mut text = |wanted: bool| self.add(if wanted { Handle::Text(why.clone()) } else { Handle::Null });
                    let stdin = text(false);
                    let stdout = text(join_err && want_out);
                    let stderr = text(!join_err && want_err);
                    self.next += 1;
                    let process = self.next;
                    self.procs.insert(process, ProcState { exit: Some(255), waiters: vec![] });
                    return Reply::Launched { process, pid: 0, stdin, stdout, stderr };
                }
            };
            drop(cmd);
            let pid = child.id() as i64;
            let stdin = match child.stdin.take() {
                Some(s) => self.add(Handle::PipeWrite(Arc::new(Mutex::new(Some(Box::new(s)))))),
                None => self.add(Handle::Null),
            };
            let stdout_r: Option<Box<dyn Read + Send>> = child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>).or(joined);
            let stdout = match stdout_r {
                Some(s) => self.add(Handle::PipeRead(Arc::new(Mutex::new(Some(s))))),
                None => self.add(Handle::Null),
            };
            let stderr = match child.stderr.take() {
                Some(s) => self.add(Handle::PipeRead(Arc::new(Mutex::new(Some(Box::new(s)))))),
                None => self.add(Handle::Null),
            };
            self.next += 1;
            let process = self.next;
            self.procs.insert(process, ProcState { exit: None, waiters: vec![] });
            let exits = self.proc_exits.clone();
            let waker = self.waker.clone();
            std::thread::spawn(move || {
                let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1) as i64;
                exits.lock().unwrap().push((process, code));
                let _ = waker.wake();
            });
            Reply::Launched { process, pid, stdin, stdout, stderr }
        }

        fn read(&mut self, id: u64, handle: u64) -> Option<Reply> {
            if handle == 0 {
                let q = self.async_done.clone();
                let waker = self.waker.clone();
                std::thread::spawn(move || {
                    let mut buf = vec![0u8; READ_SIZE];
                    let reply = match std::io::stdin().read(&mut buf) {
                        Ok(n) => { buf.truncate(n); Reply::Bytes(buf) }
                        Err(e) => Reply::Error(reason(&e)),
                    };
                    q.lock().unwrap().push((id, reply));
                    let _ = waker.wake();
                });
                return None;
            }
            match self.handles.get_mut(&handle) {
                Some(Handle::Null) => Some(Reply::Bytes(vec![])),
                Some(Handle::Text(t)) => Some(Reply::Bytes(std::mem::take(t))),
                Some(Handle::File(f)) => {
                    let mut buf = vec![0u8; READ_SIZE];
                    Some(match f.read(&mut buf) {
                        Ok(n) => { buf.truncate(n); Reply::Bytes(buf) }
                        Err(e) => Reply::Error(reason(&e)),
                    })
                }
                Some(Handle::PipeRead(reader)) => {
                    let reader = reader.clone();
                    let q = self.async_done.clone();
                    let waker = self.waker.clone();
                    std::thread::spawn(move || {
                        let mut guard = reader.lock().unwrap();
                        let reply = match guard.as_mut() {
                            Some(r) => {
                                let mut buf = vec![0u8; READ_SIZE];
                                match r.read(&mut buf) {
                                    Ok(n) => { buf.truncate(n); Reply::Bytes(buf) }
                                    Err(e) => Reply::Error(reason(&e)),
                                }
                            }
                            None => Reply::Bytes(vec![]),
                        };
                        q.lock().unwrap().push((id, reply));
                        let _ = waker.wake();
                    });
                    None
                }
                Some(Handle::Tcp(_)) => {
                    if let Some(r) = self.read_tcp(handle) {
                        return Some(r);
                    }
                    self.waits.entry(handle).or_default().read = Some(id);
                    self.register_handle(handle);
                    None
                }
                _ => Some(Reply::Error("Bad file descriptor".into())),
            }
        }

        fn read_tcp(&mut self, handle: u64) -> Option<Reply> {
            let Some(Handle::Tcp(s)) = self.handles.get_mut(&handle) else { return Some(Reply::Bytes(vec![])) };
            if let Ok(Some(e)) = s.take_error() {
                return Some(Reply::Error(reason(&e)));
            }
            let mut buf = vec![0u8; READ_SIZE];
            loop {
                match s.read(&mut buf) {
                    Ok(n) => { buf.truncate(n); return Some(Reply::Bytes(buf)); }
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) if net::is_pending_connect(&e) => return None,
                    Err(e) => return Some(Reply::Error(reason(&e))),
                }
            }
        }

        fn write(&mut self, id: u64, handle: u64, bytes: Vec<u8>) -> Option<Reply> {
            if handle == 0 || handle == 1 {
                return Some(done(std::io::stdout().write_all(&bytes).and_then(|_| std::io::stdout().flush())));
            }
            if handle == 2 {
                return Some(done(std::io::stderr().write_all(&bytes)));
            }
            match self.handles.get_mut(&handle) {
                Some(Handle::Null) | Some(Handle::Text(_)) => Some(Reply::Done),
                Some(Handle::File(f)) => Some(done(f.write_all(&bytes))),
                Some(Handle::PipeWrite(writer)) => {
                    let writer = writer.clone();
                    self.piping.insert(handle, id);
                    let q = self.async_done.clone();
                    let waker = self.waker.clone();
                    std::thread::spawn(move || {
                        let mut guard = writer.lock().unwrap();
                        let reply = match guard.as_mut() {
                            Some(w) => done(bytes.chunks(PIPE_PART).try_for_each(|part| {
                                w.write_all(part)?;
                                q.lock().unwrap().push((id, Reply::Wrote));
                                let _ = waker.wake();
                                Ok(())
                            })),
                            None => Reply::Error("Bad file descriptor".into()),
                        };
                        q.lock().unwrap().push((id, reply));
                        let _ = waker.wake();
                    });
                    None
                }
                Some(Handle::Tcp(s)) => {
                    if let Ok(Some(e)) = s.take_error() {
                        return Some(Reply::Error(reason(&e)));
                    }
                    match write_tcp_some(s, &bytes) {
                        Err(e) if net::is_pending_connect(&e) => {
                            self.waits.entry(handle).or_default().write = Some((id, bytes));
                            self.register_handle(handle);
                            None
                        }
                        Err(e) => Some(Reply::Error(reason(&e))),
                        Ok(n) if n == bytes.len() => Some(Reply::Done),
                        Ok(n) => {
                            self.waits.entry(handle).or_default().write = Some((id, bytes[n..].to_vec()));
                            self.register_handle(handle);
                            None
                        }
                    }
                }
                _ => Some(Reply::Error("Bad file descriptor".into())),
            }
        }

        fn accept(&mut self, id: u64, handle: u64) -> Option<Reply> {
            let Some(Handle::Listener(l)) = self.handles.get(&handle) else {
                return Some(Reply::Error("Bad file descriptor".into()));
            };
            loop {
                match l.accept() {
                    Ok((s, _)) => {
                        let _ = s.set_nodelay(true);
                        return Some(Reply::Handle(self.add(Handle::Tcp(s))));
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

        fn close(&mut self, handle: u64) {
            let is_non_byte = matches!(self.handles.get(&handle), Some(Handle::Listener(_) | Handle::Udp(_)));
            if let Some(w) = self.waits.remove(&handle) {
                if w.registered {
                    match self.handles.get_mut(&handle) {
                        Some(Handle::Tcp(s)) => { let _ = self.poll.registry().deregister(s); }
                        Some(Handle::Listener(l)) => { let _ = self.poll.registry().deregister(l); }
                        Some(Handle::Udp(u)) => { let _ = self.poll.registry().deregister(u); }
                        _ => {}
                    }
                }
                if let Some(r) = w.read {
                    self.done.push((r, if is_non_byte { Reply::Done } else { Reply::Bytes(vec![]) }));
                }
                if let Some((wid, _)) = w.write {
                    self.done.push((wid, Reply::Error("Bad file descriptor".into())));
                }
            }
            // the thread that writes to a pipe ends when the other side reads or is gone; nobody waits for that
            if let Some(id) = self.piping.remove(&handle) {
                self.done.push((id, Reply::Error("Bad file descriptor".into())));
            }
            self.handles.remove(&handle);
        }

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
                    None => { if registered { let _ = self.poll.registry().deregister(s); } self.waits.get_mut(&handle).unwrap().registered = false; return; }
                },
                Some(Handle::Listener(l)) => match interest {
                    Some(i) if registered => self.poll.registry().reregister(l, token, i),
                    Some(i) => self.poll.registry().register(l, token, i),
                    None => { if registered { let _ = self.poll.registry().deregister(l); } self.waits.get_mut(&handle).unwrap().registered = false; return; }
                },
                Some(Handle::Udp(u)) => match interest {
                    Some(i) if registered => self.poll.registry().reregister(u, token, i),
                    Some(i) => self.poll.registry().register(u, token, i),
                    None => { if registered { let _ = self.poll.registry().deregister(u); } self.waits.get_mut(&handle).unwrap().registered = false; return; }
                },
                _ => return,
            };
            if reg_res.is_ok() {
                self.waits.get_mut(&handle).unwrap().registered = true;
            }
        }

        pub fn wait(&mut self, timeout: Option<Duration>) -> Vec<(u64, Reply)> {
            self.drain_async();
            if self.done.is_empty() {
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
                    } else {
                        self.handle_ready(token as u64, readable, writable);
                    }
                }
                self.drain_async();
            }
            std::mem::take(&mut self.done)
        }

        fn drain_async(&mut self) {
            let mut q = self.async_done.lock().unwrap();
            if !q.is_empty() {
                self.piping.retain(|_, id| !q.iter().any(|(done, reply)| done == id && !matches!(reply, Reply::Wrote)));
                self.done.extend(q.drain(..));
            }
            drop(q);
            let exits: Vec<(u64, i64)> = self.proc_exits.lock().unwrap().drain(..).collect();
            for (process, code) in exits {
                if let Some(p) = self.procs.get_mut(&process) {
                    p.exit = Some(code);
                    if !p.waiters.is_empty() {
                        for w in p.waiters.drain(..) {
                            self.done.push((w, Reply::Exit(code)));
                        }
                        self.procs.remove(&process);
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
            if let Some((id, bytes)) = write {
                if let Some(Handle::Tcp(s)) = self.handles.get_mut(&handle) {
                    if let Ok(Some(e)) = s.take_error() {
                        self.done.push((id, Reply::Error(reason(&e))));
                    } else {
                        match write_tcp_some(s, &bytes) {
                            Err(e) if net::is_pending_connect(&e) => {
                                self.waits.get_mut(&handle).unwrap().write = Some((id, bytes));
                            }
                            Err(e) => self.done.push((id, Reply::Error(reason(&e)))),
                            Ok(n) if n == bytes.len() => self.done.push((id, Reply::Done)),
                            Ok(n) => {
                                self.done.push((id, Reply::Wrote));
                                self.waits.get_mut(&handle).unwrap().write = Some((id, bytes[n..].to_vec()));
                            }
                        }
                    }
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
                    _ => match self.read_tcp(handle) {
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
                    if at > 0 { return Ok(at); }
                    return Err(e);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(at)
    }
}
