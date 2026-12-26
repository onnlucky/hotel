// Processes (_io_launch and Child), on the host interface of host.rs: a host
// that can (HostInfo::processes) starts them with Op::Launch; their stdin, stdout and stderr are
// Files over host handles, and their end comes as the reply to an Op::Wait sent when they start.

use std::cell::{Cell, RefCell};

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::host::{Op, Reply};
use crate::task::Task;
use crate::value::Value;
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

use super::files::file_value;

pub struct Child {
    pid: i64,
    stdin: Value,
    stdout: Value,
    stderr: Value,
    /// its exit code, once it ended
    exit: Cell<Option<i64>>,
    /// the tasks in wait, and whether each counts as an event
    waiters: RefCell<Vec<(Gc<Task>, bool)>>,
    /// the command that waits for its end
    wait_id: Cell<u64>,
}

impl Child {
    /// task does not wait for the end any more; whether it counted as an event, None when it did not wait
    pub fn stop_waiting(&self, task: &Gc<Task>) -> Option<bool> {
        let mut waiters = self.waiters.borrow_mut();
        let at = waiters.iter().position(|(t, _)| Gc::ptr_eq(t, task))?;
        Some(waiters.remove(at).1)
    }
}

/// the end of a process: the tasks in wait go on
pub fn child_ended(vm: &mut Vm, c: &Child, reply: Reply) {
    let code = match reply {
        Reply::Exit(code) => code,
        _ => -1,
    };
    c.exit.set(Some(code));
    let waiters: Vec<(Gc<Task>, bool)> = c.waiters.borrow_mut().drain(..).collect();
    for (t, counted) in waiters {
        vm.event_done(counted);
        vm.ready(&t, Ok(Value::Int(code)));
    }
}

impl Opaque for Child {
    fn kind_name(&self) -> &'static str {
        "Child"
    }
    fn to_text(&self, _v: &Value) -> String {
        format!("<Child@{}>", self.pid)
    }
}

pub fn install(vm: &mut Vm) {
    vm.natives(&[("_io_launch", io_launch)]);
    super::kinds::install_kind(vm, "Child", super::tables::K_CHILD);
    vm.natives(&[("_io_getpid", io_getpid), ("_io_procname", io_procname)]);
}

fn io_getpid(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Int(vm.host.info.pid).into()
}

fn io_procname(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::string(vm.host.info.procname.clone()).into()
}

fn child_of(args: &Args) -> Option<Gc<Child>> {
    match args.target.as_ref()? {
        Value::Opaque(o) => downcast_opaque::<Child>(o),
        _ => None,
    }
}

fn bool_or(v: Option<&Value>, or: bool) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Undef(_)) => or,
        Some(v) => v.truthy(),
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.to_string()),
        _ => None,
    }
}

/// _io_launch(cwd, argv, in=true, out=true, err=true, joinerr=false, env, resetenv=false): start a
/// process; a Child
pub fn io_launch(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if !vm.host.info.processes {
        return vm.fail("cannot run processes here: this platform has none");
    }
    let Some(cwd) = args.get(0).and_then(text) else { return vm.fail("expected a String as cwd") };
    let Some(Value::List(list)) = args.get(1) else { return vm.fail("expected a List") };
    let mut argv = vec![];
    for a in list.items.iter() {
        match text(a) {
            Some(a) => argv.push(a),
            None => return vm.fail("expected a String as arg"),
        }
    }
    let mut env = vec![];
    match args.get(6) {
        None | Some(Value::Null) | Some(Value::Undef(_)) | Some(Value::Bool(false)) => {}
        Some(Value::Object(o)) => {
            for (k, v) in o.pairs() {
                let Some(v) = text(&v) else { return vm.fail("expected only Strings in the environment map") };
                env.push((k.to_string(), v));
            }
        }
        Some(Value::Map(m)) => {
            for (k, v) in m.table.entries.iter() {
                let (Some(k), Some(v)) = (text(k), text(v)) else {
                    return vm.fail("expected only Strings in the environment map");
                };
                env.push((k, v));
            }
        }
        Some(_) => return vm.fail("environment must be a map"),
    }
    let op = Op::Launch {
        cwd,
        argv,
        env,
        reset_env: bool_or(args.get(7), false),
        stdin: bool_or(args.get(2), true),
        stdout: bool_or(args.get(3), true),
        stderr: bool_or(args.get(4), true),
        join_err: bool_or(args.get(5), false),
    };
    vm.host_request(op, |vm, reply| match reply {
        Reply::Launched { process, pid, stdin, stdout, stderr } => {
            let child = gc(Child {
                pid,
                stdin: file_value(vm, stdin),
                stdout: file_value(vm, stdout),
                stderr: file_value(vm, stderr),
                exit: Cell::new(None),
                waiters: RefCell::new(vec![]),
                wait_id: Cell::new(0),
            });
            // its end, whether anybody waits for it or not (isRunning)
            child.wait_id.set(vm.host_process(process, child.clone()));
            Ok(Value::Opaque(child.into_opaque()))
        }
        Reply::Unsupported => Err(vm.error("cannot run processes here: this platform has none")),
        Reply::Error(e) => Err(vm.error(format!("child exec: failed: {}", e))),
        _ => Err(vm.error("child exec: failed")),
    })
}

/// wait: wait until the process ended; its exit code
pub fn child_wait(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(c) = child_of(args) else { return vm.fail("expected a Child") };
    if let Some(code) = c.exit.get() {
        return Value::Int(code).into();
    }
    if vm.nested > 0 {
        return vm.fail("a task cannot wait inside a native call");
    }
    let counted = vm.event_wait();
    c.waiters.borrow_mut().push((vm.task.clone(), counted));
    vm.task.awaits.set(c.wait_id.get());
    let _ = vm.wait_for(None);
    Flow::Wait
}

pub fn child_running(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(c) = child_of(args) else { return vm.fail("expected a Child") };
    Value::Bool(c.exit.get().is_none()).into()
}

pub fn child_in(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(c) = child_of(args) else { return vm.fail("expected a Child") };
    c.stdin.clone().into()
}

pub fn child_out(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(c) = child_of(args) else { return vm.fail("expected a Child") };
    c.stdout.clone().into()
}

pub fn child_err(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(c) = child_of(args) else { return vm.fail("expected a Child") };
    c.stderr.clone().into()
}

impl crate::heap::Trace for Child {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.value(&self.stdin);
        t.value(&self.stdout);
        t.value(&self.stderr);
        if let Ok(w) = self.waiters.try_borrow() {
            w.iter().for_each(|(task, _)| t.gc(task));
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut w) = self.waiters.try_borrow_mut() {
            w.clear();
        }
    }
}

// ---- what the process is: host and domain name, resource use, exec ----

pub fn install_system(vm: &mut Vm) {
    vm.natives(&[
        ("_io_gethostname", io_gethostname),
        ("_io_getdomainname", io_getdomainname),
        ("_io_getrusage", io_getrusage),
        ("_io_exec", io_exec),
    ]);
}

#[cfg(unix)]
fn name_of(what: &str, f: unsafe extern "C" fn(*mut libc::c_char, libc::size_t) -> libc::c_int) -> Result<String, String> {
    let mut buf = [0u8; 256];
    if unsafe { f(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) } != 0 {
        return Err(format!("{} '{}'", what, std::io::Error::last_os_error()));
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Ok(String::from_utf8_lossy(&buf[..end]).into_owned())
}

fn io_gethostname(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    #[cfg(unix)]
    return match name_of("gethostname", libc::gethostname) {
        Ok(n) => Value::string(n).into(),
        Err(e) => vm.fail(e),
    };
    #[cfg(windows)]
    return match std::env::var("COMPUTERNAME") {
        Ok(n) => Value::string(n).into(),
        Err(_) => Value::string(String::new()).into(),
    };
    #[cfg(not(any(unix, windows)))]
    return vm.fail("gethostname: not on this platform");
}

#[cfg(unix)]
extern "C" {
    // in the C library on macOS and Linux, not declared by the libc crate for all of them
    fn getdomainname(name: *mut libc::c_char, len: libc::c_int) -> libc::c_int;
}

fn io_getdomainname(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        if unsafe { getdomainname(buf.as_mut_ptr() as *mut libc::c_char, buf.len() as libc::c_int) } != 0 {
            return vm.fail(format!("getdomainname '{}'", std::io::Error::last_os_error()));
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Value::string(String::from_utf8_lossy(&buf[..end]).into_owned()).into()
    }
    #[cfg(not(unix))]
    return vm.fail("getdomainname: not on this platform");
}

/// _io_getrusage: {cpu, mem, pid, gcs, gcmem}: cpu seconds, the most memory used (as getrusage
/// counts it), the process id, and the cycle collections; gcmem is 0, there is no collected heap
fn io_getrusage(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    use crate::collections::Object;
    use crate::value::sym;
    #[cfg(unix)]
    let (cpu, mem, pid) = {
        let mut use_: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut use_) };
        (use_.ru_utime.tv_sec as i64 + use_.ru_stime.tv_sec as i64, use_.ru_maxrss as i64, std::process::id() as i64)
    };
    #[cfg(not(unix))]
    let (cpu, mem, pid) = (0, 0, _vm.host.info.pid);
    let gcs = crate::heap::stats().collections as i64;
    Value::Object(Object::from_pairs(vec![
        (sym("cpu"), Value::Int(cpu)),
        (sym("mem"), Value::Int(mem)),
        (sym("pid"), Value::Int(pid)),
        (sym("gcs"), Value::Int(gcs)),
        (sym("gcmem"), Value::Int(0)),
    ]))
    .into()
}

/// _io_exec(argv...): replace this process with argv[1] (found on PATH), in the current directory
fn io_exec(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let mut argv = vec![];
    for v in args.positional() {
        match v {
            Value::Str(s) => argv.push(s.as_str().to_string()),
            _ => return vm.fail("expected a String"),
        }
    }
    let cwd = vm.cwd();
    if !crate::host::is_abs_path(&cwd) {
        return vm.fail("exec: invalid cwd");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let Some((cmd, rest)) = argv.split_first() else { return vm.fail("expected a String") };
        vm.flush();
        let e = std::process::Command::new(cmd).args(rest).current_dir(&cwd).exec();
        vm.fail(format!("oeps: {}", e))
    }
    #[cfg(windows)]
    {
        let Some((cmd, rest)) = argv.split_first() else { return vm.fail("expected a String") };
        vm.flush();
        match std::process::Command::new(cmd).args(rest).current_dir(&cwd).status() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(e) => vm.fail(format!("oeps: {}", e)),
        }
    }
    #[cfg(not(any(unix, windows)))]
    return vm.fail("exec: not on this platform");
}
