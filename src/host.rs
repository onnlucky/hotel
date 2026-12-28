// The host interface: how the VM is driven from outside without ever blocking.
//
// A browser (wasm, on the main thread) cannot block, so the VM never waits itself. The host calls
// `run(budget)`, which runs tasks for at most budget seconds and says what is next (RunState):
//
//   Ready         there is more to run: call run again (after letting the browser draw)
//   Wait(due)     every task waits: for the timer due at `due` (the clock's time), and/or for the
//                 commands taken with `take_commands`; call run again when the timer is due or
//                 after `complete` of a command
//   Done          the main task is done, its result is in `result()`
//
// The outside effects are commands (Command): the task that needs one waits until the host calls
// `complete(id, reply)`. The host may complete a command right away (a file system on
// localStorage) or later (fetch). Output goes to `take_output`.
//
// Files are handles the host gives out (Open); 0, 1 and 2 are stdin, stdout and stderr. What is
// written to 1 goes to `take_output` (in order with print); reading and writing anything else are
// commands. A host may still have Write and Close commands to do after run says Done.
//
// What a host can do differs: a browser cannot run processes, Windows has no signals. A host says
// what it can and what it is in HostInfo (Vm::host.info) before the VM runs; a command it cannot do
// gets Reply::Unsupported. Natives check the info first, so a script gets a clear error.
//
// Requests: a host can ask a script things (the browser editor asks the editor's handlers, see
// modules/live/server.tl). `request(url, body)` queues one; the script takes them with
// _host_request() (waiting while there are none) and answers with _host_reply(id, text), which
// the host gets from `take_replies`.
//
// Timers are the VM's own: io.wait sends "wait" to the io loop of io.tl,
// whose _io_wait sets a timer here and whose _io_block hands control to the host when it has
// nothing else to do.

use std::collections::{BinaryHeap, HashMap};

use crate::heap::Gc;
use crate::task::{Task, TaskState};
use crate::value::Value;
use crate::vm::{Delivery, Vm};

/// what the host is to do next, see the top of this file
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RunState {
    Ready,
    Wait(Option<f64>),
    Done,
}

/// an outside effect for the host to do; the task that asked for it waits for `complete`
#[derive(Debug, Clone)]
pub struct Command {
    pub id: u64,
    pub op: Op,
}

#[derive(Debug, Clone)]
pub enum Op {
    /// what is at path (absolute): Reply::Stat
    Stat { path: String },
    /// the bytes of a file: Reply::Bytes, or Reply::Error
    ReadFile { path: String },
    /// replace a file with bytes: Reply::Done, or Reply::Error
    WriteFile { path: String, bytes: Vec<u8> },
    /// open a file, flags are open_flags: Reply::Handle, or Reply::Error (the reason only, as
    /// strerror gives it: "No such file or directory")
    Open { path: String, flags: i64 },
    /// the next bytes of a handle, as many as there are now: Reply::Bytes, empty at the end
    Read { handle: u64 },
    /// write all bytes to a handle: Reply::Done. A host that has to wait to write the rest says Reply::Wrote
    /// each time some of it went out
    Write { handle: u64, bytes: Vec<u8> },
    /// nobody waits any more for the Read, Accept or RecvFrom of a handle: when it is still waiting, it
    /// gets Reply::Cancelled. A host that cannot take it back does nothing, its reply comes later
    CancelRead { handle: u64 },
    /// nobody waits any more for the reply of a command: when it was not started yet (a Resolve in the
    /// queue) it gets Reply::Cancelled. A host may do nothing
    Cancel { command: u64 },
    /// nobody waits any more for the reply of a Write: when not all of it is out yet, it gets Reply::Cancelled and the
    /// handle is closed, as what is written after it would be in the middle of it
    CancelWrite { handle: u64 },
    /// close a handle; nobody waits for the reply. What still waits for the handle gets its reply, a Write an error
    Close { handle: u64 },
    /// the names in a directory: Reply::Names
    ListDir { path: String },
    /// make a directory: Reply::Done
    Mkdir { path: String },
    /// remove an empty directory: Reply::Done
    Rmdir { path: String },
    /// remove a file: Reply::Done
    Unlink { path: String },
    /// rename a file or directory (both paths absolute): Reply::Done
    Rename { from: String, to: String },
    /// where a symbolic link points: Reply::Link, None when path is no link
    Readlink { path: String },
    /// start a process: argv[0] is found on PATH, in directory cwd; env is added to the
    /// environment of the VM (to an empty one when reset_env). Each of stdin, stdout and stderr is
    /// a pipe when asked for, else empty (reads end at once, writes go nowhere); join_err writes
    /// stderr to stdout. Reply::Launched, or Reply::Error
    Launch {
        cwd: String,
        argv: Vec<String>,
        env: Vec<(String, String)>,
        reset_env: bool,
        stdin: bool,
        stdout: bool,
        stderr: bool,
        join_err: bool,
    },
    /// wait until a process of Launch has ended: Reply::Exit
    Wait { process: u64 },
    /// resolve a host name to an IP address: Reply::Link (Some(ip) or None) or Reply::Error
    Resolve { host: String },
    /// connect a non-blocking TCP socket to (address, port): Reply::Handle or Reply::Error
    Connect { address: String, port: u16 },
    /// connect a Unix domain socket: Reply::Handle or Reply::Error / Unsupported
    ConnectUnix { path: String, dgram: bool },
    /// listen for TCP connections: Reply::Handle or Reply::Error
    Listen { host: Option<String>, port: u16, backlog: i32 },
    /// accept a connection on a listening socket: Reply::Handle (or Done when closed) or Reply::Error
    Accept { handle: u64 },
    /// open a UDP socket: Reply::Handle or Reply::Error
    Udp { host: Option<String>, port: Option<u16>, broadcast: bool },
    /// send a UDP datagram: Reply::Done or Reply::Error
    SendTo { handle: u64, host: String, port: u16, bytes: Vec<u8> },
    /// receive a UDP datagram: Reply::Datagram (or Done when closed) or Reply::Error
    RecvFrom { handle: u64 },
    /// local (peer=false) or peer (peer=true) IP and port of a socket: Reply::Addr or Reply::Error
    SocketAddr { handle: u64, peer: bool },
    /// half-close the write side of a socket; nobody waits for the reply
    ShutdownWrite { handle: u64 },
    /// terminal control on a file handle: Reply::Bool, Reply::TtySize, Reply::Done or Unsupported
    Tty { handle: u64, op: TtyOp },
}

#[derive(Debug, Clone)]
pub enum TtyOp {
    IsTty,
    SetRaw,
    Restore,
    EchoOff,
    EchoOn,
    Size,
    Setup { rate: i64, bytesize: i64, parity: i64, stopbits: i64 },
}

/// the flags of Op::Open (the values of macOS, as io.tl has them)
pub mod open_flags {
    pub const RDONLY: i64 = 0;
    pub const WRONLY: i64 = 1;
    pub const RDWR: i64 = 2;
    pub const ACCMODE: i64 = 3;
    pub const APPEND: i64 = 0x8;
    pub const CREAT: i64 = 0x200;
    pub const TRUNC: i64 = 0x400;
    pub const EXCL: i64 = 0x800;
}

/// what a host found for a command
#[derive(Debug, Clone)]
pub enum Reply {
    /// None: nothing at that path
    Stat(Option<StatInfo>),
    Bytes(Vec<u8>),
    Handle(u64),
    Names(Vec<String>),
    Link(Option<String>),
    Done,
    /// part of a Write went out: not its reply yet, that one still comes
    Wrote,
    /// what went wrong, as strerror says it
    Error(String),
    /// a process started: its handle for Wait, its pid, and the handles of its stdin, stdout and
    /// stderr
    Launched { process: u64, pid: i64, stdin: u64, stdout: u64, stderr: u64 },
    /// how a process ended: its exit code (128 + the signal when a signal ended it)
    Exit(i64),
    /// local or peer IP address and port of a socket
    Addr { ip: String, port: u16 },
    /// a received UDP datagram
    Datagram { bytes: Vec<u8>, ip: String, port: u16 },
    /// boolean reply (e.g. tty ops)
    Bool(bool),
    /// terminal dimensions (cols, rows)
    TtySize { cols: i64, rows: i64 },
    /// a read ended by CancelRead that took nothing, or a command that was not started
    Cancelled,
    /// this host cannot do that
    Unsupported,
}

/// what the host is and can do (see the top of this file); a host sets Vm::host.info before
/// running the VM
#[derive(Debug, Clone)]
pub struct HostInfo {
    /// the process id of the VM, 0 where there is none
    pub pid: i64,
    /// the name the VM runs as (_io_procname)
    pub procname: String,
    /// it can run processes (Op::Launch, Op::Wait)
    pub processes: bool,
}

impl Default for HostInfo {
    fn default() -> HostInfo {
        HostInfo { pid: 0, procname: "tl".into(), processes: false }
    }
}

/// as stat(2) gives it; a host without some of these gives 0
#[derive(Debug, Clone, Default)]
pub struct StatInfo {
    pub dev: i64,
    pub ino: i64,
    pub mode: i64,
    pub nlink: i64,
    pub uid: i64,
    pub gid: i64,
    pub rdev: i64,
    pub size: i64,
    pub blksize: i64,
    pub blocks: i64,
    pub atime: i64,
    pub mtime: i64,
}

/// turns the reply of a command into what the waiting task gets
pub type Convert = Box<dyn FnOnce(&mut Vm, Reply) -> Delivery>;

enum Waiter {
    /// a task that waits in a native
    Task(Gc<Task>, Convert),
    /// the end of a process (holds only ChildState so dropping Child still closes its pipes)
    Process(Gc<crate::natives::process::ChildState>),
    /// nobody any more, its task was aborted: what the reply opened is closed
    Nobody,
    /// a read (true) or write of a stream (natives/files.rs)
    Stream(Gc<crate::natives::files::Stream>, bool),
    /// a write of a stream whose task was aborted
    Cancelled(Gc<crate::natives::files::Stream>),
}

/// a message of io.tl's io loop to reply to with null when its time comes
struct Timer {
    message: Value,
    counts: bool,
}

/// when a timer is due; the first in a heap is the one due first, of those the one set first
struct Due(f64, u64);

impl Ord for Due {
    fn cmp(&self, o: &Due) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Due {
    fn partial_cmp(&self, o: &Due) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl PartialEq for Due {
    fn eq(&self, o: &Due) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Due {}

/// timers by id. One that is cancelled leaves its Due in the heap; the first of the heap is always a
/// timer that is there
struct Timers<T> {
    heap: BinaryHeap<Due>,
    timers: HashMap<u64, T>,
}

impl<T> Default for Timers<T> {
    fn default() -> Timers<T> {
        Timers { heap: BinaryHeap::new(), timers: HashMap::new() }
    }
}

impl<T> Timers<T> {
    fn is_empty(&self) -> bool {
        self.timers.is_empty()
    }
    fn add(&mut self, due: f64, id: u64, timer: T) {
        self.heap.push(Due(due, id));
        self.timers.insert(id, timer);
    }
    fn next(&self) -> Option<f64> {
        self.heap.peek().map(|d| d.0)
    }
    /// take the first timer that is due
    fn pop(&mut self, now: f64) -> Option<T> {
        if self.next()? > now {
            return None;
        }
        let timer = self.heap.pop().and_then(|d| self.timers.remove(&d.1));
        self.settle();
        timer
    }
    fn cancel(&mut self, id: u64) -> Option<T> {
        let timer = self.timers.remove(&id)?;
        if self.heap.len() > 2 * self.timers.len() + 64 {
            let timers = &self.timers;
            self.heap.retain(|d| timers.contains_key(&d.1));
        }
        self.settle();
        Some(timer)
    }
    fn settle(&mut self) {
        while self.heap.peek().is_some_and(|d| !self.timers.contains_key(&d.1)) {
            self.heap.pop();
        }
    }
}

#[derive(Default)]
pub struct HostState {
    timers: Timers<Timer>,
    commands: Vec<Command>,
    pending: HashMap<u64, (Waiter, bool)>,
    next_id: u64,
    /// the io loop task, when it waits for an event (_io_block)
    io_task: Option<Gc<Task>>,
    /// timers and commands of tasks that are not in the background: while there are any, the io
    /// loop goes on
    events: usize,
    pub env: HashMap<String, String>,
    pub cwd: String,
    pub info: HostInfo,
    /// requests of the host, for _host_request: id, url, body
    requests: std::collections::VecDeque<(u64, String, String)>,
    /// the task waiting in _host_request, and whether it counts as an event
    request_waiter: Option<(Gc<Task>, bool)>,
    replies: Vec<(u64, String)>,
    next_request: u64,
    /// tasks that threw while nobody waited for them (non-owning, so cycles can still be collected)
    pub failed: std::collections::VecDeque<(u64, crate::task::TaskWeak)>,
    /// errors of tasks nobody can ask any more: the io loop prints them (_lost_tasks)
    lost: Vec<(Value, Value)>,
    /// what streams that are gone leave to be closed
    pub unused: crate::natives::files::Unused,
    /// a task waits for a write: `run` gives it to the host before the other tasks go on, they may take long
    pub eager: bool,
}

impl Drop for HostState {
    fn drop(&mut self) {
        for (id, w) in self.failed.drain(..) {
            if crate::task::take_dead_failed(id).is_none() {
                if let Some(task) = w.upgrade() {
                    task.failed_tracked.set(false);
                }
            }
        }
    }
}

impl Vm {
    /// run tasks for at most budget seconds (of the clock), see RunState
    pub fn run(&mut self, budget: f64) -> RunState {
        let start = (self.clock)();
        let mut now = start;
        loop {
            let Some(main) = self.main.clone() else { return RunState::Done };
            if main.is_done() {
                return RunState::Done;
            }
            self.fire_timers(now);
            if !self.host.failed.is_empty() {
                self.find_lost();
            }
            self.find_dropped();
            let Some(task) = self.run_q.pop_front() else {
                if self.host.io_task.is_some() || self.host.events > 0 || !self.host.timers.is_empty() || !self.host.pending.is_empty() {
                    return RunState::Wait(self.next_timer());
                }
                if self.wake_scheduler_wait() {
                    continue;
                }
                let e = self.error("deadlock: all tasks wait, and nothing can wake them");
                self.task_done_main(&main, Err(e));
                return RunState::Done;
            };
            if task.state.get() != TaskState::Ready {
                continue; // aborted, or queued twice
            }
            self.run_task_now(task);
            // between tasks no Rust code holds a borrow of a value's cells: free garbage cycles
            crate::heap::collect_if_due();
            crate::natives::canvas::release_dropped(self);
            if self.host.eager {
                return RunState::Ready;
            }
            if budget < f64::INFINITY || !self.host.timers.is_empty() {
                now = (self.clock)();
                if now - start >= budget {
                    return RunState::Ready;
                }
            }
        }
    }

    /// streams that are gone with bytes they held back
    fn find_dropped(&mut self) {
        if self.host.unused.borrow().dropped.is_empty() {
            return;
        }
        let dropped = std::mem::take(&mut self.host.unused.borrow_mut().dropped);
        self.host.lost.extend(dropped.into_iter().map(|e| (Value::string(e), Value::Null)));
        self.wake_io();
    }

    /// which of the failed tasks nobody can ask for their result any more; looks at a few at a time
    #[cold]
    #[inline(never)]
    fn find_lost(&mut self) {
        const MOST: usize = 16;
        for _ in 0..self.host.failed.len().min(MOST) {
            let Some((id, w)) = self.host.failed.pop_front() else { break };
            if let Some(dead) = crate::task::take_dead_failed(id) {
                if let Some(msg) = dead {
                    self.host.lost.push((Value::string(msg), Value::Null));
                }
                continue;
            }
            let Some(task) = w.upgrade() else {
                self.host.failed.push_back((id, w));
                continue;
            };
            if !task.reports() {
                task.failed_tracked.set(false);
                continue;
            }
            // the references of our local upgrade, of the VM to the task that ran last, and of stacks
            let ours = 1 + Gc::ptr_eq(&task, &self.task) as usize + task.stacks.get() as usize;
            if Gc::strong_count(&task) > ours {
                self.host.failed.push_back((id, w));
            } else {
                task.failed_tracked.set(false);
                task.seen.set(true);
                self.host.lost.push(crate::task::task_lost_entry(&task));
            }
        }
        if !self.host.lost.is_empty() {
            self.wake_io();
        }
    }
    /// the errors of tasks whose error nobody got; all: also of those somebody still has
    pub fn take_lost(&mut self, all: bool) -> Vec<(Value, Value)> {
        self.find_dropped();
        let mut lost = std::mem::take(&mut self.host.lost);
        if all {
            let held = self.host.unused.borrow_mut().take_held();
            lost.extend(held.into_iter().map(|e| (Value::string(e), Value::Null)));
            for (id, w) in std::mem::take(&mut self.host.failed) {
                if let Some(dead) = crate::task::take_dead_failed(id) {
                    if let Some(msg) = dead {
                        lost.push((Value::string(msg), Value::Null));
                    }
                    continue;
                }
                if let Some(task) = w.upgrade() {
                    task.failed_tracked.set(false);
                    if task.reports() {
                        task.seen.set(true);
                        lost.push(crate::task::task_lost_entry(&task));
                    }
                }
            }
        }
        lost
    }

    /// the result of the main task, once run says Done
    pub fn result(&self) -> Option<Delivery> {
        self.main.as_ref().and_then(|m| m.inner.borrow().result.clone())
    }

    /// the commands for the host to do; each is answered with `complete`
    pub fn take_commands(&mut self) -> Vec<Command> {
        // first what nothing refers to any more: it may make room for a file one of the others opens
        self.host.eager = false;
        let unused = std::mem::take(&mut self.host.unused.borrow_mut().handles);
        if unused.is_empty() {
            return std::mem::take(&mut self.host.commands);
        }
        let commands = std::mem::take(&mut self.host.commands);
        for handle in unused {
            self.host_send(Op::Close { handle });
        }
        let mut all = std::mem::take(&mut self.host.commands);
        all.extend(commands);
        all
    }

    /// the output written since the last call
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    /// the reply to a command: the task that waits for it can go on
    pub fn complete(&mut self, id: u64, reply: Reply) {
        if let Reply::Wrote = reply {
            if let Some((Waiter::Stream(s, false), _)) = self.host.pending.get(&id) {
                s.wrote((self.clock)());
            }
            return;
        }
        let Some((waiter, counts)) = self.host.pending.remove(&id) else { return };
        if counts {
            self.host.events -= 1;
        }
        match waiter {
            Waiter::Task(task, convert) => {
                let d = convert(self, reply);
                self.ready(&task, d);
            }
            Waiter::Stream(s, read) => crate::natives::files::stream_done(self, &s, read, reply),
            Waiter::Process(child) => crate::natives::process::child_ended(self, &child, reply),
            Waiter::Cancelled(s) => crate::natives::files::write_cancelled(self, &s, reply),
            Waiter::Nobody => match reply {
                Reply::Handle(handle) => self.host_send(Op::Close { handle }),
                Reply::Launched { process, stdin, stdout, stderr, .. } => {
                    for handle in [stdin, stdout, stderr] {
                        self.host_send(Op::Close { handle });
                    }
                    self.host_send(Op::Wait { process });
                }
                _ => {}
            },
        }
        self.wake_io();
    }

    /// ask the script something (see the top of this file); the id its reply comes with
    pub fn request(&mut self, url: &str, body: &str) -> u64 {
        self.host.next_request += 1;
        let id = self.host.next_request;
        let req = (id, url.to_string(), body.to_string());
        match self.host.request_waiter.take() {
            Some((task, counted)) => {
                self.event_done(counted);
                let v = request_value(req);
                self.ready(&task, Ok(v));
            }
            None => self.host.requests.push_back(req),
        }
        id
    }

    /// the replies to requests since the last call: id and text
    pub fn take_replies(&mut self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.host.replies)
    }

    /// _host_request: the next request, [id, url, body]; waits while there is none
    pub fn host_next_request(&mut self) -> crate::vm::Flow {
        if let Some(req) = self.host.requests.pop_front() {
            return request_value(req).into();
        }
        if self.nested > 0 {
            return self.fail("a task cannot wait inside a native call");
        }
        if self.host.request_waiter.is_some() {
            return self.fail("_host_request: another task waits for requests already");
        }
        let counted = self.event_wait();
        self.host.request_waiter = Some((self.task.clone(), counted));
        let _ = self.wait_for(None);
        crate::vm::Flow::Wait
    }

    /// _host_reply(id, text)
    pub fn host_reply(&mut self, id: u64, text: String) {
        self.host.replies.push((id, text));
    }

    /// the clock time the next timer is due, if any
    pub fn next_timer(&self) -> Option<f64> {
        self.host.timers.next()
    }

    /// a native that needs the host: the current task waits for the reply, which convert turns
    /// into its result
    pub fn host_request(&mut self, op: Op, convert: impl FnOnce(&mut Vm, Reply) -> Delivery + 'static) -> crate::vm::Flow {
        if self.nested > 0 {
            return self.fail("a task cannot wait inside a native call");
        }
        self.host.next_id += 1;
        let id = self.host.next_id;
        let counts = !self.task.inner.borrow().background;
        if counts {
            self.host.events += 1;
        }
        self.host.pending.insert(id, (Waiter::Task(self.task.clone(), Box::new(convert)), counts));
        self.host.commands.push(Command { id, op });
        self.task.awaits.set(id);
        let _ = self.wait_for(None);
        crate::vm::Flow::Wait
    }

    /// a command for a stream: its reply goes to files::stream_done; the id of the command. A write always keeps
    /// the program running, a read only while a task that is not in the background waits for it (host_count)
    pub fn host_stream(&mut self, op: Op, stream: Gc<crate::natives::files::Stream>, read: bool) -> u64 {
        self.host.next_id += 1;
        let id = self.host.next_id;
        let counts = !read || stream.has_foreground_reader();
        if counts {
            self.host.events += 1;
        }
        self.host.pending.insert(id, (Waiter::Stream(stream, read), counts));
        self.host.commands.push(Command { id, op });
        id
    }

    /// other tasks wait for a read than when it started: does it keep the io loop going now
    pub fn host_count(&mut self, id: u64, counts: bool) {
        let Some((_, counted)) = self.host.pending.get_mut(&id) else { return };
        match (std::mem::replace(counted, counts), counts) {
            (false, true) => self.host.events += 1,
            (true, false) => self.host.events -= 1,
            _ => {}
        }
    }

    /// wait for the end of a process, which goes to process::child_ended; this does not keep the io loop
    /// going. The id of the command
    pub fn host_process(&mut self, process: u64, child: Gc<crate::natives::process::ChildState>) -> u64 {
        self.host.next_id += 1;
        let id = self.host.next_id;
        self.host.pending.insert(id, (Waiter::Process(child), false));
        self.host.commands.push(Command { id, op: Op::Wait { process } });
        id
    }

    /// the current task waits for an event a native keeps track of itself (a process to end): it
    /// counts as one for the io loop, unless the task is in the
    /// background; event_done when it is over (with what this returned)
    pub fn event_wait(&mut self) -> bool {
        let counts = !self.task.inner.borrow().background;
        if counts {
            self.host.events += 1;
        }
        counts
    }

    pub fn event_done(&mut self, counted: bool) {
        if counted {
            self.host.events -= 1;
        }
    }

    /// a command nobody waits for
    pub fn host_send(&mut self, op: Op) {
        self.host.next_id += 1;
        let id = self.host.next_id;
        self.host.commands.push(Command { id, op });
    }

    /// a timer that replies to a message of the io loop after seconds
    pub fn timer_message(&mut self, seconds: f64, msg: Value, background: bool) {
        self.host.next_id += 1;
        let due = (self.clock)() + seconds.max(0.0);
        if !background {
            self.host.events += 1;
        }
        if let Some(task) = crate::natives::tasks::message_sender(&msg) {
            task.awaits.set(self.host.next_id);
        }
        self.host.timers.add(due, self.host.next_id, Timer { message: msg, counts: !background });
    }

    /// _io_block: false when the io loop should go on, true when nothing is left for it to do,
    /// or None when the io task waits for an event (the host runs, see run)
    pub fn has_pending_io(&self) -> bool {
        self.host.events > 0 || !self.host.timers.is_empty() || !self.host.pending.is_empty()
    }

    ///
    /// The program ends when only background tasks are left, unless its script (main) waits for one of those
    pub fn io_block(&mut self, queue_empty: bool, main: Option<&Gc<Task>>) -> Option<bool> {
        self.io_loop_task = Some(self.task.clone());
        if !queue_empty {
            return Some(false);
        }
        let fg = self.run_q.iter().any(|t| !t.inner.borrow().background);
        let main_waits = main.is_some_and(|t| !t.is_done()) && self.has_pending_io();
        if !fg && self.host.events == 0 && !main_waits {
            if !self.has_scheduler_wait() {
                return Some(true);
            }
            // that task goes on, so the loop does too
            if self.run_q.is_empty() && !self.has_pending_io() {
                self.wake_scheduler_wait();
                return Some(false);
            }
        }
        if !self.run_q.is_empty() {
            return Some(false);
        }
        self.host.io_task = Some(self.task.clone());
        let _ = self.wait_for(None);
        None
    }

    /// reply to the timers that are due
    #[inline]
    fn fire_timers(&mut self, now: f64) {
        if self.host.timers.next().is_some_and(|due| due <= now) {
            self.fire_due(now);
        }
    }
    fn fire_due(&mut self, now: f64) {
        while let Some(t) = self.host.timers.pop(now) {
            self.event_done(t.counts);
            crate::natives::tasks::reply_message(self, &t.message, Ok(Value::Null));
        }
        self.wake_io();
    }

    /// what an aborted task waits for from the host is over: it gets an error, so it unwinds at once,
    /// and what nobody waits for any more does not keep the io loop going. What a read got is there for the
    /// next one who reads; a write that is not all out is cut off, and ends the connection.
    pub fn cancel_wait(&mut self, task: &Gc<Task>) {
        let id = task.awaits.replace(0);
        if let Some(t) = self.host.timers.cancel(id) {
            self.event_done(t.counts);
            self.refuse_message(&t.message);
        } else if let Some((waiter, counts)) = self.host.pending.get_mut(&id) {
            match waiter {
                Waiter::Task(..) => {
                    let counted = std::mem::replace(counts, false);
                    *waiter = Waiter::Nobody;
                    self.event_done(counted);
                    self.ready_aborted(task);
                    self.host_send(Op::Cancel { command: id });
                }
                Waiter::Stream(s, read) => {
                    let (s, read) = (s.clone(), *read);
                    if !read {
                        if !s.stop_writing(task) {
                            return;
                        }
                        let counted = std::mem::replace(counts, false);
                        let handle = s.handle;
                        *waiter = Waiter::Cancelled(s);
                        self.event_done(counted);
                        self.ready_aborted(task);
                        self.host_send(Op::CancelWrite { handle });
                        return self.wake_io();
                    }
                    let Some(message) = s.take_message(task) else { return };
                    self.host_count(id, s.has_foreground_reader());
                    if !s.has_readers() {
                        self.host_send(Op::CancelRead { handle: s.handle });
                    }
                    self.refuse_message(&message);
                }
                Waiter::Process(child) => {
                    let Some(counted) = child.stop_waiting(task) else { return };
                    self.event_done(counted);
                    self.ready_aborted(task);
                }
                Waiter::Cancelled(_) | Waiter::Nobody => return,
            }
        } else if self.host.request_waiter.as_ref().is_some_and(|(t, _)| Gc::ptr_eq(t, task)) {
            let counted = self.host.request_waiter.take().is_some_and(|w| w.1);
            self.event_done(counted);
            self.ready_aborted(task);
        } else {
            let waiting = {
                let mut inner = task.inner.borrow_mut();
                if matches!(inner.waiting, Some(crate::natives::tasks::Waiting::Lock(_))) {
                    None
                } else {
                    inner.waiting.take()
                }
            };
            if let Some(w) = waiting {
                if w.cancel(task) {
                    self.ready_aborted(task);
                }
            }
            return;
        }
        self.wake_io();
    }
    fn ready_aborted(&mut self, task: &Gc<Task>) {
        let err = self.error("Out of quota");
        self.ready(task, Err(err));
    }
    fn refuse_message(&mut self, m: &Value) {
        let err = self.error("Out of quota");
        crate::natives::tasks::reply_message(self, m, Err(err));
    }
    /// a message the io loop only gets to now that its sender was aborted: there is nothing to wait for
    pub fn refuse_aborted(&mut self, m: &Value) -> bool {
        let Some(task) = crate::natives::tasks::message_sender(m) else { return false };
        if task.is_done() {
            return true;
        }
        let aborted = task.inner.borrow().aborted;
        if aborted {
            self.refuse_message(m);
        }
        aborted
    }

    /// an event happened: the io loop goes on
    fn wake_io(&mut self) {
        if let Some(t) = self.host.io_task.take() {
            self.ready(&t, Ok(Value::Bool(false)));
        }
    }

    /// a path relative to the working directory of the VM
    pub fn host_path(&self, name: &str) -> String {
        let cwd = self.cwd();
        if is_abs_path(name) || cwd.is_empty() {
            return name.to_string();
        }
        format!("{}/{}", cwd.trim_end_matches(['/', '\\']), name)
    }

    /// the working directory of the current task (Task.locals.cwd)
    pub fn cwd(&self) -> String {
        match self.locals.as_ref().and_then(|l| l.get_str("cwd")) {
            Some(Value::Str(s)) => s.to_string(),
            _ => self.host.cwd.clone(),
        }
    }

    /// the task locals, made when first asked for
    pub fn task_locals(&mut self) -> Gc<crate::collections::Object> {
        if let Some(l) = &self.locals {
            return l.clone();
        }
        let l = crate::collections::Object::from_pairs(vec![(crate::value::Str::sym("cwd"), Value::string(self.host.cwd.clone()))]);
        self.locals = Some(l.clone());
        l
    }
}

fn request_value((id, url, body): (u64, String, String)) -> Value {
    Value::list(vec![Value::Int(id as i64), Value::string(url), Value::string(body)])
}

/// whether p is an absolute path (POSIX `/...` or Windows `C:\...`, `C:/...`, `\\...`)
pub fn is_abs_path(p: &str) -> bool {
    let b = p.as_bytes();
    if b.first() == Some(&b'/') || b.starts_with(b"\\\\") {
        return true;
    }
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

#[cfg(test)]
mod tests {
    use super::Timers;

    #[test]
    fn timers_go_in_order() {
        let mut t = Timers::default();
        for (id, due) in [(1, 3.0), (2, 1.0), (3, 2.0), (4, 1.0), (5, 0.5)] {
            t.add(due, id, id);
        }
        assert_eq!(t.cancel(5), Some(5));
        assert_eq!(t.cancel(5), None);
        assert_eq!(t.next(), Some(1.0));
        assert_eq!(t.pop(0.9), None);
        let order: Vec<_> = std::iter::from_fn(|| t.pop(2.0)).collect();
        assert_eq!(order, [2, 4, 3]);
        assert_eq!(t.next(), Some(3.0));
        assert_eq!(t.pop(3.0), Some(1));
        assert!(t.is_empty() && t.next().is_none());
    }

    #[test]
    fn cancelled_timers_do_not_pile_up() {
        let mut t = Timers::default();
        t.add(0.0, 0, 0);
        for id in 1..10_000 {
            t.add(id as f64, id, id);
            assert_eq!(t.cancel(id), Some(id));
        }
        assert!(t.heap.len() < 100);
        assert_eq!(t.next(), Some(0.0));
    }
}
