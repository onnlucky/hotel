// Bytecode: modules, code, closures and lazy arguments, and the loader of `.tlb` files.
//
// The format is the one the hotel compiler (modules/compiler.tl) writes:
// "tl01", then a count and that many values; a module ends with its list of global names (links)
// and its main code. Values refer back to earlier ones by index.
//
// Security note: `.tlb` bytecode is a trusted cache of local compiler output — external or
// untrusted code must be supplied as source and compiled, not loaded as raw bytecode. The loader
// validates structural integrity, varint bounds, and flat table indices so corrupt or truncated
// `.tlb` files fail cleanly with an error rather than panicking.

use std::cell::{Cell, OnceCell, RefCell};

use num_bigint::{BigInt, Sign};

use crate::collections::{empty_list, List, Object};
pub use crate::decode::*;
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

/// what main code takes from the frame it continues from, which has base names: the locals (slot, index there)
pub struct Imports {
    pub base: usize,
    pub slots: Vec<(usize, usize)>,
}

pub struct Code {
    /// set once the module is made; cleared by the cycle collector when the module becomes garbage
    pub module: RefCell<Option<Gc<Module>>>,
    pub debug: DebugInfo,
    pub argspec: Gc<List>,
    pub args: Vec<ArgSpec>,
    pub has_lazy: bool,
    pub localnames: Gc<List>,
    pub localvars: Option<Gc<List>>,
    /// for main code that continues from an earlier frame
    pub imports: Option<Box<Imports>>,
    pub locals: usize,
    pub calldepth: Cell<usize>,
    pub ops: Box<[u8]>,
    instrs: OnceCell<Box<[Instr]>>, // the ops decoded, when the code first runs
    pub stmts: Vec<usize>,          // where the OP_STMTs are (as an index in instrs)
    pub trace: RefCell<Option<std::rc::Rc<crate::trace::TraceInfo>>>, // what the live editor traces of it
}

impl Code {
    pub fn module(&self) -> Gc<Module> {
        self.module.borrow().as_ref().expect("code without module").clone()
    }
    #[inline(always)]
    pub fn module_ref(&self) -> std::cell::Ref<'_, Module> {
        std::cell::Ref::map(self.module.borrow(), |m| &**m.as_ref().expect("code without module"))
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
        let count = |i: &Instr| match i.op {
            Op::IfCall => 2, // with its Global
            op => (op == Op::Global || op.is_call() || op.is_invoke()) as usize,
        };
        let instrs = self.instrs();
        instrs[..pc.min(instrs.len())].iter().map(count).sum()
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
        if size == 0 {
            return Err("empty bignum".into());
        }
        if (size as u64) * 8 > number::MAX_BIG_BITS {
            return Err("bignum too large".into());
        }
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
    fn bytecode(&mut self, size: usize, data: &[Value], codes: &Codes, max_global: &mut usize) -> LoadResult<Value> {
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
        let imports = match (get(&debuginfo, "base"), get(&debuginfo, "imports")) {
            (Some(Value::Int(base)), Some(Value::List(l))) => {
                let at = |v: &Value| match v {
                    Value::Int(n) if *n >= 1 => Ok(*n as usize - 1),
                    _ => Err("bad imports".to_string()),
                };
                let mut slots = vec![];
                for p in l.items.chunks(2) {
                    let [slot, from] = p else { return Err("bad imports".into()) };
                    let (slot, from) = (at(slot)?, at(from)?);
                    if slot >= localnames.items.len() || from as i64 >= base {
                        return Err("bad imports".into());
                    }
                    slots.push((slot, from));
                }
                Some(Box::new(Imports { base: base.max(0) as usize, slots }))
            }
            _ => None,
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
                    let lazy = l.items.get(2).is_some_and(|v| v.truthy());
                    has_lazy |= lazy;
                    let name = l.items.first().and_then(|n| n.as_sym());
                    args.push(ArgSpec {
                        this: name.as_ref().is_some_and(|n| n.as_str() == "this"),
                        name,
                        default: l.items.get(1).cloned(),
                        lazy,
                        undef: l.items.get(3).is_some_and(|v| v.truthy()),
                    });
                }
                _ => args.push(ArgSpec { name: None, default: None, lazy: false, this: false, undef: false }),
            }
        }
        let locals = localnames.items.len();
        let (calldepth, stmts, code_max_global) = scan(&ops, locals, data)?;
        *max_global = (*max_global).max(code_max_global);
        let code = gc(Code {
            module: Default::default(),
            debug,
            argspec,
            args,
            has_lazy,
            localnames,
            localvars,
            imports,
            locals,
            calldepth: Cell::new(calldepth),
            ops,
            instrs: Default::default(),
            stmts,
            trace: RefCell::new(None),
        });
        codes.borrow_mut().push(code.clone());
        Ok(Value::Code(code))
    }

    fn sized(&mut self, b1: u8, data: &[Value], codes: &Codes, max_global: &mut usize) -> LoadResult<Value> {
        let size = self.size()?;
        // everything in it takes a byte or more, so a broken size reserves no memory
        if size > self.left() {
            return Err("not enough data".into());
        }
        match b1 {
            0xE0 => self.string(size),
            0xE1 => self.list(size, data),
            0xE2 => Err("unimplemented: set".into()),
            0xE3 => self.map(size, data),
            0xE4 => Err("unimplemented: raw".into()),
            0xE5 => self.bytecode(size, data, codes, max_global),
            0xE6 => self.bignum(size),
            0xE7 => self.decimal(size),
            _ => Err("not a sized value".into()),
        }
    }

    fn value(&mut self, data: &[Value], codes: &Codes, max_global: &mut usize) -> LoadResult<Value> {
        let b1 = self.byte()?;
        let size = (b1 & 0x1F) as usize;
        match b1 & 0xE0 {
            0x00 => self.string(size),
            0x20 => self.list(size, data),
            0x40 => Err("not implemented: set".into()),
            0x60 => self.map(size, data),
            0x80 => Err("not implemented: raw".into()),
            0xA0 => self.bytecode(size, data, codes, max_global),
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
            0xE0 => self.sized(b1, data, codes, max_global),
            _ => Err("unable to read value".into()),
        }
    }
}

/// bounds-checked varint size reader for load-time validation
fn try_read_size(ops: &[u8], pc: &mut usize) -> LoadResult<usize> {
    let mut res: usize = 0;
    for _ in 0..10 {
        let b = *ops.get(*pc).ok_or("truncated operand")?;
        *pc += 1;
        if b < 0x80 {
            return Ok((res << 7) | b as usize);
        }
        res = (res << 6) | (b & 0x3F) as usize;
    }
    Err("operand too long".into())
}

/// bounds-checked reference operand reader for load-time validation
fn try_read_ref(ops: &[u8], pc: &mut usize) -> LoadResult<Ref> {
    let b = *ops.get(*pc).ok_or("truncated operand")?;
    if b > 0xC0 {
        *pc += 1;
        return Ok(Ref::Lit(decode_lit(b)));
    }
    Ok(Ref::Data(try_read_size(ops, pc)?))
}

/// an operand that says how many scopes up
fn read_depth(ops: &[u8], pc: &mut usize) -> LoadResult<()> {
    u16::try_from(try_read_size(ops, pc)?).map(|_| ()).map_err(|_| "scopes nested too deep".into())
}

/// the call depth, statements and highest global index of code, and whether it is well formed
fn scan(ops: &[u8], locals: usize, data: &[Value]) -> LoadResult<(usize, Vec<usize>, usize)> {
    let (mut depth, mut maxdepth, mut max_global) = (0usize, 0usize, 0usize);
    let mut stmts = vec![];
    let mut pc = 0;
    let mut at = 0; // how many ops before this one
    let check_local = |slot: usize| -> LoadResult<()> {
        if slot >= locals {
            return Err("local slot out of range".into());
        }
        Ok(())
    };
    let check_data = |r: Ref| -> LoadResult<Option<&Value>> {
        match r {
            Ref::Lit(_) => Ok(None),
            Ref::Data(i) => data.get(i).map(Some).ok_or_else(|| "data index out of range".into()),
        }
    };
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
            OP_INT | OP_SYSTEM | OP_ARG => {
                try_read_size(ops, &mut pc)?;
            }
            OP_GLOBAL => {
                let idx = try_read_size(ops, &mut pc)?;
                max_global = max_global.max(idx.saturating_add(1));
            }
            OP_LOCAL | OP_VGET | OP_STORE | OP_VSTORE | OP_VENV => {
                check_local(try_read_size(ops, &mut pc)?)?;
            }
            OP_ENVARGS | OP_ENVTHIS => read_depth(ops, &mut pc)?,
            OP_MODULE => {
                check_data(try_read_ref(ops, &mut pc)?)?;
            }
            OP_BIND => {
                match check_data(try_read_ref(ops, &mut pc)?)? {
                    Some(Value::Code(_)) => {}
                    _ => return Err("bind target is not code".into()),
                }
            }
            OP_RSTORE | OP_VRSTORE => {
                try_read_size(ops, &mut pc)?;
                check_local(try_read_size(ops, &mut pc)?)?;
            }
            OP_ENV | OP_EVGET | OP_ENVARG | OP_EVSTORE | OP_EVENV => {
                read_depth(ops, &mut pc)?;
                try_read_size(ops, &mut pc)?;
            }
            OP_EVRSTORE => {
                try_read_size(ops, &mut pc)?;
                read_depth(ops, &mut pc)?;
                try_read_size(ops, &mut pc)?;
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
                try_read_size(ops, &mut pc)?;
                depth += 1;
            }
            OP_MCALLN | OP_FCALLN | OP_BCALLN | OP_MCALLNS => {
                try_read_size(ops, &mut pc)?;
                check_data(try_read_ref(ops, &mut pc)?)?;
                depth += 1;
            }
            _ => return Err(format!("not an opcode: {} ({})", op, op_name(op))),
        }
    }
    if depth != 0 {
        return Err("call without invoke".into());
    }
    Ok((maxdepth, stmts, max_global))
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
        let mut max_global = 0usize;
        let res: LoadResult<()> = (|| {
            let b1 = r.byte()?;
            if b1 & 0xC0 == 0xC0 {
                return Err("module is a single value".into());
            }
            let size = r.decode_ref2(b1)?;
            // a value takes a byte or more
            if size > r.left() {
                return Err("not enough data".into());
            }
            for _ in 0..size {
                let v = r.value(&data, weak, &mut max_global)?;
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
                        if max_global > links.len() {
                            err = Some("global index out of range".into());
                        } else {
                            body = Some(c.clone());
                        }
                    }
                    _ => err = Some("modules end with a linker list and code".into()),
                }
            }
        }
        let body = body.unwrap_or_else(|| empty_code(weak));
        let linked = RefCell::new(vec![Value::Unknown; links.len()]);
        gc(Module { name, data, links, linked, body })
    };
    if let Some(e) = err {
        return Err(e);
    }
    for c in codes.into_inner() {
        *c.module.borrow_mut() = Some(module.clone());
    }
    Ok(module)
}

fn empty_code(codes: &Codes) -> Gc<Code> {
    let code = gc(Code {
        module: Default::default(),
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
        imports: None,
        locals: 0,
        calldepth: Cell::new(0),
        ops: Box::new([OP_END]),
        instrs: Default::default(),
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
            a.default.as_ref().map(&p).unwrap_or_else(|| "<none>".into()),
            a.lazy
        );
    }
    let _ = writeln!(out, " </args>");
    let _ = writeln!(out, " <locals>");
    for (i, n) in code.localnames.items.iter().enumerate() {
        let var = code.localvars.as_ref().is_some_and(|l| l.items.get(i).is_some_and(|v| v.truthy()));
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
        self.module.borrow().as_ref().is_some_and(|m| Gc::ptr_eq(&m.body, self))
    }
}

// ---- what the collector sees (heap.rs) ----

impl crate::heap::Trace for Closure {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.code);
        t.opt(&self.env);
    }
}
impl crate::heap::Trace for Lazy {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.env)
    }
}
impl crate::heap::Trace for Code {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Ok(m) = self.module.try_borrow() {
            t.opt(&m);
        }
        t.value(&self.debug.line);
        t.value(&self.debug.offset);
        t.value(&self.debug.text);
        t.gc(&self.debug.lines);
        t.gc(&self.debug.pos);
        t.gc(&self.argspec);
        for a in &self.args {
            if let Some(d) = &a.default {
                t.value(d);
            }
        }
        t.gc(&self.localnames);
        t.opt(&self.localvars);
        if let Ok(tr) = self.trace.try_borrow() {
            if let Some(info) = tr.as_ref() {
                if let Some(body) = &info.body {
                    t.value(body);
                }
            }
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut m) = self.module.try_borrow_mut() {
            *m = None;
        }
        if let Ok(mut tr) = self.trace.try_borrow_mut() {
            *tr = None;
        }
    }
}
impl crate::heap::Trace for Module {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.values(&self.data);
        if let Ok(linked) = self.linked.try_borrow() {
            t.values(linked.iter());
        }
        t.gc(&self.body);
    }
    fn clear_cells(&self) {
        if let Ok(mut linked) = self.linked.try_borrow_mut() {
            linked.clear();
        }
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
    fn loaded_module_is_collected_when_dropped() {
        let dropped = Rc::new(Cell::new(false));
        {
            let m = load_module(include_bytes!("boot/init.tlb"), Str::new("<test>")).unwrap();
            m.linked.borrow_mut().push(Value::Opaque(gc_opaque(DropFlag(dropped.clone()))));
        }
        collect();
        assert!(dropped.get(), "Module/Code cycle leaked after drop + collect()");
    }

    /// Build a minimal synthetic `.tlb` with 0 locals, empty links, and the given bytecode ops.
    fn synthetic_tlb(ops: &[u8]) -> Vec<u8> {
        let mut out = b"tl01".to_vec();
        out.push(3); // 3 values: [0]=empty object (debug), [1]=empty list (argspec/localnames/links), [2]=code
        out.push(0x60); // [0]: empty object {}
        out.push(0x20); // [1]: empty list []
        // [2]: bytecode value: name=null (0xC0), argspec=[1], localnames=[1], debug=[0], ops...
        let body_len = 4 + ops.len();
        out.push(0xE5);
        out.push(body_len as u8);
        out.push(0xC0); // name = null
        out.push(1); // argspec = []
        out.push(1); // localnames = []
        out.push(0); // debuginfo = {} (also skips localvars)
        out.extend_from_slice(ops);
        out
    }

    #[test]
    fn load_module_rejects_corrupt_and_out_of_bounds_bytecode() {
        // 1. Empty bignum (0xE6 size=0) must return Err, not panic on b[0]
        let empty_big = [b't', b'l', b'0', b'1', 1, 0xE6, 0];
        assert!(load_module(&empty_big, Str::new("<bad>")).is_err());

        // 2. Truncated multi-byte operand before OP_END must return Err, not panic
        let trunc = synthetic_tlb(&[OP_INT, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, OP_END]);
        assert!(load_module(&trunc, Str::new("<bad>")).is_err());

        // 3. Out-of-range local slot
        let bad_local = synthetic_tlb(&[OP_LOCAL, 0, OP_END]);
        assert_eq!(load_module(&bad_local, Str::new("<bad>")).err().as_deref(), Some("local slot out of range"));

        // 4. Out-of-range global index (links is empty)
        let bad_global = synthetic_tlb(&[OP_GLOBAL, 0, OP_END]);
        assert_eq!(load_module(&bad_global, Str::new("<bad>")).err().as_deref(), Some("global index out of range"));

        // 5. Out-of-range data index in OP_MODULE
        let bad_data = synthetic_tlb(&[OP_MODULE, 99, OP_END]);
        assert_eq!(load_module(&bad_data, Str::new("<bad>")).err().as_deref(), Some("data index out of range"));

        // 6. OP_BIND targeting non-code (index 0 is {})
        let bad_bind = synthetic_tlb(&[OP_BIND, 0, OP_END]);
        assert_eq!(load_module(&bad_bind, Str::new("<bad>")).err().as_deref(), Some("bind target is not code"));

        // 7. Valid empty code still loads cleanly
        let ok = synthetic_tlb(&[OP_NULL, OP_END]);
        assert!(load_module(&ok, Str::new("<ok>")).is_ok());
    }

    /// a size in a broken file may be anything: it is an error, and no memory is reserved for it
    #[test]
    fn sizes_past_the_end_of_a_module_are_errors() {
        let huge = [0xBF, 0xBF, 0xBF, 0xBF, 0x7F];
        for kind in [0xE0, 0xE1, 0xE3, 0xE5, 0xE6, 0xE7] {
            // one value, of that kind and size, with little after it
            let buf = [b"tl01".as_slice(), &[1, kind], &huge, &[0xC0; 8]].concat();
            assert!(load_module(&buf, Str::new("<huge>")).is_err(), "kind {kind:x}");
        }
        let buf = [b"tl01".as_slice(), &huge, &[0xC0; 8]].concat();
        assert_eq!(load_module(&buf, Str::new("<many>")).err().unwrap(), "not enough data");
    }
}
