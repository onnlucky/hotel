// A file system in memory: answers the file commands of host.rs, for a host without a file system
// of its own (the browser). The host puts files in it (the modules, the scratch file); a script
// reads and writes them as any other, and they are gone when the page is.
//
// Directories are not kept: a path is a directory when a file is inside it, or one was made.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::host::{open_flags, Op, Reply, StatInfo};

#[derive(Default)]
pub struct MemFs {
    files: BTreeMap<String, Vec<u8>>,
    dirs: BTreeSet<String>,
    /// open handles: the path and where reading is
    open: HashMap<u64, (String, usize)>,
    next: u64,
    /// the time files are made and changed at, as the host says
    pub now: i64,
}

const S_IFDIR: i64 = 0o040000;
const S_IFREG: i64 = 0o100000;

/// a path without . and .. parts, nor a / at its end
fn clean(path: &str) -> String {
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

impl MemFs {
    pub fn new() -> MemFs {
        MemFs { next: 2, ..Default::default() }
    }

    pub fn put(&mut self, path: &str, data: Vec<u8>) {
        self.files.insert(clean(path), data);
    }

    pub fn get(&self, path: &str) -> Option<&Vec<u8>> {
        self.files.get(&clean(path))
    }

    fn is_dir(&self, path: &str) -> bool {
        if path == "/" || self.dirs.contains(path) {
            return true;
        }
        let prefix = format!("{}/", path);
        self.files.range(prefix.clone()..).next().is_some_and(|(k, _)| k.starts_with(&prefix))
            || self.dirs.range(prefix.clone()..).next().is_some_and(|k| k.starts_with(&prefix))
    }

    fn stat(&self, path: &str) -> Option<StatInfo> {
        let info = |mode: i64, size: usize| StatInfo {
            mode,
            size: size as i64,
            nlink: 1,
            ino: 1,
            mtime: self.now,
            atime: self.now,
            ..Default::default()
        };
        if let Some(f) = self.files.get(path) {
            return Some(info(S_IFREG | 0o644, f.len()));
        }
        self.is_dir(path).then(|| info(S_IFDIR | 0o755, 0))
    }

    /// do a command; Unsupported for what is no file system command
    pub fn execute(&mut self, op: &Op) -> Reply {
        match op {
            Op::Stat { path } => Reply::Stat(self.stat(&clean(path))),
            Op::ReadFile { path } => match self.files.get(&clean(path)) {
                Some(f) => Reply::Bytes(f.clone()),
                None => Reply::Error(format!("unable to read file: '{}'", path)),
            },
            Op::WriteFile { path, bytes } => {
                self.put(path, bytes.clone());
                Reply::Done
            }
            Op::Readlink { .. } => Reply::Link(None),
            Op::ListDir { path } => {
                let path = clean(path);
                if !self.is_dir(&path) {
                    return Reply::Error("No such file or directory".into());
                }
                let prefix = if path == "/" { "/".to_string() } else { format!("{}/", path) };
                let mut names: BTreeSet<String> = BTreeSet::new();
                for k in self.files.keys().map(|k| k.as_str()).chain(self.dirs.iter().map(|d| d.as_str())) {
                    if let Some(rest) = k.strip_prefix(&prefix) {
                        if let Some(name) = rest.split('/').next().filter(|n| !n.is_empty()) {
                            names.insert(name.to_string());
                        }
                    }
                }
                Reply::Names(names.into_iter().collect())
            }
            Op::Mkdir { path } => {
                let path = clean(path);
                if self.stat(&path).is_some() {
                    return Reply::Error("File exists".into());
                }
                self.dirs.insert(path);
                Reply::Done
            }
            Op::Rmdir { path } => {
                let path = clean(path);
                if self.files.contains_key(&path) {
                    return Reply::Error("Not a directory".into());
                }
                self.dirs.remove(&path);
                Reply::Done
            }
            Op::Rename { from, to } => {
                let (from, to) = (clean(from), clean(to));
                if let Some(data) = self.files.remove(&from) {
                    self.files.insert(to, data);
                    return Reply::Done;
                }
                if self.dirs.remove(&from) {
                    // the directory and everything under it
                    let prefix = format!("{}/", from.trim_end_matches('/'));
                    let moved = |p: &String| format!("{}/{}", to.trim_end_matches('/'), &p[prefix.len()..]);
                    let files: Vec<String> = self.files.keys().filter(|p| p.starts_with(&prefix)).cloned().collect();
                    for p in files {
                        let data = self.files.remove(&p).unwrap();
                        self.files.insert(moved(&p), data);
                    }
                    let dirs: Vec<String> = self.dirs.iter().filter(|p| p.starts_with(&prefix)).cloned().collect();
                    for p in dirs {
                        self.dirs.remove(&p);
                        self.dirs.insert(moved(&p));
                    }
                    self.dirs.insert(to);
                    return Reply::Done;
                }
                Reply::Error("No such file or directory".into())
            }
            Op::Unlink { path } => match self.files.remove(&clean(path)) {
                Some(_) => Reply::Done,
                None => Reply::Error("No such file or directory".into()),
            },
            Op::Open { path, flags } => {
                let path = clean(path);
                let exists = self.files.contains_key(&path);
                if flags & open_flags::CREAT != 0 && flags & open_flags::EXCL != 0 && exists {
                    return Reply::Error("File exists".into());
                }
                if !exists {
                    if flags & open_flags::CREAT == 0 {
                        return Reply::Error("No such file or directory".into());
                    }
                    self.files.insert(path.clone(), vec![]);
                } else if flags & open_flags::TRUNC != 0 {
                    self.files.insert(path.clone(), vec![]);
                }
                self.next += 1;
                self.open.insert(self.next, (path, 0));
                Reply::Handle(self.next)
            }
            Op::Read { handle } => {
                let Some((path, at)) = self.open.get_mut(handle) else { return Reply::Error("Bad file descriptor".into()) };
                let data = self.files.get(path.as_str()).map_or(&[][..], |f| &f[(*at).min(f.len())..]);
                let n = data.len().min(64 * 1024);
                let bytes = data[..n].to_vec();
                *at += n;
                Reply::Bytes(bytes)
            }
            Op::Write { handle, bytes } => {
                let Some((path, _)) = self.open.get(handle) else { return Reply::Error("Bad file descriptor".into()) };
                self.files.entry(path.clone()).or_default().extend_from_slice(bytes);
                Reply::Done
            }
            Op::Close { handle } => {
                self.open.remove(handle);
                Reply::Done
            }
            Op::ShutdownWrite { .. } => Reply::Done,
            _ => Reply::Unsupported,
        }
    }
}
