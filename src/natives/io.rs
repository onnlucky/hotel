// The io natives, on the host interface of host.rs: the
// file system and the network are commands for the host, timers are the VM's own.

use crate::args::Args;
use crate::collections::Object;
use crate::heap::{gc, Gc};
use crate::host::{Op, Reply, StatInfo};
use crate::natives::kinds::Buffer;
use crate::natives::tasks;
use crate::number;
use crate::value::{Str, Value};
use crate::vm::{Delivery, Flow, Vm};

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_io_getenv", io_getenv),
        ("_io_init", tasks::new_queue),
        ("_io_wait", io_wait),
        ("_io_block", io_block),
        ("_Path_stat", path_stat),
        ("_bufferFromFile", buffer_from_file),
        ("_stringFromFile", string_from_file),
        ("time", time),
        ("_host_request", |vm, _| vm.host_next_request()),
        ("_host_reply", host_reply),
    ]);
    install_modules(vm);
}

//. system: what hotel runs on
//. system.exe: the path of the `tl` that runs, or null
//. system.prefix: the directory hotel is installed under
//. system.version: the version of hotel
//. system.platform: the operating system, like "macos", "linux" or "web" in a browser
//. system.cpu: the kind of processor, like "aarch64" or "x86_64"
//. system.wordsize: how many bits a memory address has: 64 or 32
/// the system global: what the host and the build are
pub fn system_object(exe: Option<String>, prefix: &str) -> Value {
    let pairs = vec![
        (Str::sym("prefix"), Value::str(prefix)),
        (Str::sym("exe"), exe.map_or(Value::Null, Value::string)),
        (Str::sym("version"), Value::str(env!("TL_VERSION"))),
        (Str::sym("platform"), Value::str(if cfg!(target_arch = "wasm32") { "web" } else { std::env::consts::OS })),
        (Str::sym("cpu"), Value::str(std::env::consts::ARCH)),
        (Str::sym("wordsize"), Value::Int(usize::BITS as i64)),
    ];
    Value::Object(Object::from_pairs(pairs))
}

fn str_arg(args: &Args, at: usize) -> Option<Str> {
    match args.get(at) {
        Some(Value::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn io_getenv(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a String") };
    match vm.host.env.get(name.as_str()) {
        Some(v) => Value::string(v.clone()).into(),
        None => Value::Null.into(),
    }
}

/// _io_wait(seconds, msg): reply to msg after seconds
fn io_wait(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(msg) = args.get(1).cloned() else { return vm.fail("expect a Message") };
    let Some(sender) = tasks::message_sender(&msg) else { return vm.fail("expect a Message") };
    if vm.refuse_aborted(&msg) {
        return Value::Null.into();
    }
    let s = match args.get(0) {
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Dec(_) | Value::Big(_))) => number::to_f64(v),
        _ => 1.0,
    };
    let background = sender.inner.borrow().background;
    vm.timer_message(s, msg, background);
    Value::Null.into()
}

/// _io_block(queue, main): false to go on, true when nothing is left to do; the io task waits for the
/// host when only an event can make anything happen
fn io_block(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(empty) = args.get(0).and_then(tasks::queue_is_empty) else { return vm.fail("require the queue from init") };
    let main = args.get(1).and_then(|t| tasks::as_task(Some(t)));
    match vm.io_block(empty, main.as_ref()) {
        Some(b) => Value::Bool(b).into(),
        None => Flow::Wait,
    }
}

fn stat_object(s: StatInfo) -> Value {
    let pairs = vec![
        ("dev", s.dev),
        ("ino", s.ino),
        ("mode", s.mode),
        ("nlink", s.nlink),
        ("uid", s.uid),
        ("gid", s.gid),
        ("rdev", s.rdev),
        ("size", s.size),
        ("blksize", s.blksize),
        ("blocks", s.blocks),
        ("atime", s.atime),
        ("mtime", s.mtime),
    ];
    Value::Object(Object::from_pairs(pairs.into_iter().map(|(k, v)| (Str::sym(k), Value::Int(v))).collect()))
}

fn reply_error(vm: &mut Vm, reply: Reply) -> Value {
    match reply {
        Reply::Error(e) => vm.error(e),
        r => vm.error(format!("unexpected reply from the host: {:?}", r)),
    }
}

/// _Path_stat(name): what stat(2) says, all zero when there is nothing
fn path_stat(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a name") };
    let path = vm.host_path(name.as_str());
    vm.host_request(Op::Stat { path }, |vm, reply| -> Delivery {
        match reply {
            Reply::Stat(s) => Ok(stat_object(s.unwrap_or_default())),
            r => Err(reply_error(vm, r)),
        }
    })
}

fn buffer_from_file(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a file name") };
    let path = vm.host_path(name.as_str());
    vm.host_request(Op::ReadFile { path }, |vm, reply| -> Delivery {
        match reply {
            Reply::Bytes(b) => {
                let buf = crate::heap::gc_opaque(Buffer::from_bytes(b));
                Ok(Value::Opaque(buf))
            }
            r => Err(reply_error(vm, r)),
        }
    })
}

fn string_from_file(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(name) = str_arg(args, 0) else { return vm.fail("expected a file name") };
    let path = vm.host_path(name.as_str());
    vm.host_request(Op::ReadFile { path }, |vm, reply| -> Delivery {
        match reply {
            Reply::Bytes(b) => Ok(super::buffers::text_value(super::buffers::without_bom(&b))),
            r => Err(reply_error(vm, r)),
        }
    })
}

/// _host_reply(id, text): the answer to a request of the host (see host.rs)
fn host_reply(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Int(id)) = args.get(0) else { return vm.fail("expected a request id") };
    let text = match args.get(1) {
        Some(Value::Str(s)) => s.to_string(),
        Some(v) => crate::print::tl_str(v),
        None => String::new(),
    };
    vm.host_reply(*id as u64, text);
    Value::Null.into()
}

//. time(object): the time now in seconds since 1970 (a unix timestamp), exact to a microsecond
//. [object] a time object to convert instead, see `localtime`; without a timezone in it, it is local time
//. > start = time(); work(); print "took", time() - start
fn time(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if let Some(v) = args.get(0) {
        return super::time::time_of(vm, &v.clone());
    }
    match now(vm) {
        Ok(t) => number::from_f64_rounded(t, 6, vm.num.rounding).unwrap_or(Value::Float(t)).into(),
        Err(f) => f,
    }
}

/// the current time in seconds; an outside effect, so recorded and replayed when the task has a tape
pub fn now(vm: &mut Vm) -> Result<f64, Flow> {
    let key = Value::sym("time");
    let hit = super::journals::tape_lookup(vm, &key)?;
    Ok(match hit {
        super::journals::Hit::Replay(Value::List(l)) if !l.items.is_empty() => number::to_f64(&l.items[0]),
        hit => {
            let t = (vm.wall_clock)();
            if let super::journals::Hit::Record = hit {
                super::journals::tape_record(vm, key, Value::list(vec![Value::Float(t)]));
            }
            t
        }
    })
}

// ---- modules: compiled code, loaded, linked and run ----

pub fn install_modules(vm: &mut Vm) {
    vm.natives(&[
        ("_env_current", env_current),
        ("_globals", globals),
        ("_vm_get_compiler", vm_get_compiler),
        ("_Module_new", module_new),
        ("_module_links", module_links),
        ("_module_link", module_link),
        ("_module_run", module_run),
        ("_unknown", |_, _| Value::Unknown.into()),
    ]);
}

/// _globals(): a MutableMap of the globals of the VM: its natives and what _install_global added
fn globals(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let mut table = crate::collections::Table::new();
    for (k, v) in vm.globals.iter() {
        table.set(Value::Str(k.clone()), v.clone());
    }
    let m = crate::collections::MMap::new();
    *m.table.borrow_mut() = table;
    Value::MMap(gc(m)).into()
}

/// _env_current(): a MutableMap of all names in scope, the closest first, then the globals
pub fn env_current(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let mut table = crate::collections::Table::new();
    let mut env = vm.stack.iter().rev().find_map(|f| f.as_code()).map(|f| f.env.clone());
    while let Some(e) = env {
        for (name, v) in e.scope().into_iter().rev() {
            let Some(v) = v else { continue };
            if matches!(name, Value::Str(_)) && !table.has(&name) {
                table.set(name, v);
            }
        }
        env = e.parent.clone();
    }
    let globals: Vec<(Value, Value)> = vm.globals.iter().map(|(k, v)| (Value::Str(k.clone()), v.clone())).collect();
    for (k, v) in globals {
        if !table.has(&k) {
            table.set(k, v);
        }
    }
    let m = crate::collections::MMap::new();
    *m.table.borrow_mut() = table;
    Value::MMap(gc(m)).into()
}

/// _vm_get_compiler(): the compiled compiler, as a Buffer
fn vm_get_compiler(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let Some(c) = vm.compiler.clone() else { return vm.fail("this VM has no compiler") };
    let buf = crate::heap::gc_opaque(Buffer::from_bytes(c.to_vec()));
    Value::Opaque(buf).into()
}

fn buffer_bytes(v: Option<&Value>) -> Option<Vec<u8>> {
    match v? {
        Value::Opaque(o) => o.downcast_ref::<Buffer>().map(|b| b.bytes()),
        _ => None,
    }
}

/// _Module_new(buffer, name, link): load compiled code; link is the frame it was compiled to continue from, if any
fn module_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(bytes) = buffer_bytes(args.get(0)) else { return vm.fail("require a buffer as args[1]") };
    let name = str_arg(args, 1).unwrap_or_else(Str::empty);
    let link = super::frames::frame_of(args.get(2));
    match crate::code::load_module(&bytes, name) {
        Ok(m) if !super::frames::continues(&m, link.as_deref()) => vm.fail("this code continues from another frame"),
        Ok(m) => Value::Module(m).into(),
        Err(e) => vm.fail(format!("invalid bytecode: {}", e)),
    }
}

fn module_of(v: Option<&Value>) -> Option<Gc<crate::code::Module>> {
    match v? {
        Value::Module(m) => Some(m.clone()),
        _ => None,
    }
}

fn module_links(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = module_of(args.get(0)) else { return vm.fail("require a module") };
    Value::list(m.links.iter().map(|l| Value::Str(l.clone())).collect()).into()
}

/// _module_link(module, values): what each link of the module is
fn module_link(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = module_of(args.get(0)) else { return vm.fail("expect a module as args[1]") };
    let Some(Value::List(links)) = args.get(1) else { return vm.fail("expect a list as args[2]") };
    if links.items.len() != m.links.len() {
        return vm.fail("arg[2].size != module.links.size");
    }
    *m.linked.borrow_mut() = links.items.clone();
    Value::Module(m).into()
}

/// _module_run(module, args, task, frame): run the body of a module, here or in a new task
fn module_run(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(m) = module_of(args.get(0)) else { return vm.fail("run requires a module") };
    let mut call = match args.get(1) {
        None | Some(Value::Null) => Args::new(Value::Null, vec![]),
        Some(Value::Args(a)) => (**a).clone(),
        Some(Value::List(l)) => Args::new(Value::Null, l.items.clone()),
        Some(v) => return vm.fail(format!("require an Args or List as args[2], not: {}", crate::print::tl_str(v))),
    };
    if let Some(f) = super::frames::frame_of(args.get(3)) {
        if f.ran.replace(true) {
            return vm.fail("cannot reuse frames");
        }
        return match args.get(2) {
            None | Some(Value::Null) => vm.push_frame_value(&f),
            Some(Value::Opaque(o)) => {
                let Some(task) = crate::vm::downcast_opaque::<crate::task::Task>(o) else { return vm.fail("expected a Task") };
                vm.start_task(&task, crate::task::Start::Frame(f));
                Value::Null.into()
            }
            Some(_) => vm.fail("expected a Task"),
        };
    }
    call.fn_ = Value::Closure(gc(crate::code::Closure { code: m.body.clone(), env: None }));
    call.target = None;
    call.method = None;
    match args.get(2) {
        None | Some(Value::Null) => Flow::Call(gc(call)),
        Some(Value::Opaque(o)) => {
            let Some(task) = crate::vm::downcast_opaque::<crate::task::Task>(o) else { return vm.fail("expected a Task") };
            if task.state.get() != crate::task::TaskState::Init {
                return vm.fail("cannot reuse a task");
            }
            vm.start_task(&task, crate::task::Start::Call(gc(call)));
            Value::Null.into()
        }
        Some(_) => vm.fail("expected a Task"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::heap::{collect, gc_opaque, Trace};
    use crate::vm::Opaque;

    struct DropFlag(Rc<Cell<bool>>);
    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    impl Opaque for DropFlag {
        fn kind_name(&self) -> &'static str {
            "DropFlag"
        }
        fn to_text(&self, _: &Value) -> String {
            "<DropFlag>".into()
        }
    }
    impl Trace for DropFlag {
        const MAY_CYCLE: bool = false;
    }

    #[test]
    fn module_new_does_not_leak_modules_on_vm() {
        let mut vm = Vm::new();
        let dropped = Rc::new(Cell::new(false));
        {
            let buf = super::super::buffers::buffer_value(Buffer::from_bytes(include_bytes!("../boot/init.tlb").to_vec()));
            let args = gc(Args::new(Value::Null, vec![buf, Value::str("<eval>")]));
            let Flow::Value(Value::Module(m)) = module_new(&mut vm, &args) else {
                panic!("expected Module from _Module_new");
            };
            m.linked.borrow_mut().push(Value::Opaque(gc_opaque(DropFlag(dropped.clone()))));
        }
        collect();
        assert!(dropped.get(), "module loaded via _Module_new was pinned by Vm and leaked");
    }
}
