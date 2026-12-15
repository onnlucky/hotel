// A host for the command line: does the commands of host.rs with the file system of the machine,
// and sleeps until the next timer.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::time::{Duration, UNIX_EPOCH};

use crate::host::{open_flags, Op, Reply, RunState, StatInfo};
use crate::value::Value;
use crate::vm::{Delivery, Vm};

impl Vm {
    /// run until the main task is done, doing what the host is asked to here
    pub fn run_blocking(&mut self) -> Delivery {
        if self.host.cwd.is_empty() {
            self.host.cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        }
        let mut files = Files::default();
        loop {
            match self.run(f64::INFINITY) {
                RunState::Done => {
                    for c in self.take_commands() {
                        let _ = files.execute(&c.op);
                    }
                    return self.result().unwrap_or(Ok(Value::Null));
                }
                RunState::Ready => {}
                RunState::Wait(due) => {
                    let commands = self.take_commands();
                    if commands.is_empty() {
                        if let Some(due) = due {
                            let wait = due - (self.clock)();
                            if wait > 0.0 {
                                std::thread::sleep(Duration::from_secs_f64(wait));
                            }
                        }
                    }
                    for c in commands {
                        if let Op::Write { handle: 2, .. } = c.op {
                            self.flush(); // stdout first, as the C VM writes it
                        }
                        let reply = files.execute(&c.op);
                        self.complete(c.id, reply);
                    }
                }
            }
        }
    }
}

/// the reason of an error, as strerror says it
fn reason(e: &std::io::Error) -> String {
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

/// the files the VM has open, by handle; 0, 1 and 2 are stdin, stdout and stderr
#[derive(Default)]
pub struct Files {
    open: HashMap<u64, std::fs::File>,
    next: u64,
}

impl Files {
    pub fn execute(&mut self, op: &Op) -> Reply {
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
                    if flags & open_flags::EXCL != 0 {
                        o.create_new(true);
                    } else {
                        o.create(true);
                    }
                }
                match o.open(path) {
                    Ok(f) => {
                        self.next = self.next.max(2) + 1;
                        self.open.insert(self.next, f);
                        Reply::Handle(self.next)
                    }
                    Err(e) => Reply::Error(reason(&e)),
                }
            }
            Op::Read { handle } => {
                let mut buf = vec![0u8; 64 * 1024];
                let r = match handle {
                    0 => std::io::stdin().read(&mut buf),
                    h => match self.open.get_mut(h) {
                        Some(f) => f.read(&mut buf),
                        None => return Reply::Error("Bad file descriptor".into()),
                    },
                };
                match r {
                    Ok(n) => {
                        buf.truncate(n);
                        Reply::Bytes(buf)
                    }
                    Err(e) => Reply::Error(reason(&e)),
                }
            }
            Op::Write { handle, bytes } => match handle {
                1 => done(std::io::stdout().write_all(bytes).and_then(|_| std::io::stdout().flush())),
                2 => done(std::io::stderr().write_all(bytes)),
                h => match self.open.get_mut(h) {
                    Some(f) => done(f.write_all(bytes)),
                    None => Reply::Error("Bad file descriptor".into()),
                },
            },
            Op::Close { handle } => {
                self.open.remove(handle);
                Reply::Done
            }
            op => execute(op),
        }
    }
}

pub fn execute(op: &Op) -> Reply {
    match op {
        Op::Stat { path } => match std::fs::metadata(path) {
            Ok(m) => Reply::Stat(Some(stat_info(&m))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Reply::Stat(None),
            Err(e) if e.raw_os_error() == Some(20) => Reply::Stat(None), // ENOTDIR
            Err(e) => Reply::Error(format!("stat failed: {} for: '{}'", e, path)),
        },
        Op::ReadFile { path } => match std::fs::read(path) {
            Ok(b) => Reply::Bytes(b),
            Err(_) => Reply::Error(format!("unable to read file: '{}'", path)),
        },
        Op::ListDir { path } => match std::fs::read_dir(path) {
            Ok(entries) => Reply::Names(entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()),
            Err(e) => Reply::Error(reason(&e)),
        },
        Op::Mkdir { path } => done(std::fs::create_dir(path)),
        Op::Rmdir { path } => done(std::fs::remove_dir(path)),
        Op::Unlink { path } => done(std::fs::remove_file(path)),
        Op::Readlink { path } => match std::fs::read_link(path) {
            Ok(l) => Reply::Link(Some(l.to_string_lossy().into_owned())),
            Err(e) if e.raw_os_error() == Some(22) => Reply::Link(None), // EINVAL: no link
            Err(e) => Reply::Error(reason(&e)),
        },
        Op::Open { .. } | Op::Read { .. } | Op::Write { .. } | Op::Close { .. } => {
            Reply::Error("no files open here".into())
        }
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
