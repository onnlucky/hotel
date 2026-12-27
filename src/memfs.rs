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
    /// a directory whose files are elsewhere (a WebDAV server): the host gets them when a script looks (see wants)
    mount: Option<String>,
    /// directories below it that the host listed
    listed: BTreeSet<String>,
    /// files below it that are there, with their size, but not read yet
    remote: BTreeMap<String, usize>,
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

/// see MemFs::wants
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    Names(String),
    File(String),
}

impl MemFs {
    pub fn new() -> MemFs {
        MemFs { next: 2, ..Default::default() }
    }

    pub fn put(&mut self, path: &str, data: Vec<u8>) {
        let path = clean(path);
        self.remote.remove(&path);
        self.files.insert(path, data);
    }

    /// from now on the files below path come from the host, forgetting those it gave before
    pub fn mount(&mut self, path: &str) {
        let path = clean(path);
        let prefix = format!("{}/", path);
        self.files.retain(|k, _| !k.starts_with(&prefix));
        self.dirs.retain(|k| !k.starts_with(&prefix));
        self.dirs.insert(path.clone());
        self.remote.clear();
        self.listed.clear();
        self.mount = Some(path);
    }

    /// what the host has to get before op can be done: the names in a directory (put_dir), or a file (put, or gone)
    pub fn wants(&self, op: &Op) -> Option<Want> {
        let root = self.mount.as_ref()?;
        let (path, inside, read) = match op {
            Op::Stat { path } | Op::Mkdir { path } | Op::Rmdir { path } | Op::Unlink { path } => (path, false, false),
            Op::ListDir { path } => (path, true, false),
            Op::ReadFile { path } => (path, false, true),
            Op::Open { path, flags } => (path, false, flags & open_flags::TRUNC == 0),
            Op::Rename { from, .. } => (from, false, true),
            _ => return None,
        };
        let path = clean(path);
        if path != *root && !path.starts_with(&format!("{}/", root)) {
            return None;
        }
        // the directories from the root to it, as far as they exist
        let ends = path[root.len()..].match_indices('/').map(|(i, _)| root.len() + i).chain(inside.then_some(path.len()));
        for end in ends {
            let dir = &path[..end];
            if !self.is_dir(dir) {
                return None;
            }
            if !self.listed.contains(dir) {
                return Some(Want::Names(dir.to_string()));
            }
        }
        (read && self.remote.contains_key(&path)).then_some(Want::File(path))
    }

    /// what is in a directory, as the host found it: name, and the size of a file or None for a directory
    pub fn put_dir(&mut self, path: &str, entries: Vec<(String, Option<usize>)>) {
        let path = clean(path);
        for (name, size) in entries {
            let at = format!("{}/{}", path, name);
            match size {
                Some(size) if !self.files.contains_key(&at) => {
                    self.remote.insert(at, size);
                }
                Some(_) => {}
                None => {
                    self.dirs.insert(at);
                }
            }
        }
        self.listed.insert(path);
    }

    /// a file the host could not get
    pub fn gone(&mut self, path: &str) {
        self.remote.remove(&clean(path));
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
        if let Some(size) = self.remote.get(path) {
            return Some(info(S_IFREG | 0o644, *size));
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
                for k in self.files.keys().map(|k| k.as_str()).chain(self.dirs.iter().map(|d| d.as_str())).chain(self.remote.keys().map(|k| k.as_str())) {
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
            Op::Unlink { path } => match (self.files.remove(&clean(path)), self.remote.remove(&clean(path))) {
                (Some(_), _) | (_, Some(_)) => Reply::Done,
                _ => Reply::Error("No such file or directory".into()),
            },
            Op::Open { path, flags } => {
                let path = clean(path);
                // (one that is only truncated was not read)
                let exists = self.remote.remove(&path).is_some() || self.files.contains_key(&path);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(path: &str) -> Op {
        Op::Stat { path: path.into() }
    }
    fn read(path: &str) -> Op {
        Op::ReadFile { path: path.into() }
    }

    #[test]
    fn a_mount_asks_for_what_it_needs() {
        let mut fs = MemFs::new();
        fs.mount("/files");
        assert_eq!(fs.wants(&stat("/home/x")), None);
        assert_eq!(fs.wants(&stat("/files")), None);
        assert_eq!(fs.wants(&stat("/files/src/a.tl")), Some(Want::Names("/files".into())));
        fs.put_dir("/files", vec![("src".into(), None), ("b.txt".into(), Some(3))]);
        assert_eq!(fs.wants(&stat("/files/none/a.tl")), None);
        assert_eq!(fs.wants(&stat("/files/b.txt")), None);
        assert!(matches!(fs.execute(&stat("/files/b.txt")), Reply::Stat(Some(s)) if s.size == 3));
        assert_eq!(fs.wants(&stat("/files/src/a.tl")), Some(Want::Names("/files/src".into())));
        assert_eq!(fs.wants(&Op::ListDir { path: "/files/src".into() }), Some(Want::Names("/files/src".into())));
        assert_eq!(fs.wants(&read("/files/b.txt")), Some(Want::File("/files/b.txt".into())));
        fs.put("/files/b.txt", b"abc".to_vec());
        assert_eq!(fs.wants(&read("/files/b.txt")), None);
        assert!(matches!(fs.execute(&read("/files/b.txt")), Reply::Bytes(b) if b == b"abc"));
        // again from the start
        fs.mount("/files");
        assert_eq!(fs.wants(&read("/files/b.txt")), Some(Want::Names("/files".into())));
    }

    #[test]
    fn a_file_that_is_gone_or_replaced_is_not_asked_for() {
        let mut fs = MemFs::new();
        fs.mount("/files");
        fs.put_dir("/files", vec![("a".into(), Some(1)), ("b".into(), Some(1))]);
        fs.gone("/files/a");
        assert_eq!(fs.wants(&read("/files/a")), None);
        assert!(matches!(fs.execute(&read("/files/a")), Reply::Error(_)));
        let open = Op::Open { path: "/files/b".into(), flags: open_flags::WRONLY | open_flags::TRUNC };
        assert_eq!(fs.wants(&open), None);
        assert!(matches!(fs.execute(&open), Reply::Handle(_)));
        assert_eq!(fs.wants(&read("/files/b")), None);
    }
}
