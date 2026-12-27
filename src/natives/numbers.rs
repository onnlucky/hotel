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

//. Number.precision: how many digits the number has after the point; null for a float
//. > 0.10.precision == 2 and 3.precision == 0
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

/// Decimal(x, digits=null, rounding=null): a number as a Decimal, rounded to digits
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
    let Some(d) = args.get(1).filter(|d| !d.is_null()) else { return res.into() };
    let digits = number::to_i64(d);
    if !(0..=number::MAX_PRECISION).contains(&digits) {
        return vm.fail(format!("Decimal(x, digits) needs 0 to {} digits", number::MAX_PRECISION));
    }
    let mode = match rounding_arg(vm, args, 2) {
        Ok(m) => m,
        Err(f) => return f,
    };
    match number::round(&res, Some(digits), mode) {
        Ok(r) => r.into(),
        Err(e) => vm.fail(e),
    }
}

/// the rounding argument, by name or at its place; without one what the task uses
pub fn rounding_arg(vm: &mut Vm, args: &Args, at: usize) -> Result<Rounding, Flow> {
    match args.named("rounding").or_else(|| args.get(at)) {
        None | Some(Value::Null) => Ok(vm.num.rounding),
        Some(v) => match v.as_str().and_then(|s| Rounding::from_name(s.as_str())) {
            Some(m) => Ok(m),
            None => Err(vm.fail(format!("unknown rounding: {}", crate::print::tl_str(v)))),
        },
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
    fn trace(&self, t: &mut crate::heap::Tracer) {
        if let Some(b) = &self.block {
            t.value(b);
        }
    }
}

fn setting_run(block: Value, old: number::NumCtx, rounding: bool) -> Flow {
    Flow::Push(Box::new(SettingFrame { old, block: Some(block), rounding }))
}

/// the block or function (after the setting) that Decimal.precision and rounding run with the setting
fn setting_code(vm: &mut Vm, args: &Args) -> Result<Option<Value>, Flow> {
    match args.block().filter(|b| !b.is_null()).or(args.get(1)).cloned() {
        None => Ok(None),
        Some(f) if vm.is_runnable(&f) => Ok(Some(f)),
        Some(f) => {
            let what = vm.preview(&f);
            Err(vm.fail(format!("expected a function or block to run with this setting, not: {}", what)))
        }
    }
}
//. Decimal.precision(digits, fn): how many digits after the point a result like `1 / 3` gets at most
//. without arguments it returns the current precision, which is 6 at first
//. [digits] the new precision: while function or block `fn()` runs, or without it for the rest of the task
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
    let code = match setting_code(vm, args) {
        Ok(c) => c,
        Err(f) => return f,
    };
    vm.num.precision = p;
    match code {
        None => Value::Int(old.precision).into(),
        Some(b) => setting_run(b, old, false),
    }
}

//. Decimal.rounding(mode, fn): how results with too many digits are rounded, also by `round`
//. without arguments it returns the current mode, which is "half" at first
//. [mode] "half" rounds 2.5 to 3 and -2.5 to -3, "even" to the nearest even digit: 2.5 to 2, 3.5 to 4
//. "floor" always rounds down, "ceil" up, "trunc" towards zero
//. the mode holds while function or block `fn()` runs, or without it for the rest of the task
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
    let code = match setting_code(vm, args) {
        Ok(c) => c,
        Err(f) => return f,
    };
    vm.num.rounding = mode;
    match code {
        None => Value::str(old.rounding.name()).into(),
        Some(b) => setting_run(b, old, true),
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
