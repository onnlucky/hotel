// tlr: run a compiled hotel module (.tlb) on the Rust VM.
//
//   tlr --init file.tlb [args...]   run file.tlb without booting, as `tl --init` does
//   tlr --disasm file.tlb           print the bytecode of a module
//   tlr --links file.tlb            print the globals a module needs
//   tlr --missing file.tlb          print the globals a module needs that the VM does not have
//   tlr --parse file.tl             print the parse tree of a hotel source

use std::process::exit;

use hotel::args::Args;
use hotel::code::{disasm, load_module};
use hotel::heap::gc;
use hotel::print;
use hotel::value::{Str, Value};
use hotel::vm::Vm;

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
    eprintln!("usage: tlr --init file.tlb [args...] | --disasm file.tlb | --links file.tlb");
    exit(2)
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    if argv.len() < 3 {
        usage();
    }
    let mode = argv[1].as_str();
    hotel::heap::set_log(std::env::var_os("HOTEL_GC_LOG").is_some());
    let file = &argv[2];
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
    let buf = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("unable to load: {}: {}", file, e);
            exit(1)
        }
    };
    let module = match load_module(&buf, Str::new(file)) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error loading init: {}", e);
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
        "--links" => {
            for l in module.links.iter() {
                println!("{}", l);
            }
        }
        "--init" => {
            let mut vm = Vm::new();
            vm.host.env = std::env::vars().collect();
            // the modules next to the boot file, unless TL_MODULE_PATH says otherwise
            if !vm.host.env.contains_key("TL_MODULE_PATH") {
                let dir = std::path::Path::new(file).parent().map(|d| d.to_string_lossy().into_owned());
                let dir = std::fs::canonicalize(dir.as_deref().filter(|d| !d.is_empty()).unwrap_or("."));
                if let Ok(dir) = dir {
                    vm.host.env.insert("TL_MODULE_PATH".into(), dir.to_string_lossy().into_owned());
                }
            }
            let exe = std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned());
            vm.global("system", hotel::natives::io::system_object(exe, "/usr/local"));
            vm.init_module = Some(module.clone());
            // the compiler next to the boot file
            let compiler = std::path::Path::new(file).with_file_name("compiler.tlb");
            if let Ok(c) = std::fs::read(&compiler) {
                vm.compiler = Some(c.into());
            }
            vm.link(&module);
            let script_args: Vec<Value> = argv[3..].iter().map(|a| Value::str(a)).collect();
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
            if res_is_err(&vm) {
                exit(1);
            }
        }
        _ => usage(),
    }
}

fn res_is_err(_vm: &Vm) -> bool {
    false
}
