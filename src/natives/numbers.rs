// The methods of the numbers and of Bool that are not operators of core.rs: toString in a base, precision, hash, the operator methods, Float(), Decimal() and
// Decimal.precision/rounding.

use num_bigint::BigInt;

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::number::{self, Rounding};
use crate::ops::value_hash;
use crate::value::Value;
use crate::vm::{Flow, NativeFrame, Step, Vm};

fn this(args: &Args) -> Value {
    args.target.clone().unwrap_or(Value::Null)
}

fn base_arg(args: &Args) -> i64 {
    match args.get(0) {
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Dec(_) | Value::Big(_))) => number::to_i64(v),
        _ => 10,
    }
}

/// toString(base=10) of an Int or a bignum: 2, 8, 10 or 16
pub fn int_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = this(args);
    let n: BigInt = match &v {
        Value::Int(i) => BigInt::from(*i),
        Value::Big(b) => (**b).clone(),
        _ => return vm.fail("expected an Int"),
    };
    let base = base_arg(args);
    let s = match base {
        2 | 8 | 10 | 16 => n.to_str_radix(base as u32),
        _ => return vm.fail("base must be 10 (default), 2, 8 or 16"),
    };
    Value::string(s).into()
}

pub fn float_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let d = number::to_f64(&this(args));
    let base = match args.get(0) {
        None => 10,
        Some(v @ (Value::Int(_) | Value::Float(_) | Value::Dec(_))) => number::to_i64(v),
        Some(_) => return vm.fail("Float.toString(base=10) base must be a number"),
    };
    if base != 10 {
        return vm.fail(format!("Float.toString() does not support a base of {}", base));
    }
    Value::string(number::format_float(d)).into()
}

pub fn decimal_to_string(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if base_arg(args) != 10 {
        return vm.fail("a Decimal can only be written in base 10");
    }
    Value::string(number::to_string(&this(args))).into()
}

//. Number.precision: the digits after the point this number has: 0 for whole numbers, 2 for 0.10,
//. null for a Float
pub fn number_precision(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = this(args);
    if let Value::Float(_) = v {
        return Value::Null.into();
    }
    Value::Int(number::scale_of(&v)).into()
}

pub fn hash(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int((value_hash(&this(args)) & 0xFFFF_FFFF) as i64).into()
}

pub fn int_bytes(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let n = number::to_i64(&this(args));
    // past 62 bits (the small ints the compiler writes) a number is a bignum, with the bytes of one
    if !(-0x4000_0000_0000_0000..=0x3FFF_FFFF_FFFF_FFFF).contains(&n) {
        return num_bytes(vm, args);
    }
    let bytes: Vec<u8> = (0..4).rev().map(|i| (n >> (8 * i)) as u8).collect();
    let _ = vm;
    super::buffers::bytes_value(bytes).into()
}

pub fn bool_to_string(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::str(if this(args).truthy() { "true" } else { "false" }).into()
}

/// the operator methods: `1.+(2)`, and lhs/rhs by name
fn binop(vm: &mut Vm, args: &Gc<Args>, name: &str) -> Flow {
    let l = args.get_named(&vm.syms.lhs).cloned().or_else(|| args.target.clone()).unwrap_or(Value::Null);
    let r = args.get_named(&vm.syms.rhs).cloned().or_else(|| args.get(0).cloned()).unwrap_or(Value::Null);
    let f = vm.get_global(name).unwrap();
    Flow::Call(gc(Args::new(f, vec![l, r])))
}
pub fn op_idiv(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "idiv")
}
pub fn op_fdiv(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "fdiv")
}
pub fn op_mod(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "mod")
}
pub fn op_pow(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "pow")
}
pub fn op_lsh(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "lsh")
}
pub fn op_rsh(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "rsh")
}
pub fn op_rrsh(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    binop(vm, args, "rrsh")
}

/// Float(x): a Float of a number, or of text (null when it is no number)
pub fn float_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    match &v {
        Value::Float(_) => v.into(),
        Value::Int(_) | Value::Big(_) | Value::Dec(_) => Value::Float(number::to_f64(&v)).into(),
        Value::Str(s) => match s.as_str().trim_start().parse::<f64>() {
            Ok(d) if !s.as_str().is_empty() && !s.as_str().ends_with(char::is_whitespace) => Value::Float(d).into(),
            _ => Value::Null.into(),
        },
        _ => vm.fail(format!("Float() needs a number or a string, not: {}", crate::print::tl_str(&v))),
    }
}

/// Decimal(x, digits=null, rounding=): a number as a Decimal, rounded to digits
pub fn decimal_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    let res = match &v {
        Value::Float(d) => match number::from_f64(*d) {
            Some(r) => r,
            None => return vm.fail(format!("Decimal() cannot hold: {}", crate::print::tl_str(&v))),
        },
        Value::Int(_) | Value::Big(_) | Value::Dec(_) => v.clone(),
        Value::Str(s) => match number::parse_decimal(s.as_str()) {
            Some(r) => r,
            None => return Value::Null.into(),
        },
        _ => return vm.fail(format!("Decimal() needs a number or a string, not: {}", crate::print::tl_str(&v))),
    };
    let Some(d) = args.get(1) else { return res.into() };
    let digits = number::to_i64(d);
    if !(0..=number::MAX_PRECISION).contains(&digits) {
        return vm.fail(format!("Decimal(x, digits) needs 0 to {} digits", number::MAX_PRECISION));
    }
    let mode = match rounding_arg(vm, args) {
        Ok(m) => m,
        Err(f) => return f,
    };
    number::round(&res, Some(digits), mode).into()
}

fn rounding_arg(vm: &mut Vm, args: &Args) -> Result<Rounding, Flow> {
    match args.named("rounding") {
        Some(Value::Str(s)) => match Rounding::from_name(s.as_str()) {
            Some(m) => Ok(m),
            None => Err(vm.fail(format!("unknown rounding: {}", s))),
        },
        _ => Ok(vm.num.rounding),
    }
}

/// runs a block with a precision or rounding, and puts the old one back after
struct SettingFrame {
    old: number::NumCtx,
    block: Option<Value>,
    rounding: bool, // which setting the block puts back: the rounding, or the precision
}
impl SettingFrame {
    fn restore(&self, vm: &mut Vm) {
        if self.rounding {
            vm.num.rounding = self.old.rounding;
        } else {
            vm.num.precision = self.old.precision;
        }
    }
}
impl NativeFrame for SettingFrame {
    fn name(&self) -> &str {
        "Decimal.precision"
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if let Some(b) = self.block.take() {
            return Step::Call(gc(Args::new(b, vec![])));
        }
        self.restore(vm);
        Step::Done(value)
    }
    fn error(&mut self, vm: &mut Vm, error: Value) -> Step {
        self.restore(vm);
        Step::Pass(error)
    }
    fn unwound(&mut self, vm: &mut Vm) {
        self.restore(vm);
    }
}

fn setting_run(block: Value, old: number::NumCtx, rounding: bool) -> Flow {
    Flow::Push(Box::new(SettingFrame { old, block: Some(block), rounding }))
}

//. Decimal.precision(digits, [block]): the digits that results of `/`, `*`, `**`, sqrt, sin, ...
//. get at most (unless an operand has more); 6 by default
//. without arguments it gives the current precision; with digits and a block, the block runs with
//. that precision; with only digits it sets it for the rest of the task (returns the old one)
//. > Decimal.precision == 6
//. > Decimal.precision(2): 10.00 / 3 == 3.33
pub fn decimal_precision(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let old = vm.num;
    let n = args.get(0).cloned().unwrap_or(Value::Null);
    if n.is_null() {
        return Value::Int(old.precision).into();
    }
    if !matches!(n, Value::Int(_) | Value::Float(_) | Value::Dec(_)) {
        return vm.fail(format!("Decimal.precision(digits) needs a number, not: {}", crate::print::tl_str(&n)));
    }
    let p = number::to_i64(&n);
    if !(0..=number::MAX_PRECISION).contains(&p) {
        return vm.fail(format!("Decimal.precision(digits) needs 0 to {} digits", number::MAX_PRECISION));
    }
    vm.num.precision = p;
    match args.block() {
        None => Value::Int(old.precision).into(),
        Some(b) => setting_run(b.clone(), old, false),
    }
}

//. Decimal.rounding(mode, [block]): how results that get less digits are rounded: by `/`, `*`,
//. `**`, sqrt, sin, ..., and by round and Decimal(x, digits); "half" by default
//. [mode] "half": half away from zero (2.5 is 3, -2.5 is -3, 0.125 is 0.13 at 2 digits)
//. [mode] "even": half to even, unbiased (2.5 is 2, 3.5 is 4, 0.125 is 0.12)
//. [mode] "floor" towards minus infinity, "ceil" towards infinity, "trunc" towards zero; with
//. "floor" the leftover of `/` by a positive number is never negative
//. without arguments it gives the current mode; with a mode and a block, the block runs with
//. that mode; with only a mode it sets it for the rest of the task (returns the old one)
//. > Decimal.rounding == "half"
//. > Decimal.rounding("floor"): 20.00 / 3 == 6.666666
pub fn decimal_rounding(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let old = vm.num;
    let name = args.get(0).cloned().unwrap_or(Value::Null);
    if name.is_null() {
        return Value::str(old.rounding.name()).into();
    }
    let mode = match &name {
        Value::Str(s) => Rounding::from_name(s.as_str()),
        _ => None,
    };
    let Some(mode) = mode else {
        return vm.fail(format!(
            "Decimal.rounding: mode must be \"half\", \"even\", \"floor\", \"ceil\" or \"trunc\", not: {}",
            crate::print::tl_str(&name)
        ));
    };
    vm.num.rounding = mode;
    match args.block() {
        None => Value::str(old.rounding.name()).into(),
        Some(b) => setting_run(b.clone(), old, true),
    }
}

/// Num.bytes: the bytes of a bignum: 7 bits of its magnitude and the sign, then the rest of the
/// magnitude in 8 bit digits, the least first (for the compiler)
pub fn num_bytes(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    use num_bigint::Sign;
    let n = match this(args) {
        Value::Big(b) => (*b).clone(),
        Value::Int(i) => num_bigint::BigInt::from(i),
        _ => num_bigint::BigInt::from(0),
    };
    let (sign, mut m) = n.into_parts();
    let neg = sign == Sign::Minus;
    let low = (&m % 128u32).iter_u32_digits().next().unwrap_or(0) as u8;
    let mut out = vec![low | if neg { 0x80 } else { 0 }];
    m >>= 7;
    while m != num_bigint::BigUint::from(0u32) {
        out.push((&m % 256u32).iter_u32_digits().next().unwrap_or(0) as u8);
        m >>= 8;
    }
    super::buffers::bytes_value(out).into()
}

/// Float.bytes: the 8 bytes of the double, the highest first
pub fn float_bytes(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let f = number::to_f64(&this(args));
    super::buffers::bytes_value(f.to_bits().to_be_bytes().to_vec()).into()
}
