// Bytecode: modules, code, closures and lazy arguments, and the loader of `.tlb` files.
//
// The format is the one the hotel compiler (modules/compiler.tl) writes:
// "tl01", then a count and that many values; a module ends with its list of global names (links)
// and its main code. Values refer back to earlier ones by index.

use std::cell::{Cell, OnceCell, RefCell};

use num_bigint::{BigInt, Sign};

use crate::collections::{empty_list, List, Object};
use crate::env::Env;
use crate::heap::{gc, Gc};
use crate::number;
use crate::value::{Str, Sym, Value};

// ---- opcodes (as modules/compiler.tl writes them) ----

pub const OP_END: u8 = 0;
pub const OP_TRUE: u8 = 0xC0;
pub const OP_FALSE: u8 = 0xC1;
pub const OP_NULL: u8 = 0xC2;
pub const OP_UNDEF: u8 = 0xC3;
pub const OP_INT: u8 = 0xC4;
pub const OP_SYSTEM: u8 = 0xC5;
pub const OP_MODULE: u8 = 0xC6;
pub const OP_GLOBAL: u8 = 0xC7;
pub const OP_ENVARG: u8 = 0xC8;
pub const OP_ENV: u8 = 0xC9;
pub const OP_ARG: u8 = 0xCA;
pub const OP_LOCAL: u8 = 0xCB;
pub const OP_ARGS: u8 = 0xCC;
pub const OP_ENVARGS: u8 = 0xCD;
pub const OP_THIS: u8 = 0xCE;
pub const OP_ENVTHIS: u8 = 0xCF;
pub const OP_BIND: u8 = 0xD0;
pub const OP_STORE: u8 = 0xD1;
pub const OP_RSTORE: u8 = 0xD2;
pub const OP_INVOKE: u8 = 0xD3;
pub const OP_CERR: u8 = 0xD4;
pub const OP_VGET: u8 = 0xD5;
pub const OP_VSTORE: u8 = 0xD6;
pub const OP_VRSTORE: u8 = 0xD7;
pub const OP_EVGET: u8 = 0xD8;
pub const OP_EVSTORE: u8 = 0xD9;
pub const OP_EVRSTORE: u8 = 0xDA;
pub const OP_STMT: u8 = 0xDB;
/// the env that holds a var, local or in a parent (for _opassign, `x op= v`)
pub const OP_VENV: u8 = 0xDC;
pub const OP_EVENV: u8 = 0xDD;

pub const OP_MCALL: u8 = 0xE0;
pub const OP_FCALL: u8 = 0xE1;
pub const OP_BCALL: u8 = 0xE2;
pub const OP_CCALL: u8 = 0xE3;
pub const OP_SCALL: u8 = 0xE4;
pub const OP_MCALLS: u8 = 0xE8;
pub const OP_MCALLN: u8 = 0xF0;
pub const OP_FCALLN: u8 = 0xF1;
pub const OP_BCALLN: u8 = 0xF2;
pub const OP_MCALLNS: u8 = 0xF8;

pub fn op_name(op: u8) -> &'static str {
    match op {
        OP_END => "END",
        OP_TRUE => "TRUE",
        OP_FALSE => "FALSE",
        OP_NULL => "NULL",
        OP_UNDEF => "UNDEF",
        OP_INT => "INT",
        OP_SYSTEM => "SYSTEM",
        OP_MODULE => "MODULE",
        OP_GLOBAL => "GLOBAL",
        OP_ENVARG => "ENVARG",
        OP_ENV => "ENV",
        OP_ARG => "ARG",
        OP_LOCAL => "LOCAL",
        OP_ARGS => "ARGS",
        OP_ENVARGS => "ENVARGS",
        OP_THIS => "THIS",
        OP_ENVTHIS => "ENVTHIS",
        OP_BIND => "BIND",
        OP_STORE => "STORE",
        OP_RSTORE => "RESULT",
        OP_INVOKE => "INVOKE",
        OP_CERR => "CERR",
        OP_VGET => "VGET",
        OP_VSTORE => "VSTORE",
        OP_VRSTORE => "VRSTORE",
        OP_EVGET => "EVGET",
        OP_EVSTORE => "EVSTORE",
        OP_VENV => "VENV",
        OP_EVENV => "EVENV",
        OP_EVRSTORE => "EVRSTORE",
        OP_STMT => "STMT",
        OP_MCALL => "MCALL",
        OP_FCALL => "FCALL",
        OP_BCALL => "BCALL",
        OP_CCALL => "CCALL",
        OP_SCALL => "SCALL",
        OP_MCALLN => "MCALLN",
        OP_FCALLN => "FCALLN",
        OP_BCALLN => "BCALLN",
        OP_MCALLS => "MCALLS",
        OP_MCALLNS => "MCALLNS",
        _ => "<error>",
    }
}

/// read a size operand at pc (pcreadsize)
#[inline]
pub fn read_size(ops: &[u8], pc: &mut usize) -> usize {
    let mut res: usize = 0;
    loop {
        let b = ops[*pc];
        *pc += 1;
        if b < 0x80 {
            return (res << 7) | b as usize;
        }
        res = (res << 6) | (b & 0x3F) as usize;
    }
}

/// a reference operand: a literal, or an index into the module data
pub enum Ref {
    Lit(Value),
    Data(usize),
}

#[inline]
pub fn read_ref(ops: &[u8], pc: &mut usize) -> Ref {
    let b = ops[*pc];
    if b > 0xC0 {
        *pc += 1;
        return Ref::Lit(decode_lit(b));
    }
    Ref::Data(read_size(ops, pc))
}

pub fn decode_lit(b: u8) -> Value {
    match b & 0x3F {
        0 => Value::Null,
        1 => Value::Bool(false),
        2 => Value::Bool(true),
        3 => Value::Str(Str::empty()),
        4 => Value::List(empty_list()),
        5 => Value::Object(Object::empty()),
        lit => Value::Int(lit as i64 - 8),
    }
}

// ---- decoded code ----

/// what the interpreter runs: the ops of the bytes, numbered without gaps (a match on them is one
/// jump), some in a variant with more worked out beforehand
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Op {
    // these use the value before them, and leave it as it is
    Store,    // a: slot
    RStore,   // a: slot, b: which result
    VStore,   // a: slot
    VRStore,  // a: slot, b: which result
    EVStore,  // d: depth, a: slot
    EVRStore, // d: depth, a: slot, b: which result
    /// a guard: its call when the value is true, else on from b
    CCall, // a: size
    /// the name of the method (or field) to call on the value, the target of the MethodCall at b
    Member, // a: index of the name in the data
    // these give a value; a lazy argument that starts with it ends at c
    Null,
    True,
    False,
    Undef,
    Int, // a: the number, as i32
    System,
    Module, // a: index in the data
    Global, // a: index in the links
    EnvArg, // d: depth, a: parameter
    Env,    // d: depth, a: slot
    Arg,    // a: parameter
    Local,  // a: slot
    Args,
    EnvArgs, // d: depth
    This,
    EnvThis, // d: depth
    Bind,    // a: index in the data
    VEnv,    // a: slot
    EVEnv,   // d: depth, a: slot
    EVGet,   // d: depth, a: slot
    /// a call of a method that is started by its Member, after its target
    MethodCall,
    // calls: n CALL_ flags, a: size, b: index of the names in the data, d: how many are names
    Call,
    /// a call of a function (not a method): the next op is the Global of it
    CallG,
    /// a CallG of an operator with operands that only read (a var, an argument, an int, or such an
    /// operator again): done as a whole when all are Ints, else as the CallG it is. a: 2, b: past
    /// its invoke, d: how many calls it is
    Oper,
    /// the same for `x op= operand` on a var, a CallG of _opassign. a: 4
    OpAssign,
    Invoke,
    /// of a guard: on from b when it returns
    InvokeC,
    Cerr,
    Stmt,
    End,
}

/// flags of a call (Instr::n, CallEntry::flags)
pub const CALL_METHOD: u8 = 1; // it has a target
pub const CALL_SETTER: u8 = 2;
pub const CALL_SAFE: u8 = 4; // `o?name`
pub const CALL_NAMES: u8 = 8;
pub const CALL_BCALL: u8 = 16;

#[derive(Clone, Copy)]
pub struct Instr {
    pub op: Op,
    pub n: u8,
    pub d: u16,
    pub a: u32,
    pub b: u32,
    pub c: u32,
}

impl Op {
    /// a store or guard uses the value before it, only then it is an argument or a result
    #[inline]
    pub fn uses_value(self) -> bool {
        self <= Op::Member
    }
}

/// decode the ops of code (well formed, see scan). A pc everywhere in the VM is an index in this
fn decode(code: &Code) -> Box<[Instr]> {
    let ops = &code.ops;
    let module = &code.module();
    let data = &module.data;
    let mut ins: Vec<Instr> = Vec::with_capacity(ops.len() / 2 + 1);
    let mut pc = 0;
    let mut open: Vec<usize> = vec![]; // the calls not yet invoked
    let mut close: Vec<(usize, usize)> = vec![]; // calls, each with its invoke
    loop {
        let op = ops[pc];
        pc += 1;
        let mut i = Instr { op: Op::End, n: 0, d: 0, a: 0, b: 0, c: 0 };
        let size = |pc: &mut usize| read_size(ops, pc) as u32;
        i.op = match op {
            OP_END => Op::End,
            OP_STMT => Op::Stmt,
            OP_CERR => Op::Cerr,
            OP_TRUE => Op::True,
            OP_FALSE => Op::False,
            OP_NULL => Op::Null,
            OP_UNDEF => Op::Undef,
            OP_ARGS => Op::Args,
            OP_THIS => Op::This,
            OP_INT | OP_SYSTEM | OP_GLOBAL | OP_LOCAL | OP_VGET | OP_ARG | OP_STORE | OP_VSTORE | OP_VENV => {
                i.a = size(&mut pc);
                match op {
                    OP_INT => Op::Int,
                    OP_SYSTEM => Op::System,
                    OP_GLOBAL => Op::Global,
                    OP_ARG => Op::Arg,
                    OP_STORE => Op::Store,
                    OP_VSTORE => Op::VStore,
                    OP_VENV => Op::VEnv,
                    _ => Op::Local,
                }
            }
            OP_MODULE | OP_BIND => {
                let r = read_ref(ops, &mut pc);
                let v = match &r {
                    Ref::Lit(v) => Some(v),
                    Ref::Data(at) => data.get(*at),
                };
                match (op, v, &r) {
                    (OP_MODULE, Some(Value::Int(n)), _) if i32::try_from(*n).is_ok() => {
                        i.a = *n as i32 as u32;
                        Op::Int
                    }
                    (_, _, Ref::Data(at)) => {
                        i.a = *at as u32;
                        if op == OP_BIND { Op::Bind } else { Op::Module }
                    }
                    (_, Some(Value::Bool(true)), _) => Op::True,
                    (_, Some(Value::Bool(false)), _) => Op::False,
                    _ => Op::Null,
                }
            }
            OP_ENVARGS | OP_ENVTHIS => {
                i.d = size(&mut pc) as u16;
                if op == OP_ENVARGS { Op::EnvArgs } else { Op::EnvThis }
            }
            OP_ENV | OP_EVGET | OP_ENVARG | OP_EVSTORE | OP_EVENV => {
                i.d = size(&mut pc) as u16;
                i.a = size(&mut pc);
                match op {
                    OP_ENV => Op::Env,
                    OP_EVGET => Op::EVGet,
                    OP_ENVARG => Op::EnvArg,
                    OP_EVENV => Op::EVEnv,
                    _ => Op::EVStore,
                }
            }
            OP_RSTORE | OP_VRSTORE => {
                i.b = size(&mut pc);
                i.a = size(&mut pc);
                if op == OP_RSTORE { Op::RStore } else { Op::VRStore }
            }
            OP_EVRSTORE => {
                i.b = size(&mut pc);
                i.d = size(&mut pc) as u16;
                i.a = size(&mut pc);
                Op::EVRStore
            }
            OP_INVOKE => {
                let call = open.pop().expect("invoke without call");
                close.push((call, ins.len()));
                if ins[call].op == Op::CCall { Op::InvokeC } else { Op::Invoke }
            }
            _ => {
                i.a = size(&mut pc);
                if op & 0x10 != 0 {
                    if let Ref::Data(at) = read_ref(ops, &mut pc) {
                        if let Some(Value::List(names)) = data.get(at) {
                            i.b = at as u32;
                            i.n |= CALL_NAMES;
                            i.d = names.items.iter().filter(|v| v.is_str()).count().min(u16::MAX as usize) as u16;
                        }
                    }
                }
                if op & 0x7 == 0 || op == OP_SCALL {
                    i.n |= CALL_METHOD;
                }
                if op == OP_SCALL {
                    i.n |= CALL_SETTER;
                } else if op & 0x8 != 0 {
                    i.n |= CALL_SAFE;
                }
                if op == OP_BCALL {
                    i.n |= CALL_BCALL;
                }
                open.push(ins.len());
                if op == OP_CCALL {
                    Op::CCall
                } else if i.n & CALL_METHOD == 0 && ops[pc] == OP_GLOBAL {
                    Op::CallG
                } else {
                    Op::Call
                }
            }
        };
        ins.push(i);
        if i.op == Op::End {
            break;
        }
    }
    mark_operators(&mut ins, module);
    // where a guard goes on: past the next Invoke when not taken, past the next Cerr when taken
    let (mut invoke, mut cerr) = (ins.len(), ins.len());
    for at in (0..ins.len()).rev() {
        match ins[at].op {
            Op::Cerr => cerr = at + 1,
            Op::CCall => ins[at].b = invoke as u32,
            Op::Invoke | Op::InvokeC => {
                invoke = at + 1;
                if ins[at].op == Op::InvokeC {
                    ins[at].b = cerr as u32;
                }
            }
            _ => {}
        }
    }
    // where a lazy argument ends that starts here: past the op or the whole call, and the stores
    // (`f(n += 1)`) and guards (`[{ c }: 1]`) that use its value
    let mut cerr = ins.len();
    let mut ends = vec![0u32; ins.len() + 1]; // past what uses a value left at this index
    ends[ins.len()] = ins.len() as u32;
    for at in (0..ins.len()).rev() {
        ends[at] = match ins[at].op {
            Op::Cerr => {
                cerr = at + 1;
                at as u32
            }
            Op::CCall => ends[cerr],
            op if op.uses_value() => ends[at + 1],
            _ => at as u32,
        };
    }
    for at in 0..ins.len() {
        ins[at].c = ends[at + 1];
    }
    for (call, invoke) in close {
        ins[call].c = ends[invoke + 1];
    }
    // (last: a Member is found by the uses of values without it)
    mark_methods(&mut ins, module);
    ins.into()
}

/// a call of a method by name is started where the name is, when its target is known: until then it
/// needs nothing
fn mark_methods(ins: &mut [Instr], module: &Module) {
    let mut open: Vec<(usize, usize)> = vec![]; // the calls not yet invoked, how many parts they have
    let mut names: Vec<Option<usize>> = vec![None; ins.len()]; // per call its Member
    for at in 0..ins.len() - 1 {
        match ins[at].op {
            Op::Call | Op::CallG | Op::Oper | Op::OpAssign | Op::CCall => {
                open.push((at, 0));
                continue;
            }
            Op::InvokeC => {
                // the value of the guards is there after their Cerr
                open.pop();
                continue;
            }
            Op::Stmt => continue,
            Op::Invoke => {
                if let Some(name) = open.pop().and_then(|(call, _)| names[call].map(|n| (n, call))) {
                    ins[name.1].op = Op::MethodCall;
                    ins[name.0] = Instr { op: Op::Member, b: name.1 as u32, c: at as u32 + 1, ..ins[name.0] };
                }
            }
            _ => {}
        }
        // a value is there: a part of the innermost call, when nothing else uses it first
        let next = ins[at + 1];
        let Some((call, parts)) = open.last_mut() else { continue };
        if next.op.uses_value() {
            continue;
        }
        *parts += 1;
        let named = matches!(module.data.get(next.a as usize), Some(Value::Str(s)) if s.is_sym());
        if *parts == 1 && ins[*call].n & CALL_METHOD != 0 && next.op == Op::Module && named {
            names[*call] = Some(at + 1);
        }
    }
}

/// how many calls an Oper may be: working it out nests on the host stack
const MAX_OPER: u16 = 8;

/// make calls of operators on simple operands an Oper, or OpAssign. The names of the operators are
/// only a guess of what the globals are: the interpreter checks that when it runs one
fn mark_operators(ins: &mut [Instr], module: &Module) {
    let is_global = |i: &Instr, names: &[&str]| {
        i.op == Op::Global && module.links.get(i.a as usize).is_some_and(|n| names.contains(&n.as_str()))
    };
    // the operand at: past it, and how many calls it is
    let operand = |ins: &[Instr], at: usize| -> Option<(usize, u16)> {
        let i = ins.get(at)?;
        match i.op {
            Op::Int | Op::Local | Op::Arg | Op::Env | Op::EVGet | Op::EnvArg => Some((at + 1, 0)),
            Op::Oper => Some((i.b as usize, i.d)),
            _ => None,
        }
    };
    let find = |ins: &[Instr], at: usize| -> Option<(Op, usize, u16)> {
        let i = &ins[at];
        if i.op != Op::CallG || i.n != 0 {
            return None;
        }
        let (op, end, calls) = if i.a == 2 && is_global(&ins[at + 1], crate::vm::FAST_OPS) {
            let (r, n) = operand(ins, at + 2)?;
            let (end, m) = operand(ins, r)?;
            (Op::Oper, end, n + m + 1)
        } else if i.a == 4 && is_global(&ins[at + 1], &["_opassign"]) {
            let [env, slot, op] = ins.get(at + 2..at + 5)? else { return None };
            if !matches!(env.op, Op::VEnv | Op::EVEnv) || slot.op != Op::Int || !is_global(op, crate::vm::FAST_OPS) {
                return None;
            }
            let (end, n) = operand(ins, at + 5)?;
            (Op::OpAssign, end, n + 1)
        } else {
            return None;
        };
        (ins.get(end)?.op == Op::Invoke && calls <= MAX_OPER).then_some((op, end + 1, calls))
    };
    // from the end: operands before the operator they are of
    for at in (0..ins.len()).rev() {
        if let Some((op, end, calls)) = find(ins, at) {
            ins[at].op = op;
            ins[at].b = end as u32;
            ins[at].d = calls;
        }
    }
}

// ---- modules and code ----

pub struct Module {
    pub name: Str,
    pub data: Vec<Value>,
    pub links: Vec<Sym>,
    pub linked: RefCell<Vec<Value>>,
    pub body: Gc<Code>,
}

pub struct ArgSpec {
    pub name: Option<Sym>,
    pub default: Option<Value>, // None: a missing argument is undefined "missing argument 'x'"
    pub lazy: bool,
    pub this: bool,  // named `this`: the target of the call
    pub undef: bool, // a missing argument is undefined: `x(=undefined)` or a default evaluated by the function
}

pub struct DebugInfo {
    pub name: Option<Str>,
    pub line: Value,
    pub offset: Value,
    pub text: Value,
    pub lines: Gc<List>, // byte positions of newlines in the source
    pub pos: Gc<List>,   // byte positions of OP_GLOBAL and calls in the source
}

pub struct Code {
    /// set once the module is made; a module holds its code, and its code it (both kept for good)
    pub module: RefCell<Option<Gc<Module>>>,
    pub debug: DebugInfo,
    pub argspec: Gc<List>,
    pub args: Vec<ArgSpec>,
    pub has_lazy: bool,
    pub localnames: Gc<List>,
    pub localvars: Option<Gc<List>>,
    pub locals: usize,
    pub calldepth: Cell<usize>,
    pub ops: Box<[u8]>,
    instrs: OnceCell<Box<[Instr]>>, // the ops decoded, when the code first runs
    pub stmts: Vec<usize>,          // where the OP_STMTs are (as an index in instrs)
    pub trace: RefCell<Option<std::rc::Rc<crate::trace::TraceInfo>>>, // what the live editor traces of it
}

impl Code {
    pub fn module(&self) -> Gc<Module> {
        self.module.borrow().clone().expect("code without module")
    }
    pub fn name(&self) -> Option<&Str> {
        self.debug.name.as_ref()
    }
    #[inline]
    pub fn instrs(&self) -> &[Instr] {
        self.instrs.get_or_init(|| decode(self))
    }
    pub fn nstmts(&self) -> usize {
        self.stmts.len()
    }
    /// the statement (from 1) the code is in at pc; 0 before the first
    pub fn stmt_at(&self, pc: usize) -> usize {
        self.stmts.partition_point(|s| *s <= pc)
    }
    /// how many calls, invokes and globals are before pc: the compiler notes a position for each
    fn pos_ops_for_pc(&self, pc: usize) -> usize {
        let positioned = |i: &&Instr| {
            matches!(i.op, Op::Global | Op::Call | Op::CallG | Op::Oper | Op::OpAssign | Op::MethodCall | Op::CCall | Op::Invoke | Op::InvokeC)
        };
        let instrs = self.instrs();
        instrs[..pc.min(instrs.len())].iter().filter(positioned).count()
    }
    /// the byte offset in the source of the call at pc, or None
    pub fn offset_at(&self, pc: usize) -> Option<i64> {
        let posops = self.pos_ops_for_pc(pc) as i64 - 1;
        if posops < 0 {
            return None;
        }
        match self.debug.pos.items.get(posops as usize) {
            Some(Value::Int(i)) => Some(*i),
            _ => None,
        }
    }
    /// file, function and line at pc
    pub fn info_at(&self, pc: usize) -> (Str, Str, Value) {
        let module = self.module.borrow().clone();
        let file = module.as_ref().map(|m| m.name.clone()).unwrap_or_else(|| Str::new("<unknown>"));
        let function = self.debug.name.clone().unwrap_or_else(|| Str::new("<anon>"));
        let mut line = self.debug.line.clone();
        if let (Some(m), Some(byte)) = (module, self.offset_at(pc)) {
            let lines = &m.body.debug.lines;
            let mut l = 0;
            while l < lines.items.len() {
                if let Value::Int(n) = lines.items[l] {
                    if n > byte {
                        break;
                    }
                }
                l += 1;
            }
            if l < lines.items.len() {
                line = Value::Int(l as i64 + 1);
            }
        }
        (file, function, line)
    }
}

pub struct Closure {
    pub code: Gc<Code>,
    pub env: Option<Gc<Env>>,
}

/// a lazy argument: code of the caller from pc (an index in its instrs), run in its env when asked
pub struct Lazy {
    pub env: Gc<Env>,
    pub pc: usize,
}

// ---- the loader ----

struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

type LoadResult<T> = Result<T, String>;

impl<'a> Reader<'a> {
    fn byte(&mut self) -> LoadResult<u8> {
        let b = *self.buf.get(self.at).ok_or("not enough data")?;
        self.at += 1;
        Ok(b)
    }
    fn left(&self) -> usize {
        self.buf.len() - self.at
    }
    fn bytes(&mut self, n: usize) -> LoadResult<&'a [u8]> {
        if self.left() < n {
            return Err("not enough data".into());
        }
        let s = &self.buf[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }
    // 0... ....  or  10.. .... 0... ....
    fn decode_ref2(&mut self, b1: u8) -> LoadResult<usize> {
        if b1 & 0x80 == 0 {
            return Ok((b1 & 0x7F) as usize);
        }
        let mut res = (b1 & 0x3F) as usize;
        for _ in 0..4 {
            let b = self.byte()?;
            if b & 0x80 == 0 {
                res = (res << 7) + (b & 0x7F) as usize;
                break;
            }
            res = (res << 6) + (b & 0x3F) as usize;
        }
        Ok(res)
    }
    fn size(&mut self) -> LoadResult<usize> {
        let b = self.byte()?;
        self.decode_ref2(b)
    }
    fn readref(&mut self, data: &[Value]) -> LoadResult<Value> {
        let b1 = self.byte()?;
        if b1 & 0xC0 == 0xC0 {
            return Ok(decode_lit(b1));
        }
        let at = self.decode_ref2(b1)?;
        data.get(at).cloned().ok_or_else(|| "reference out of range".to_string())
    }
    fn string(&mut self, size: usize) -> LoadResult<Value> {
        let b = self.bytes(size)?;
        let s = String::from_utf8_lossy(b);
        // symbols are looked up as text: a text with a zero byte in it stays a plain String
        if b.contains(&0) {
            return Ok(Value::Str(Str::new(&s)));
        }
        Ok(Value::Str(Str::sym(&s)))
    }
    fn list(&mut self, size: usize, data: &[Value]) -> LoadResult<Value> {
        let mut items = Vec::with_capacity(size);
        for _ in 0..size {
            items.push(self.readref(data)?);
        }
        Ok(Value::list(items))
    }
    fn map(&mut self, size: usize, data: &[Value]) -> LoadResult<Value> {
        let mut pairs = Vec::with_capacity(size);
        for _ in 0..size {
            let k = self.readref(data)?;
            let v = self.readref(data)?;
            let k = k.as_sym().ok_or("map key must be a string")?;
            pairs.push((k, v));
        }
        Ok(Value::Object(Object::from_pairs(pairs)))
    }
    fn bignum(&mut self, size: usize) -> LoadResult<Value> {
        let b = self.bytes(size)?;
        let mut t = BigInt::from(0);
        for i in (1..size).rev() {
            t = (t << 8) + BigInt::from(b[i]);
        }
        let last = b[0];
        t = (t << 7) + BigInt::from(last & 0x7F);
        if last & 0x80 == 0x80 {
            t = BigInt::from_biguint(Sign::Minus, t.magnitude().clone());
        }
        Ok(number::int_from_big(t))
    }
    fn decimal(&mut self, size: usize) -> LoadResult<Value> {
        let b = self.bytes(size)?;
        let s = std::str::from_utf8(b).map_err(|_| "bad decimal")?;
        number::parse_decimal(s).ok_or_else(|| "bad decimal".to_string())
    }
    fn bytecode(&mut self, size: usize, data: &[Value], codes: &Codes) -> LoadResult<Value> {
        if self.left() < size {
            return Err("not enough data".into());
        }
        let start = self.at;
        let name = self.readref(data)?;
        let name = match name {
            Value::Str(s) => Some(s),
            Value::Null => None,
            _ => return Err("code[1] must be the name (string|null)".into()),
        };
        let argspec = match self.readref(data)? {
            Value::List(l) => l,
            _ => return Err("code[2] must be the argspec (list)".into()),
        };
        let localnames = match self.readref(data)? {
            Value::List(l) => l,
            _ => return Err("code[3] must be the localnames (list)".into()),
        };
        let localvars = self.readref(data)?;
        let debuginfo = if let Value::Object(_) = localvars { localvars.clone() } else { self.readref(data)? };
        let localvars = match localvars {
            Value::List(l) => Some(l),
            _ => None,
        };
        let get = |o: &Value, k: &str| -> Option<Value> {
            match o {
                Value::Object(o) => o.get_str(k),
                _ => None,
            }
        };
        let lst = |v: Option<Value>| match v {
            Some(Value::List(l)) => l,
            _ => empty_list(),
        };
        let debug = DebugInfo {
            name,
            line: get(&debuginfo, "line").filter(|v| matches!(v, Value::Int(_))).unwrap_or(Value::Int(0)),
            offset: get(&debuginfo, "offset").filter(|v| matches!(v, Value::Int(_))).unwrap_or(Value::Int(0)),
            text: get(&debuginfo, "text").filter(|v| v.is_str()).unwrap_or(Value::Str(Str::empty())),
            lines: lst(get(&debuginfo, "lines")),
            pos: lst(get(&debuginfo, "pos")),
        };
        let used = self.at - start;
        if used > size {
            return Err("not enough data".into());
        }
        let ops: Box<[u8]> = self.bytes(size - used)?.into();
        if ops.last() != Some(&OP_END) {
            return Err("missing END opcode".into());
        }
        let mut args = Vec::with_capacity(argspec.items.len());
        let mut has_lazy = false;
        for spec in argspec.items.iter() {
            match spec {
                Value::List(l) => {
                    let lazy = l.items.get(2).map_or(false, |v| v.truthy());
                    has_lazy |= lazy;
                    let name = l.items.first().and_then(|n| n.as_sym());
                    args.push(ArgSpec {
                        this: name.as_ref().is_some_and(|n| n.as_str() == "this"),
                        name,
                        default: l.items.get(1).cloned(),
                        lazy,
                        undef: l.items.get(3).map_or(false, |v| v.truthy()),
                    });
                }
                _ => args.push(ArgSpec { name: None, default: None, lazy: false, this: false, undef: false }),
            }
        }
        let (calldepth, stmts) = scan(&ops)?;
        let locals = localnames.items.len();
        let code = gc(Code {
            module: RefCell::new(None),
            debug,
            argspec,
            args,
            has_lazy,
            localnames,
            localvars,
            locals,
            calldepth: Cell::new(calldepth),
            ops,
            instrs: OnceCell::new(),
            stmts,
            trace: RefCell::new(None),
        });
        codes.borrow_mut().push(code.clone());
        Ok(Value::Code(code))
    }

    fn sized(&mut self, b1: u8, data: &[Value], codes: &Codes) -> LoadResult<Value> {
        let size = self.size()?;
        if size > 100000 {
            return Err("value too large".into());
        }
        match b1 {
            0xE0 => self.string(size),
            0xE1 => self.list(size, data),
            0xE2 => Err("unimplemented: set".into()),
            0xE3 => self.map(size, data),
            0xE4 => Err("unimplemented: raw".into()),
            0xE5 => self.bytecode(size, data, codes),
            0xE6 => self.bignum(size),
            0xE7 => self.decimal(size),
            _ => Err("not a sized value".into()),
        }
    }

    fn value(&mut self, data: &[Value], codes: &Codes) -> LoadResult<Value> {
        let b1 = self.byte()?;
        let size = (b1 & 0x1F) as usize;
        match b1 & 0xE0 {
            0x00 => self.string(size),
            0x20 => self.list(size, data),
            0x40 => Err("not implemented: set".into()),
            0x60 => self.map(size, data),
            0x80 => Err("not implemented: raw".into()),
            0xA0 => self.bytecode(size, data, codes),
            0xC0 => {
                if size == 8 {
                    let b = self.bytes(4)?;
                    let n = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                    return Ok(Value::Float(f32::from_bits(n) as f64));
                }
                if size == 9 {
                    let b = self.bytes(8)?;
                    let mut a = [0u8; 8];
                    a.copy_from_slice(b);
                    return Ok(Value::Float(f64::from_bits(u64::from_be_bytes(a))));
                }
                if size > 7 {
                    return Err("bad number".into());
                }
                let mut val: i64 = 0;
                for _ in 0..size {
                    val = (val << 8) | self.byte()? as i64;
                }
                let last = self.byte()? as i64;
                val = (val << 7) | (last >> 1);
                if last & 1 == 1 {
                    val = -val;
                }
                Ok(Value::Int(val))
            }
            0xE0 => self.sized(b1, data, codes),
            _ => Err("unable to read value".into()),
        }
    }
}

/// an operand that says how many scopes up
fn read_depth(ops: &[u8], pc: &mut usize) -> LoadResult<()> {
    u16::try_from(read_size(ops, pc)).map(|_| ()).map_err(|_| "scopes nested too deep".into())
}

/// the call depth and statements of code, and whether it is well formed
fn scan(ops: &[u8]) -> LoadResult<(usize, Vec<usize>)> {
    let (mut depth, mut maxdepth) = (0usize, 0usize);
    let mut stmts = vec![];
    let mut pc = 0;
    let mut at = 0; // how many ops before this one
    loop {
        if pc >= ops.len() {
            return Err("code runs past its end".into());
        }
        let op = ops[pc];
        pc += 1;
        at += 1;
        match op {
            OP_END => break,
            OP_STMT => stmts.push(at - 1),
            OP_TRUE | OP_FALSE | OP_NULL | OP_UNDEF | OP_ARGS | OP_THIS => {}
            OP_INT | OP_SYSTEM | OP_GLOBAL | OP_LOCAL | OP_VGET | OP_ARG | OP_STORE | OP_VSTORE | OP_VENV => {
                read_size(ops, &mut pc);
            }
            OP_ENVARGS | OP_ENVTHIS => read_depth(ops, &mut pc)?,
            OP_MODULE | OP_BIND => {
                read_ref(ops, &mut pc);
            }
            OP_RSTORE | OP_VRSTORE => {
                read_size(ops, &mut pc);
                read_size(ops, &mut pc);
            }
            OP_ENV | OP_EVGET | OP_ENVARG | OP_EVSTORE | OP_EVENV => {
                read_depth(ops, &mut pc)?;
                read_size(ops, &mut pc);
            }
            OP_EVRSTORE => {
                read_size(ops, &mut pc);
                read_depth(ops, &mut pc)?;
                read_size(ops, &mut pc);
            }
            OP_INVOKE => {
                if depth == 0 {
                    return Err("invoke without call".into());
                }
                maxdepth = maxdepth.max(depth);
                depth -= 1;
            }
            OP_CERR => {}
            OP_MCALL | OP_FCALL | OP_BCALL | OP_CCALL | OP_SCALL | OP_MCALLS => {
                read_size(ops, &mut pc);
                depth += 1;
            }
            OP_MCALLN | OP_FCALLN | OP_BCALLN | OP_MCALLNS => {
                read_size(ops, &mut pc);
                read_ref(ops, &mut pc);
                depth += 1;
            }
            _ => return Err(format!("not an opcode: {} ({})", op, op_name(op))),
        }
    }
    if depth != 0 {
        return Err("call without invoke".into());
    }
    Ok((maxdepth, stmts))
}

/// the code a module's loader made, to point at the module once it is made
type Codes = RefCell<Vec<Gc<Code>>>;

/// load a module from the bytes of a .tlb file; its globals are linked to Unknown
pub fn load_module(buf: &[u8], name: Str) -> LoadResult<Gc<Module>> {
    if buf.len() < 4 || &buf[..4] != b"tl01" {
        return Err("not a module".into());
    }
    let mut err: Option<String> = None;
    let codes: Codes = RefCell::new(vec![]);
    let module = {
        let weak = &codes;
        let mut r = Reader { buf, at: 4 };
        let mut data: Vec<Value> = vec![];
        let res: LoadResult<()> = (|| {
            let b1 = r.byte()?;
            if b1 & 0xC0 == 0xC0 {
                return Err("module is a single value".into());
            }
            let size = r.decode_ref2(b1)?;
            if size > 1000000 {
                return Err("too many values".into());
            }
            for _ in 0..size {
                let v = r.value(&data, weak)?;
                data.push(v);
            }
            Ok(())
        })();
        let mut links = vec![];
        let mut body = None;
        match res {
            Err(e) => err = Some(e),
            Ok(()) => {
                let n = data.len();
                match (n >= 2).then(|| (&data[n - 2], &data[n - 1])) {
                    Some((Value::List(l), Value::Code(c))) => {
                        links = l.items.iter().map(|v| v.as_sym().unwrap_or_else(|| Str::sym("?"))).collect();
                        body = Some(c.clone());
                    }
                    _ => err = Some("modules end with a linker list and code".into()),
                }
            }
        }
        let body = body.unwrap_or_else(|| empty_code(weak));
        let linked = RefCell::new(vec![Value::Unknown; links.len()]);
        gc(Module { name, data, links, linked, body })
    };
    for c in codes.into_inner() {
        *c.module.borrow_mut() = Some(module.clone());
    }
    match err {
        Some(e) => Err(e),
        None => Ok(module),
    }
}

fn empty_code(codes: &Codes) -> Gc<Code> {
    let code = gc(Code {
        module: RefCell::new(None),
        debug: DebugInfo {
            name: None,
            line: Value::Int(0),
            offset: Value::Int(0),
            text: Value::Str(Str::empty()),
            lines: empty_list(),
            pos: empty_list(),
        },
        argspec: empty_list(),
        args: vec![],
        has_lazy: false,
        localnames: empty_list(),
        localvars: None,
        locals: 0,
        calldepth: Cell::new(0),
        ops: Box::new([OP_END]),
        instrs: OnceCell::new(),
        stmts: vec![],
        trace: RefCell::new(None),
    });
    codes.borrow_mut().push(code.clone());
    code
}

/// a listing of code, as _disasm prints it
pub fn disasm(code: &Code) -> String {
    use std::fmt::Write;
    let module = code.module();
    let data = &module.data;
    let mut out = String::new();
    let p = |v: &Value| crate::print::repr(v);
    let _ = writeln!(out, "<code>");
    let _ = writeln!(out, " name: {}::{}", module.name, code.name().map(|s| s.to_string()).unwrap_or_default());
    let _ = writeln!(out, " <args>");
    for a in code.args.iter() {
        let _ = writeln!(
            out,
            "   name={}, default={}, lazy={}",
            a.name.as_ref().map(|s| s.to_string()).unwrap_or("null".into()),
            a.default.as_ref().map(|d| p(d)).unwrap_or_else(|| "<none>".into()),
            a.lazy
        );
    }
    let _ = writeln!(out, " </args>");
    let _ = writeln!(out, " <locals>");
    for (i, n) in code.localnames.items.iter().enumerate() {
        let var = code.localvars.as_ref().map_or(false, |l| l.items.get(i).map_or(false, |v| v.truthy()));
        let _ = writeln!(out, "  {}: {}{}", i, if var { "var " } else { "" }, p(n));
    }
    let _ = writeln!(out, " </locals>");
    let ops = &code.ops;
    let mut pc = 0;
    let refv = |r: Ref| match r {
        Ref::Lit(v) => v,
        Ref::Data(i) => data.get(i).cloned().unwrap_or(Value::Null),
    };
    loop {
        let opc = pc;
        let op = ops[pc];
        pc += 1;
        let name = op_name(op);
        match op {
            OP_END => break,
            OP_TRUE | OP_FALSE | OP_NULL | OP_UNDEF | OP_ARGS | OP_THIS | OP_INVOKE | OP_CERR | OP_STMT => {
                let _ = writeln!(out, " {:3} 0x{:X} {}", opc, op, name);
            }
            OP_INT | OP_ENVTHIS | OP_ENVARGS | OP_MCALL | OP_FCALL | OP_BCALL | OP_MCALLS | OP_CCALL | OP_SCALL
            | OP_SYSTEM | OP_GLOBAL | OP_LOCAL | OP_VGET | OP_ARG | OP_STORE | OP_VSTORE | OP_VENV => {
                let r = read_size(ops, &mut pc);
                let _ = writeln!(out, " {:3} 0x{:X} {}: {}", opc, op, name, r);
            }
            OP_MCALLN | OP_FCALLN | OP_BCALLN | OP_MCALLNS => {
                let r = read_size(ops, &mut pc);
                let o = refv(read_ref(ops, &mut pc));
                let _ = writeln!(out, " {:3} 0x{:X} {}: {} n: {}", opc, op, name, r, p(&o));
            }
            OP_MODULE | OP_BIND => {
                let o = refv(read_ref(ops, &mut pc));
                let _ = writeln!(out, " {:3} 0x{:X} {}: {}", opc, op, name, p(&o));
            }
            OP_RSTORE | OP_VRSTORE | OP_ENV | OP_ENVARG | OP_EVGET | OP_EVSTORE | OP_EVENV => {
                let r = read_size(ops, &mut pc);
                let r2 = read_size(ops, &mut pc);
                let _ = writeln!(out, " {:3} 0x{:X} {}: {} {}", opc, op, name, r, r2);
            }
            OP_EVRSTORE => {
                let r = read_size(ops, &mut pc);
                let r2 = read_size(ops, &mut pc);
                let r3 = read_size(ops, &mut pc);
                let _ = writeln!(out, " {:3} 0x{:X} {}: {} {} {}", opc, op, name, r, r2, r3);
            }
            _ => {
                let _ = writeln!(out, "OEPS: {} 0x{:X} {}", opc, op, name);
            }
        }
    }
    let _ = writeln!(out, "</code>");
    out
}

impl Gc<Code> {
    pub fn is_module_body(&self) -> bool {
        self.module.borrow().as_ref().map_or(false, |m| Gc::ptr_eq(&m.body, self))
    }
}

// ---- what the collector sees (heap.rs) ----

impl crate::heap::Trace for Closure {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.opt(&self.env)
    }
}
impl crate::heap::Trace for Lazy {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.env)
    }
}
/// a module and its code refer to each other, and the VM keeps modules for good: neither is ever
/// part of a cycle that can become garbage
impl crate::heap::Trace for Code {
    const MAY_CYCLE: bool = false;
}
impl crate::heap::Trace for Module {
    const MAY_CYCLE: bool = false;
}
