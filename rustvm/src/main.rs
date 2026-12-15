// tlr: the hotel interpreter on the Rust VM, as tl is on the C VM.
//
//   tlr [args...]                    boot the built in init, which runs a script, the REPL, ...;
//                                    run from its target dir it uses the modules of its checkout
//   tlr --version                    print the version
//   tlr --init file.tlb [args...]    run file.tlb instead of the built in init, as `tl --init` does
//   tlr --disasm file.tlb            print the bytecode of a module
//   tlr --links file.tlb             print the globals a module needs
//   tlr --missing file.tlb           print the globals a module needs that the VM does not have
//   tlr --parse file.tl              print the parse tree of a hotel source

use std::process::exit;

use hotel::args::Args;
use hotel::code::{disasm, load_module};
use hotel::heap::gc;
use hotel::print;
use hotel::value::{Str, Value};
use hotel::vm::Vm;

/// the compiled init and compiler, as the C tl has them built in (build.rs)
const INIT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/init.tlb"));
const COMPILER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/compiler.tlb"));

/// a parse tree as hotel's toString writes it
fn code_of(v: &Value) -> String {
    match v {
        Value::Str(s) => format!("\"{}\"", print::escape(s.as_str(), false).replace("\\$", "$")),
        Value::List(l) => format!("[{}]", l.items.iter().map(code_of).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => {
            let mut pairs = o.pairs();
            pairs.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
            format!("{{{}}}", pairs.iter().map(|(k, v)| format!("{}={}", k.as_str(), code_of(v))).collect::<Vec<_>>().join(", "))
        }
        v if v.is_undef() => "UNDEFINED".into(),
        v => print::tl_str(v),
    }
}

fn usage() -> ! {
    eprintln!("usage: tlr [args...] | --init file.tlb [args...] | --disasm file.tlb | --links file.tlb");
    exit(2)
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    hotel::heap::set_log(std::env::var_os("HOTEL_GC_LOG").is_some());
    match argv.get(1).map(String::as_str) {
        Some("--version") => println!("hotel language interpreter, version {}", env!("TL_VERSION")),
        Some(mode @ ("--parse" | "--disasm" | "--links" | "--missing")) => match argv.get(2) {
            Some(file) => tool(mode, file),
            None => usage(),
        },
        Some("--init") => {
            let Some(file) = argv.get(2) else {
                eprintln!("no init file");
                exit(1)
            };
            let buf = std::fs::read(file).unwrap_or_else(|e| {
                eprintln!("unable to load: {}: {}", file, e);
                exit(1)
            });
            // the compiler next to the boot file, else the built in one
            let compiler = std::fs::read(std::path::Path::new(file).with_file_name("compiler.tlb"))
                .unwrap_or_else(|_| COMPILER.to_vec());
            // the modules next to the boot file, unless TL_MODULE_PATH says otherwise
            let dir = std::path::Path::new(file).parent().map(|d| d.to_string_lossy().into_owned());
            let dir = std::fs::canonicalize(dir.as_deref().filter(|d| !d.is_empty()).unwrap_or("."));
            let module_path = dir.ok().map(|d| d.to_string_lossy().into_owned());
            run(&buf, file, compiler, module_path, &argv[3..]);
        }
        _ => run(INIT, "<init>", COMPILER.to_vec(), checkout_modules(), &argv[1..]),
    }
}

/// the modules of the checkout tlr was built in, when it runs from its cargo target directory:
/// init finds a checkout's modules next to tl, but tlr is not next to them
fn checkout_modules() -> Option<String> {
    let exe = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    let rustvm = std::fs::canonicalize(env!("CARGO_MANIFEST_DIR")).ok()?;
    if !exe.starts_with(rustvm.join("target")) {
        return None;
    }
    let modules = rustvm.parent()?.join("modules");
    modules.join("init.tl").exists().then(|| modules.to_string_lossy().into_owned())
}

/// boot init (a compiled module) with args, as tl does
fn run(init: &[u8], name: &str, compiler: Vec<u8>, module_path: Option<String>, script_args: &[String]) {
    let module = match load_module(init, Str::new(name)) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error loading init: {}", e);
            exit(1)
        }
    };
    let mut vm = Vm::new();
    vm.host.env = std::env::vars().collect();
    if let Some(p) = module_path {
        vm.host.env.entry("TL_MODULE_PATH".into()).or_insert(p);
    }
    let exe = std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned());
    vm.global("system", hotel::natives::io::system_object(exe, env!("TL_PREFIX")));
    vm.init_module = Some(module.clone());
    vm.compiler = Some(compiler.into());
    // a canvas that draws nothing and keeps what it was given as text, to test Canvas (tests/canvas.tl)
    if std::env::var_os("HOTEL_TEST_CANVAS").is_some() {
        vm.canvas = Some(Box::new(hotel::natives::canvas::Recorder::default()));
    }
    vm.link(&module);
    let script_args: Vec<Value> = script_args.iter().map(|a| Value::str(a)).collect();
    let args = gc(Args::new(Value::Null, script_args));
    let res = vm.run_module(&module, args);
    vm.flush();
    if std::env::var_os("HOTEL_GC_STATS").is_some() {
        eprintln!("gc: {:?}", hotel::heap::stats());
    }
    match res {
        Err(e) => match &e {
            Value::Str(s) => println!("Error: {}", s),
            e => println!("Error: {}", print::repr(e)),
        },
        Ok(v) => match &v {
            Value::Str(s) => println!("{}", s),
            v if v.truthy() => println!("{}", print::repr(v)),
            _ => {}
        },
    }
    if let Some(code) = vm.exit_code {
        exit(code);
    }
}

/// the tools that look at a module or a source without running it
fn tool(mode: &str, file: &str) {
    if mode == "--parse" {
        // the parse tree of a hotel source, to compare with the C VM's `parse`
        let text = std::fs::read_to_string(file).unwrap_or_else(|e| {
            eprintln!("unable to read: {}: {}", file, e);
            exit(1)
        });
        match hotel::parser::parse_hotel(&text) {
            Ok(v) => println!("{}", code_of(&v)),
            Err(e) => println!("{}", e),
        }
        return;
    }
    let buf = std::fs::read(file).unwrap_or_else(|e| {
        eprintln!("unable to load: {}: {}", file, e);
        exit(1)
    });
    let module = match load_module(&buf, Str::new(file)) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error loading: {}", e);
            exit(1)
        }
    };
    match mode {
        "--disasm" => {
            print!("{}", disasm(&module.body));
            for v in module.data.iter() {
                if let Value::Code(c) = v {
                    print!("{}", disasm(c));
                }
            }
        }
        "--missing" => {
            let vm = Vm::new();
            for l in module.links.iter() {
                if vm.globals.get(l).is_none() {
                    println!("{}", l);
                }
            }
        }
        _ => {
            for l in module.links.iter() {
                println!("{}", l);
            }
        }
    }
}
