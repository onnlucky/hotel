// Decoded code: what the interpreter runs.
//
// The first time code runs its bytes are decoded: ops numbered without gaps (a match on them is one
// jump), operands read, and worked out where a lazy argument ends and a guard goes on. Common
// patterns then get an op of their own, in the place of the first op of the pattern, or of the last
// one; the others stay as they were. So such an op can always leave its work to the ops as they came.

use crate::code::*;
use crate::value::Value;
use crate::vm;

/// what the interpreter runs: the ops of the bytes, numbered without gaps (a match on them is one
/// jump), some in a variant with more worked out beforehand
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Op {
    // these use the value before them, and leave it as it is. n: LAST_USE for a store
    Store,    // a: slot
    RStore,   // a: slot, b: which result
    VStore,   // a: slot
    VRStore,  // a: slot, b: which result
    EVStore,  // d: depth, a: slot
    EVRStore, // d: depth, a: slot, b: which result
    /// a guard: its call when the value is true, else on from b
    CCall, // a: size, n: GUARD_BLOCK
    /// the name of the method (or field) to call on the value, the target of the MethodCall at b;
    /// c: past its invoke, n: MEMBER_INDEX for `value[i]` with a simple i
    Member, // a: index of the name in the data
    /// the right operand, of the OperCall at b, that the value is the left operand of. n: the op it
    /// is itself (a simple one), c: past the invoke
    OperRight,
    /// the condition of the IfCall is there: the one to do starts at b when it is true, at c when it
    /// is not (0: there is none); a: past the invoke, n: IF_ flags, d: the OP_IS_ of its function. Of an
    /// `and` or `or` too: that has only one to do, or it gives the condition
    IfThen,
    /// the invoke of the SetFieldCall at b: set the field to the value; a: the name in the data
    SetFieldValue,
    /// the invoke of the ReturnCall at b: return the value, from d scopes up; a: of its Global
    ReturnValue,
    /// the invoke of the OpAssignCall at b: the value is that of `x op= value`
    OpAssignValue,
    // these give a value; a lazy argument that starts with it ends at c. n: PLAIN_ARG for a simple one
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
    Arg,    // a: parameter, n: also NOT_THIS
    Local,  // a: slot
    Args,
    EnvArgs, // d: depth
    This,
    EnvThis, // d: depth
    /// a: index in the data. When the block only reads one value: n: the simple op that reads it from
    /// here, with d and b: its a (n 0: it does more). When it returns that value from the function
    /// around it n also has BLOCK_RETURNS, and d in its upper byte from how many scopes up of here
    Bind,
    VEnv,    // a: slot
    EVEnv,   // d: depth, a: slot
    EVGet,   // d: depth, a: slot
    /// a call of a method that is started by its Member, after its target
    MethodCall,
    /// a CallG of an operator, that is done by its OperRight when its left operand is there
    OperCall,
    /// a CallG of `return` with one value or none, that is done by its ReturnValue; b: where the value
    /// starts, or the ReturnValue
    ReturnCall,
    /// a CallG of _setfield on `this`, as a constructor has for each field, that is done by its
    /// SetFieldValue
    SetFieldCall,
    /// a CallG of _opassign, that is done by its OpAssignValue
    OpAssignCall,
    /// a call of `if`, `and` or `or`, that is done by its IfThen when its condition is there. (Its Global is left
    /// out, for the IfThen; its invoke has the Global's a, and as b where this is)
    IfCall,
    // calls: n CALL_ flags, a: size, b: index of the names in the data, d: how many are names
    Call,
    /// a call of a function (not a method): the next op gives it, a Global or a simple one
    CallG,
    /// a CallG of an operator with operands that only read (a var, an argument, an int, or such an
    /// operator again): done as a whole when all are Ints, else as the CallG it is. a: 2, b: past
    /// its invoke, d: how many calls it is
    Oper,
    /// the same for `x op= operand` on a var, a CallG of _opassign. a: 4
    OpAssign,
    /// a call that Vm::quick_whole does as a whole when it can: of _seal, the end of a constructor (b: past
    /// it), else the CallG it is; or, d WHOLE_CHANGE, one found by mark_changes (b: its Member): a MethodCall
    /// (n CALL_METHOD), or the CallG of _settable that is its target
    Whole,
    /// the whole call of `break` or `continue`, else the CallG it is. n: JUMP_CONTINUE, b: past it
    Jump,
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
    /// the value is a part of a call that is not started yet: not of the innermost started one
    #[inline]
    pub fn takes_part(self) -> bool {
        self >= Op::Member && self <= Op::OpAssignValue
    }
    fn is_store(self) -> bool {
        self <= Op::EVRStore
    }
    /// is it the start of a call
    pub fn is_call(self) -> bool {
        self == Op::CCall || (self >= Op::MethodCall && self <= Op::Jump)
    }
    /// is it the end of a call
    pub fn is_invoke(self) -> bool {
        matches!(self, Op::Invoke | Op::InvokeC | Op::OpAssignValue | Op::ReturnValue | Op::SetFieldValue)
    }
    /// only reads one value, and never throws (see Vm::simple_value)
    pub fn is_simple(self) -> bool {
        matches!(
            self,
            Op::Null | Op::True | Op::False | Op::Int | Op::Module | Op::Local | Op::Arg | Op::Env | Op::EVGet | Op::EnvArg
        )
    }
    /// a store or guard uses the value before it, only then it is an argument or a result
    #[inline]
    pub fn uses_value(self) -> bool {
        self <= Op::OpAssignValue
    }
}

/// decode the ops of code (well formed, see scan). A pc everywhere in the VM is an index in this
pub fn decode(code: &Code) -> Box<[Instr]> {
    let ops = &code.ops;
    let module = &code.module();
    let data = &module.data;
    let mut ins: Vec<Instr> = Vec::with_capacity(ops.len() / 2 + 1);
    let mut pc = 0;
    let mut open: Vec<(usize, usize)> = vec![]; // the calls not yet invoked, how many parts they have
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
                    OP_ARG => {
                        if code.args.get(i.a as usize).is_some_and(|s| !s.this) {
                            i.n = NOT_THIS;
                        }
                        Op::Arg
                    }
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
                let (call, _) = open.pop().expect("invoke without call");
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
                open.push((ins.len(), 0));
                if op == OP_CCALL {
                    Op::CCall
                } else {
                    Op::Call
                }
            }
        };
        ins.push(i);
        if i.op == Op::End {
            break;
        }
        // a value is there: a part of the innermost call, when nothing uses it first
        let used = matches!(ops[pc], OP_STORE | OP_RSTORE | OP_VSTORE | OP_VRSTORE | OP_EVSTORE | OP_EVRSTORE | OP_CCALL);
        if used || matches!(i.op, Op::Call | Op::CCall | Op::InvokeC | Op::Stmt) {
            continue;
        }
        if let Some((call, parts)) = open.last_mut() {
            *parts += 1;
            let native = if *parts == 2 { known_if(&ins[*call..], module) } else { None };
            if let Some(native) = native {
                let global = ins.remove(*call + 1);
                ins[*call].op = Op::IfCall;
                for (c, invoke) in close.iter_mut().filter(|(c, _)| *c > *call) {
                    *c -= 1;
                    *invoke -= 1;
                }
                let past = (ins.len() - *call) as u32;
                ins.push(Instr { op: Op::IfThen, n: 0, d: native as u16, a: global.a, b: past, c: 0 });
            }
        }
    }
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
    for &(call, invoke) in close.iter() {
        ins[call].c = ends[invoke + 1];
    }
    for at in 0..ins.len() {
        let next = ins.get(at + 1);
        let gives_fn = |i: &Instr| i.op == Op::Global || i.op.is_simple();
        if ins[at].op == Op::Call && ins[at].n & CALL_METHOD == 0 && next.is_some_and(gives_fn) && !ins[at + 2].op.uses_value() {
            ins[at].op = Op::CallG;
        }
    }
    for at in 0..ins.len() {
        match ins[at].op {
            Op::Bind => {
                let read = match data.get(ins[at].a as usize) {
                    Some(Value::Code(block)) => read_of(block, code, module),
                    _ => None,
                };
                if let Some(r) = read {
                    ins[at] = Instr { n: r.op as u8 | r.n, d: r.d, b: r.a, ..ins[at] };
                }
            }
            Op::CCall if ins[at].a == 0 && ins[at + 1].op == Op::Bind && ins[at + 2].op == Op::InvokeC => {
                ins[at].n = GUARD_BLOCK;
            }
            _ => {}
        }
    }
    // (last: what uses a value changes with these)
    mark_methods(&mut ins, module);
    mark_ifs(&mut ins, module, &close);
    mark_operators(&mut ins, module, &close);
    mark_changes(&mut ins, module);
    for at in 0..ins.len() - 1 {
        let next = ins[at + 1].op;
        let past = if ins[at].op == Op::Oper { ins[ins[at].b as usize].op } else { next };
        if (ins[at].op.is_simple() || ins[at].op == Op::Oper) && !past.uses_value() {
            ins[at].n |= PLAIN_ARG;
        } else if ins[at].op.is_store() && next == Op::Stmt {
            // a last statement leaves its value for the end of the code
            if ins[at + 1..].iter().find(|i| i.op != Op::Stmt).is_some_and(|i| i.op != Op::End) {
                ins[at].n = LAST_USE;
            }
        }
    }
    ins.into()
}

/// the simple op that gives in outer what block does, when that is all it does: read one value, and
/// maybe return it
fn read_of(block: &Code, outer: &Code, module: &Module) -> Option<Instr> {
    let ops = &block.ops;
    if ops.first() != Some(&OP_STMT) || !block.args.is_empty() {
        return None;
    }
    let mut pc = 1;
    let mut i = Instr { op: Op::Null, n: 0, d: 0, a: 0, b: 0, c: 0 };
    // `return x`, or `return`
    let mut returns = None;
    if ops[pc] == OP_FCALL {
        pc += 1;
        let size = read_size(ops, &mut pc);
        if size > 2 || ops[pc] != OP_GLOBAL {
            return None;
        }
        pc += 1;
        let native = match module.linked.borrow().get(read_size(ops, &mut pc)) {
            Some(Value::Native(n)) => n.op.get(),
            _ => 0,
        };
        if native != vm::OP_IS_RETURN || ops[pc] != OP_INT {
            return None;
        }
        pc += 1;
        let depth = read_size(ops, &mut pc);
        if depth == 0 || depth > 255 {
            return None;
        }
        returns = Some(depth as u16 - 1);
        if size == 1 {
            i.n = BLOCK_RETURNS;
            i.d = (depth as u16 - 1) << 8;
            return (ops[pc..] == [OP_INVOKE, OP_END]).then_some(i);
        }
    }
    let op = *ops.get(pc)?;
    pc += 1;
    match op {
        OP_NULL => {}
        OP_TRUE => i.op = Op::True,
        OP_FALSE => i.op = Op::False,
        OP_INT => {
            i.op = Op::Int;
            i.a = read_size(ops, &mut pc) as u32;
        }
        OP_MODULE => match read_ref(ops, &mut pc) {
            Ref::Data(at) => {
                i.op = Op::Module;
                i.a = at as u32;
            }
            Ref::Lit(Value::Null) => {}
            Ref::Lit(Value::Bool(b)) => i.op = if b { Op::True } else { Op::False },
            _ => return None,
        },
        op @ (OP_ENV | OP_EVGET | OP_ENVARG) => {
            let depth = read_size(ops, &mut pc);
            i.a = read_size(ops, &mut pc) as u32;
            i.d = depth.saturating_sub(1) as u16;
            i.op = match (op, depth) {
                (OP_ENVARG, 0) if outer.args.get(i.a as usize).is_some_and(|s| !s.this) => Op::Arg,
                (OP_ENVARG, 0) => return None,
                (OP_ENVARG, _) => Op::EnvArg,
                (_, 0) => Op::Local,
                (OP_ENV, _) => Op::Env,
                _ => Op::EVGet,
            };
        }
        _ => return None,
    }
    let Some(depth) = returns else { return (ops.get(pc) == Some(&OP_END)).then_some(i) };
    if i.d > 255 {
        return None;
    }
    i.n = BLOCK_RETURNS;
    i.d |= depth << 8;
    (ops[pc..] == [OP_INVOKE, OP_END]).then_some(i)
}

/// which of the native `if`, `and` and `or` ins is a call of, up to its condition (OP_IS_)
fn known_if(ins: &[Instr], module: &Module) -> Option<u8> {
    let native = match module.linked.borrow().get(ins[1].a as usize) {
        Some(Value::Native(n)) if ins[1].op == Op::Global => n.op.get(),
        _ => 0,
    };
    let call = &ins[0];
    let known = match native {
        vm::OP_IS_IF => call.n & !CALL_NAMES == 0,
        vm::OP_IS_AND | vm::OP_IS_OR => call.n == 0 && call.a == 2,
        _ => false,
    };
    (known && call.op == Op::Call && !ins.iter().any(|i| i.op == Op::Stmt)).then_some(native)
}

/// where the IfThen of each `if` goes on
fn mark_ifs(ins: &mut [Instr], module: &Module, close: &[(usize, usize)]) {
    let mut invokes = vec![0; ins.len()];
    for &(call, invoke) in close {
        invokes[call] = invoke;
    }
    for at in 0..ins.len() {
        if ins[at].op != Op::IfThen {
            continue;
        }
        let (global, call) = (ins[at].a, at - ins[at].b as usize);
        let invoke = invokes[call];
        let i = match if_parts(ins, module, call, at, invoke) {
            Some([(then, then_lazy), (els, else_lazy)]) => {
                let n = if then_lazy { IF_THEN_LAZY } else { 0 } | if else_lazy { IF_ELSE_LAZY } else { 0 };
                Instr { n, b: then as u32, c: els as u32, ..ins[at] }
            }
            None => Instr { n: IF_AS_CALL, ..ins[at] },
        };
        let i = match i.d as u8 {
            _ if i.n == IF_AS_CALL => i,
            vm::OP_IS_AND => Instr { n: i.n | IF_ELSE_ITSELF, ..i },
            vm::OP_IS_OR => Instr { n: i.n << 1 | IF_ELSE_ITSELF, b: 0, c: i.b, ..i },
            _ => i,
        };
        ins[at] = Instr { a: invoke as u32 + 1, ..i };
        ins[invoke].a = global;
        ins[invoke].b = call as u32;
    }
}

/// where the then and the else of an `if` start, and if that is a lazy argument (else it is the Bind
/// of a block); None when its arguments are any others
fn if_parts(ins: &[Instr], module: &Module, call: usize, at: usize, invoke: usize) -> Option<[(usize, bool); 2]> {
    let i = &ins[call];
    let names = match module.data.get(i.b as usize) {
        Some(Value::List(names)) if i.n & CALL_NAMES != 0 => &names.items[..],
        _ => &[],
    };
    let mut parts = [(0, false); 2];
    let (mut pc, mut positional) = (at + 1, 0);
    for arg in 0..i.a as usize {
        let (part, block) = match names.get(arg) {
            Some(Value::Str(s)) if arg > 0 && s.as_str() == "block" => (0, true),
            Some(Value::Str(s)) if arg > 0 && s.as_str() == "else" => (1, true),
            Some(Value::Str(_)) => return None,
            _ if arg == 0 => continue, // the condition
            _ => {
                positional += 1;
                (positional - 1, false)
            }
        };
        if part > 1 || parts[part].0 != 0 || block && (ins[pc].op != Op::Bind || ins[pc + 1].op.uses_value()) {
            return None;
        }
        parts[part] = (pc, !block);
        pc = if block { pc + 1 } else { ins[pc].c as usize };
    }
    (pc == invoke).then_some(parts)
}

/// a call of a method by name is started where the name is, when its target is known: until then it
/// needs nothing
fn mark_methods(ins: &mut [Instr], module: &Module) {
    let mut open: Vec<(usize, usize)> = vec![]; // the calls not yet invoked, how many parts they have
    let mut names: Vec<Option<usize>> = vec![None; ins.len()]; // per call its Member
    for at in 0..ins.len() - 1 {
        match ins[at].op {
            op if op.is_call() => {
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
                    let (call, i) = (ins[name.1], ins[name.0]);
                    let is_get = matches!(&module.data[i.a as usize], Value::Str(s) if s.as_str() == "get");
                    let index = is_get && call.a == 1 && call.n == CALL_METHOD && at == name.0 + 2 && ins[at - 1].op.is_simple();
                    let n = if index { MEMBER_INDEX } else { 0 };
                    ins[name.0] = Instr { op: Op::Member, n, b: name.1 as u32, c: at as u32 + 1, ..i };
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

/// Instr::n of a store: nothing reads the value after it
pub const LAST_USE: u8 = 1;
/// Instr::n of an Arg: it is not `this`
pub const NOT_THIS: u8 = 1;
/// Instr::n of a simple op, or an Oper (whose other bits are CALL_ flags): where a call has its
/// function, this is an argument of it as it is
pub const PLAIN_ARG: u8 = 32;

/// Instr::n of an IfThen: the then or the else is a lazy argument, not a block
pub const IF_THEN_LAZY: u8 = 1;
pub const IF_ELSE_LAZY: u8 = 2;
/// Instr::n of an IfThen: where there is nothing to do it gives the condition, not null
pub const IF_ELSE_ITSELF: u8 = 4;
/// Instr::n of an IfThen: always make the call
pub const IF_AS_CALL: u8 = 8;

/// in Instr::n of a Bind, with an op
pub const BLOCK_RETURNS: u8 = 128;

/// Instr::n of a Jump
pub const JUMP_CONTINUE: u8 = 32;

/// Instr::n of a CCall: what it calls is the block that follows
pub const GUARD_BLOCK: u8 = 32;

/// Instr::n of a Member
pub const MEMBER_INDEX: u8 = 1;

/// how many calls an Oper may be: working it out nests on the host stack
const MAX_OPER: u16 = 8;

/// Instr::d of a Whole
pub const WHOLE_CHANGE: u16 = 1;

/// past the operand at, a simple op or an Oper
pub fn past_operand(ins: &[Instr], at: usize) -> Option<usize> {
    match ins[at].op {
        Op::Oper => Some(ins[at].b as usize),
        op if op.is_simple() => Some(at + 1),
        _ => None,
    }
}

/// calls of `set` and `add` whose target and arguments only read: the interpreter does those of a
/// MutableList as a whole (Vm::quick_whole). The target of `x[i] = v` is `_settable(x)`
fn mark_changes(ins: &mut [Instr], module: &Module) {
    for at in 0..ins.len() {
        let i = ins[at];
        if i.op != Op::Member || ins[i.b as usize].n != CALL_METHOD {
            continue;
        }
        let call = i.b as usize;
        let settable = ins[call + 1].op == Op::CallG && ins[call + 1].n == 0 && ins[call + 1].a == 1;
        let target = if settable { call + 3 } else { call + 1 };
        if !ins[target].op.is_simple() || at != target + if settable { 2 } else { 1 } {
            continue;
        }
        let Some(Value::Str(name)) = module.data.get(i.a as usize) else { continue };
        let first = past_operand(ins, at + 1);
        let past = match (name.as_str(), ins[call].a) {
            ("set", 2) => first.and_then(|v| past_operand(ins, v)),
            ("add", 1) if !settable => first,
            _ => None,
        };
        if past == Some(i.c as usize - 1) {
            let start = if settable { call + 1 } else { call };
            ins[start] = Instr { op: Op::Whole, d: WHOLE_CHANGE, b: at as u32, ..ins[start] };
        }
    }
}

/// Calls of the operators the interpreter does itself: an Oper when both operands are simple, or
/// OpAssign; done by an OperRight when the right one is simple (`f(x) + 1`), by an OpAssignValue for
/// any `x op= value`. close has the invoke of each call
fn mark_operators(ins: &mut [Instr], module: &Module, close: &[(usize, usize)]) {
    let linked = module.linked.borrow();
    // is i a global that is the native op now (one of FAST_ for an operator)
    let native = |i: &Instr| match linked.get(i.a as usize) {
        Some(Value::Native(n)) if i.op == Op::Global => n.op.get(),
        _ => 0,
    };
    let is_operator = |i: &Instr| (vm::FAST_ADD..=vm::FAST_GTE).contains(&native(i));
    // the operand of an Oper at: past it, and how many calls it is
    let operand = |ins: &[Instr], at: usize| -> Option<(usize, u16)> {
        let i = ins.get(at)?;
        match i.op {
            Op::Int | Op::Local | Op::Arg | Op::Env | Op::EVGet | Op::EnvArg => Some((at + 1, 0)),
            Op::Oper => Some((i.b as usize, i.d)),
            _ => None,
        }
    };
    // from the end: operands before the operator they are of
    let mut calls: Vec<(usize, usize)> = close.to_vec();
    calls.sort_by(|a, b| b.cmp(a));
    for (at, invoke) in calls {
        let i = ins[at];
        if i.op != Op::CallG || i.n != 0 || ins[invoke].op != Op::Invoke {
            continue;
        }
        let whole = |n: u16, op: Op| (n <= MAX_OPER).then_some(Instr { op, b: invoke as u32 + 1, d: n, ..i });
        if i.a == 2 && is_operator(&ins[at + 1]) {
            let both = operand(ins, at + 2).and_then(|(right, n)| {
                let (end, m) = operand(ins, right)?;
                (end == invoke).then_some(n + m + 1)
            });
            if let Some(oper) = both.and_then(|n| whole(n, Op::Oper)) {
                ins[at] = oper;
            } else if ins[invoke - 1].op.is_simple() && (ins[invoke - 1].op != Op::Arg || ins[invoke - 1].n & NOT_THIS != 0) {
                let right = &mut ins[invoke - 1];
                *right = Instr { op: Op::OperRight, n: right.op as u8, b: at as u32, c: invoke as u32 + 1, ..*right };
                ins[at].op = Op::OperCall;
            }
        } else if i.a == 1 && matches!(native(&ins[at + 1]), vm::OP_IS_BREAK | vm::OP_IS_CONTINUE) {
            // its argument is a list of ints (where to, that it does not use)
            let list = ins[at + 2];
            let plain = list.op == Op::CallG
                && native(&ins[at + 3]) == vm::OP_IS_LIST
                && at + 4 + list.a as usize == invoke - 1
                && ins[at + 4..invoke - 1].iter().all(|i| i.op == Op::Int);
            if plain && !ins[invoke + 1].op.uses_value() {
                let n = if native(&ins[at + 1]) == vm::OP_IS_CONTINUE { JUMP_CONTINUE } else { 0 };
                ins[at] = Instr { op: Op::Jump, n, b: invoke as u32 + 1, ..i };
            }
        } else if native(&ins[at + 1]) == vm::OP_IS_SETFIELD {
            if i.a == 3 && ins[at + 2].op == Op::This && ins[at + 3].op == Op::Module && !ins[at + 4].op.uses_value() {
                ins[invoke] = Instr { op: Op::SetFieldValue, a: ins[at + 3].a, b: at as u32, ..ins[invoke] };
                ins[at].op = Op::SetFieldCall;
            }
        } else if native(&ins[at + 1]) == vm::OP_IS_SEAL {
            if i.a == 2 && ins[at + 2].op == Op::This && ins[at + 3].op == Op::Arg && invoke == at + 4 {
                ins[at] = Instr { op: Op::Whole, b: invoke as u32 + 1, ..i };
            }
        } else if native(&ins[at + 1]) == vm::OP_IS_RETURN && (i.a == 1 || i.a == 2) && ins[at + 2].op == Op::Int {
            // (the scope is always an int; what follows a value is not part of it)
            let depth = ins[at + 2].a as u16;
            if depth as u32 == ins[at + 2].a && !ins[at + 3].op.uses_value() {
                ins[invoke] = Instr { op: Op::ReturnValue, a: ins[at + 1].a, b: at as u32, d: depth, ..ins[invoke] };
                ins[at] = Instr { op: Op::ReturnCall, b: at as u32 + 3, ..i };
            }
        } else if i.a == 4 && native(&ins[at + 1]) == vm::OP_IS_OPASSIGN {
            let [env, slot, op] = ins[at + 2..at + 5] else { continue };
            if !matches!(env.op, Op::VEnv | Op::EVEnv) || slot.op != Op::Int || !is_operator(&op) {
                continue;
            }
            let value = operand(ins, at + 5).filter(|(end, _)| *end == invoke);
            if let Some(oper) = value.and_then(|(_, n)| whole(n + 1, Op::OpAssign)) {
                ins[at] = oper;
            } else {
                ins[at].op = Op::OpAssignCall;
                ins[invoke] = Instr { op: Op::OpAssignValue, b: at as u32, c: invoke as u32 + 1, ..ins[invoke] };
            }
        }
    }
}
