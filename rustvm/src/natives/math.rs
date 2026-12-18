//! The math globals of vm.c: sin and friends, gcd, lcm, random, _int_parse

use num_bigint::BigInt;
use num_integer::Integer;

use crate::args::Args;
use crate::heap::Gc;
use crate::number;
use crate::print::tl_str;
use crate::value::Value;
use crate::vm::{Flow, Vm};

fn math1(vm: &mut Vm, args: &Gc<Args>, name: &str, f: fn(f64) -> f64) -> Flow {
    let v = args.get(0).cloned().unwrap_or(Value::undef());
    if !v.is_number() {
        return vm.fail(format!("{} needs a number, not: {}", name, vm.preview(&v)));
    }
    match number::from_math(&v, f(number::to_f64(&v)), vm.num) {
        Some(r) => r.into(),
        None => vm.fail(format!("no number result for: {}", tl_str(&v))),
    }
}

macro_rules! math_native {
    ($($name:ident),*) => {
        $(fn $name(vm: &mut Vm, args: &Gc<Args>) -> Flow { math1(vm, args, stringify!($name), f64::$name) })*
    };
}
math_native!(sin, cos, tan, asin, acos, atan, sinh, cosh, tanh);

fn atan2(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let a = args.get(0).cloned().unwrap_or(Value::undef());
    let b = args.get(1).cloned().unwrap_or(Value::undef());
    if !a.is_number() || !b.is_number() {
        return vm.fail(format!("atan2 needs two numbers, not: {} and {}", vm.preview(&a), vm.preview(&b)));
    }
    let res = number::to_f64(&a).atan2(number::to_f64(&b));
    let like = if let Value::Float(_) = b { &b } else { &a };
    match number::from_math(like, res, vm.num) {
        Some(r) => r.into(),
        None => vm.fail(format!("no number result for: {}", tl_str(&a))),
    }
}

/// a whole number for gcd and lcm: an integer, or a float or decimal without a fraction
fn whole(v: &Value) -> Option<BigInt> {
    match v {
        Value::Int(i) => Some(BigInt::from(*i)),
        Value::Big(b) => Some((**b).clone()),
        Value::Float(d) if d.is_finite() && *d == d.floor() => match number::float_to_number(*d) {
            Value::Int(i) => Some(BigInt::from(i)),
            Value::Big(b) => Some((*b).clone()),
            _ => None,
        },
        Value::Dec(_) => {
            let f = number::floor_ceil(v, false);
            if number::compare(&f, v) == Some(std::cmp::Ordering::Equal) {
                whole(&f)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn gcd_lcm(vm: &mut Vm, args: &Gc<Args>, lcm: bool) -> Flow {
    let mut res = BigInt::from(if lcm { 1 } else { 0 });
    for v in args.positional() {
        let Some(n) = whole(&v) else {
            return vm.fail(format!("{} expects whole numbers, not: {}", if lcm { "lcm" } else { "gcd" }, tl_str(&v)));
        };
        res = if lcm { res.lcm(&n) } else { res.gcd(&n) };
    }
    number::int_from_big(res).into()
}
fn gcd(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    gcd_lcm(vm, args, false)
}
fn lcm(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    gcd_lcm(vm, args, true)
}

/// the next random number; the state is recorded in journals like a mutable value, so undoing a
/// journal draws the same numbers again; a read-only journal draws from a copy
fn rng_next(vm: &mut Vm) -> u64 {
    let mut s = vm.rng;
    s ^= s >> 12;
    s ^= s << 25;
    s ^= s >> 27;
    if let Some(j) = vm.journal.clone() {
        if j.readonly {
            return s.wrapping_mul(2685821657736338717);
        }
        if vm.rng_epoch < j.epoch {
            j.entries.borrow_mut().push((crate::journal::Entry::Rng(vm.rng), vm.rng_epoch));
            vm.rng_epoch = j.epoch;
        }
        j.random.set(j.random.get() + 1);
    }
    vm.rng = s;
    s.wrapping_mul(2685821657736338717)
}

pub fn rng_range(vm: &mut Vm, upto: i64) -> i64 {
    if upto <= 0 {
        return 0;
    }
    ((rng_next(vm) >> 16) % upto as u64) as i64
}

/// random(n): a number from 0 up to n (not n)
fn random(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let upto = match args.get(0) {
        Some(v) if v.is_number() => number::to_i64(v) as i32 as i64,
        _ => 0x3FFFFFFF,
    };
    if upto <= 0 {
        return Value::Int(0).into();
    }
    if vm.scheduler_should_pause_random() {
        return vm.scheduler_pause_random(upto);
    }
    Value::Int(((rng_next(vm) >> 16) % upto as u64) as i64).into()
}

/// _random_seed(n?): start random numbers from seed n, or from the time
fn random_seed(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let seed = match args.get(0) {
        Some(Value::Int(n)) => *n as u64,
        _ => {
            // the clock of the host (there is none of std's in a browser)
            let t = ((vm.wall_clock)() * 1e9) as u64 ^ ((vm.clock)() * 1e9) as u64;
            t ^ (t << 20)
        }
    };
    vm.rng = if seed == 0 { 88172645463325252 } else { seed };
    Value::Null.into()
}

/// _int_parse(text, base=10): the whole number at the start of text (strtol), or null
fn int_parse(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(Value::Str(s)) = args.get(0) else { return vm.fail("expect a String") };
    let base = match args.get(1) {
        Some(v) if v.is_number() => number::to_i64(v),
        _ => 10,
    };
    if !(2..=36).contains(&base) {
        return vm.fail("invalid base");
    }
    let t = s.as_str().trim_start();
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let t = if base == 16 { t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t) } else { t };
    let digits: String = t.chars().take_while(|c| c.is_digit(base as u32)).collect();
    if digits.is_empty() {
        return Value::Null.into();
    }
    let n = i64::from_str_radix(&digits, base as u32).unwrap_or(i64::MAX);
    Value::Int(if neg { -n } else { n }).into()
}

pub fn install(vm: &mut Vm) {
    for (name, f) in [
        ("sin", sin as crate::vm::NativeFn), ("cos", cos), ("tan", tan), ("asin", asin), ("acos", acos),
        ("atan", atan), ("atan2", atan2), ("sinh", sinh), ("cosh", cosh), ("tanh", tanh),
        ("gcd", gcd), ("lcm", lcm), ("random", random), ("_random_seed", random_seed), ("_int_parse", int_parse),
        ("_map_from_pairs", super::maps::map_from_pairs),
    ] {
        vm.native(name, f);
    }
}
