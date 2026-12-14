// tlr: run a compiled hotel module (.tlb) on the Rust VM.
//
//   tlr --init file.tlb [args...]   run file.tlb without booting, as `tl --init` does
//   tlr --disasm file.tlb           print the bytecode of a module
//   tlr --links file.tlb            print the globals a module needs

use std::process::exit;

use hotel::args::Args;
use hotel::code::{disasm, load_module};
use hotel::heap::gc;
use hotel::print;
use hotel::value::{Str, Value};
use hotel::vm::Vm;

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
    let file = &argv[2];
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
        "--links" => {
            for l in module.links.iter() {
                println!("{}", l);
            }
        }
        "--init" => {
            let mut vm = Vm::new();
            vm.link(&module);
            let script_args: Vec<Value> = argv[3..].iter().map(|a| Value::str(a)).collect();
            let args = gc(Args::new(Value::Null, script_args));
            let res = vm.run_module(&module, args);
            vm.flush();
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
