//! The math globals: sin and friends, gcd, lcm, random, _int_parse

use num_bigint::BigInt;
use num_traits::Zero;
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

//. sin(angle): the sine of an angle in radians
//. cos(angle): the cosine of an angle in radians
//. tan(angle): the tangent of an angle in radians
//. asin(x): the angle in radians that has this sine; throws outside -1 to 1
//. acos(x): the angle in radians that has this cosine; throws outside -1 to 1
//. atan(x): the angle in radians that has this tangent
//. atan2(y, x): the angle in radians of the direction from 0, 0 to the point `x`, `y`; note that `y` comes first
//. sinh(x): the hyperbolic sine
//. cosh(x): the hyperbolic cosine
//. tanh(x): the hyperbolic tangent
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
//. gcd(*numbers): the greatest common divisor: the largest whole number that divides all of them
//. > gcd(12, 18) == 6
fn gcd(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    gcd_lcm(vm, args, false)
}
//. lcm(*numbers): the least common multiple: the smallest whole number that all of them divide
//. > lcm(4, 6) == 12
fn lcm(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    gcd_lcm(vm, args, true)
}

/// the next random number; the state is recorded in journals like a mutable value, so undoing a
/// journal draws the same numbers again; a read-only journal draws from a copy
fn rng_next(vm: &mut Vm) -> u64 {
    if let Some(j) = vm.journal.as_ref() {
        if j.readonly {
            let mut s = j.readonly_rng.get();
            if s == 0 {
                s = vm.rng;
            }
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            j.readonly_rng.set(s);
            return s.wrapping_mul(2685821657736338717);
        }
    }
    let mut s = vm.rng;
    s ^= s >> 12;
    s ^= s << 25;
    s ^= s >> 27;
    if let Some(j) = vm.journal.clone() {
        if vm.rng_epoch < j.epoch {
            j.entries.borrow_mut().push((crate::journal::Entry::Rng(vm.rng), vm.rng_epoch));
            vm.rng_epoch = j.epoch;
        }
        j.random.set(j.random.get() + 1);
    }
    vm.rng = s;
    s.wrapping_mul(2685821657736338717)
}

fn rng_u64(vm: &mut Vm, bound: u64) -> u64 {
    if bound <= 1 {
        return 0;
    }
    let threshold = bound.wrapping_neg() % bound;
    loop {
        let r = rng_next(vm);
        if r >= threshold {
            return r % bound;
        }
    }
}

fn rng_big(vm: &mut Vm, bound: &BigInt) -> BigInt {
    use num_traits::ToPrimitive;
    if let Some(b) = bound.to_u64() {
        return BigInt::from(rng_u64(vm, b));
    }
    let bits = bound.bits() as usize;
    let words = bits.div_ceil(64);
    let top_bits = bits % 64;
    let top_mask = if top_bits == 0 { u64::MAX } else { (1u64 << top_bits) - 1 };
    let mut digits = vec![0u32; words * 2];
    loop {
        for w in 0..words {
            let mut v = rng_next(vm);
            if w == words - 1 {
                v &= top_mask;
            }
            digits[w * 2] = v as u32;
            digits[w * 2 + 1] = (v >> 32) as u32;
        }
        let cand = BigInt::from_slice(num_bigint::Sign::Plus, &digits);
        if cand < *bound {
            return cand;
        }
    }
}

fn rng_unit_f64(vm: &mut Vm) -> f64 {
    ((rng_next(vm) >> 11) as f64) * (1.0 / 9007199254740992.0)
}

fn next_down_f64(x: f64) -> f64 {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return x;
    }
    if x == 0.0 {
        return -f64::from_bits(1);
    }
    let bits = x.to_bits();
    if x > 0.0 { f64::from_bits(bits - 1) } else { f64::from_bits(bits + 1) }
}

pub fn rng_range(vm: &mut Vm, upto: i64) -> i64 {
    if upto <= 0 {
        return 0;
    }
    rng_u64(vm, upto as u64) as i64
}

fn random_float(vm: &mut Vm, lo: f64, hi: f64) -> Flow {
    if !lo.is_finite() || !hi.is_finite() {
        return vm.fail("random: expected finite numbers");
    }
    if lo > hi {
        return vm.fail("random: min must be <= max");
    }
    if lo == hi {
        return Value::Float(lo).into();
    }
    let u = rng_unit_f64(vm);
    let diff = hi - lo;
    let mut r = if diff.is_finite() { lo + u * diff } else { lo * (1.0 - u) + hi * u };
    if r >= hi {
        r = next_down_f64(hi).max(lo);
    }
    Value::Float(r).into()
}

fn random_decimal(vm: &mut Vm, lo: &Value, hi: &Value) -> Flow {
    let Some((a, sa)) = number::exact_parts(lo) else { return vm.fail("random: expected numbers") };
    let Some((b, sb)) = number::exact_parts(hi) else { return vm.fail("random: expected numbers") };
    let prec = vm.num.precision;
    let max_s = sa.max(sb);
    let scale = max_s.max(prec);
    let floor = if scale == 0 { 0 } else { max_s.max(1) };
    let a_s = a * number::pow10(scale - sa);
    let b_s = b * number::pow10(scale - sb);
    if a_s > b_s {
        return vm.fail("random: min must be <= max");
    }
    let span = &b_s - &a_s;
    if span.is_zero() {
        return number::decimal_trimmed(a_s, scale, floor).into();
    }
    let k = rng_big(vm, &span);
    number::decimal_trimmed(a_s + k, scale, floor).into()
}

fn random_int(vm: &mut Vm, lo: BigInt, hi: BigInt, inclusive: bool) -> Flow {
    use num_traits::ToPrimitive;
    if lo > hi {
        return vm.fail("random: min must be <= max");
    }
    let span = if inclusive { &hi - &lo + BigInt::from(1) } else { &hi - &lo };
    if span.is_zero() {
        return number::int_from_big(lo).into();
    }
    if vm.scheduler_should_pause_random() {
        if let Some(upto) = span.to_i64() {
            let offset = if lo.is_zero() { None } else { Some(number::int_from_big(lo)) };
            return vm.scheduler_pause_random(upto, offset);
        }
    }
    let k = rng_big(vm, &span);
    number::int_from_big(lo + k).into()
}

fn is_int(v: &Value) -> bool {
    matches!(v, Value::Int(_) | Value::Big(_))
}

fn to_big(v: &Value) -> BigInt {
    match v {
        Value::Int(i) => BigInt::from(*i),
        Value::Big(b) => (**b).clone(),
        _ => BigInt::zero(),
    }
}

//. random(from, to): a random number
//. without arguments: a decimal from 0 up to but not including 1
//. with one: from 0 up to but not including that number, `random(3)` gives 0, 1 or 2
//. with two: from the first up to the second, for whole numbers including it: `random(1, 6)` rolls a die
fn random(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.size() {
        0 => random_decimal(vm, &Value::Int(0), &Value::Int(1)),
        1 => {
            let v = args.get(0).unwrap();
            if !v.is_number() {
                return vm.fail("random: expected a number");
            }
            if matches!(v, Value::Float(_)) {
                let hi = number::to_f64(v);
                if !hi.is_finite() {
                    return vm.fail("random: expected a finite number");
                }
                if hi < 0.0 {
                    return vm.fail("random: min must be <= max");
                }
                random_float(vm, 0.0, hi)
            } else if is_int(v) {
                random_int(vm, BigInt::zero(), to_big(v), false)
            } else {
                random_decimal(vm, &Value::Int(0), v)
            }
        }
        2 => {
            let a = args.get(0).unwrap();
            let b = args.get(1).unwrap();
            if !a.is_number() || !b.is_number() {
                return vm.fail("random: expected numbers");
            }
            if matches!(a, Value::Float(_)) || matches!(b, Value::Float(_)) {
                random_float(vm, number::to_f64(a), number::to_f64(b))
            } else if is_int(a) && is_int(b) {
                random_int(vm, to_big(a), to_big(b), true)
            } else {
                random_decimal(vm, a, b)
            }
        }
        _ => vm.fail("random: expected 0, 1 or 2 arguments"),
    }
}

// _random_seed(n?): start random numbers from seed n, or from the time if no n is given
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::gc;
    use crate::journal::Journal;

    #[test]
    fn readonly_journal_rng_advances_without_mutating_vm() {
        let mut vm = Vm::new();
        let orig = vm.rng;
        vm.journal = Some(gc(Journal::new(true, None)));
        let r1 = rng_next(&mut vm);
        let r2 = rng_next(&mut vm);
        assert_eq!(vm.rng, orig, "readonly journal mutated vm.rng");
        assert_ne!(
            r1, r2,
            "rng_next in readonly journal returned the same value twice ({r1}), which causes rng_u64/rng_big to infinite-loop"
        );
        // rejection sampling in rng_big must terminate cleanly inside a readonly journal
        let bound = (BigInt::from(1u64) << 64) + 1u64;
        for _ in 0..10 {
            let v = rng_big(&mut vm, &bound);
            assert!(v < bound);
        }
        assert_eq!(vm.rng, orig);
    }
}
