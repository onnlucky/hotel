// Numbers: Int (i64, a bignum when needed), Decimal (exact, a coefficient and a scale), Float.
//
// The arithmetic: Int, Num (bignum) and Decimal are exact, a Float on either
// side makes an operation a Float operation. A Decimal result keeps the digits of its most precise
// operand, is exact up to the precision (6 by default), and is rounded beyond that.

use num_bigint::{BigInt, Sign};
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};
use std::cmp::Ordering;

use crate::heap::gc;
use crate::value::Value;

pub const DEFAULT_PRECISION: i64 = 6;
pub const MAX_PRECISION: i64 = 10000;
/// maximum exact BigInt bit-length (~301,000 decimal digits) to prevent OOM/CPU DoS
pub const MAX_BIG_BITS: u64 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rounding {
    Half,
    Even,
    Floor,
    Ceil,
    Trunc,
}

impl Rounding {
    pub const NAMES: [&'static str; 5] = ["half", "even", "floor", "ceil", "trunc"];
    pub fn from_name(s: &str) -> Option<Rounding> {
        Some(match s {
            "half" => Rounding::Half,
            "even" => Rounding::Even,
            "floor" => Rounding::Floor,
            "ceil" => Rounding::Ceil,
            "trunc" => Rounding::Trunc,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        Rounding::NAMES[self as usize]
    }
}

/// how results are rounded: belongs to the task (swapped in and out with it, see task.rs)
#[derive(Clone, Copy)]
pub struct NumCtx {
    pub precision: i64,
    pub rounding: Rounding,
}

impl Default for NumCtx {
    fn default() -> Self {
        NumCtx { precision: DEFAULT_PRECISION, rounding: Rounding::Half }
    }
}

pub struct Decimal {
    pub coef: BigInt,
    pub scale: i64, // > 0
}

// whether a result truncated towards zero gets one more unit away from zero
fn round_away(mode: Rounding, neg: bool, half: Ordering, exact: bool, odd: bool) -> bool {
    if exact {
        return false;
    }
    match mode {
        Rounding::Even => half == Ordering::Greater || (half == Ordering::Equal && odd),
        Rounding::Floor => neg,
        Rounding::Ceil => !neg,
        Rounding::Trunc => false,
        Rounding::Half => half != Ordering::Less,
    }
}

pub fn pow10(n: i64) -> BigInt {
    num_traits::pow(BigInt::from(10), n as usize)
}

/// Divide-and-conquer BigInt parsing in O(M(N) log N) for non-power-of-two radices (base 10),
/// avoiding num-bigint's O(N^2) flat chunk loop on large literals/JSON numbers.
pub fn parse_big_radix(bytes: &[u8], radix: u32) -> Option<BigInt> {
    const BASE: usize = 256;
    if bytes.is_empty() {
        return Some(BigInt::zero());
    }
    if radix.is_power_of_two() || bytes.len() <= BASE {
        return BigInt::parse_bytes(bytes, radix);
    }
    let mut pows = vec![num_traits::pow(BigInt::from(radix), BASE)];
    while (BASE << pows.len()) < bytes.len() {
        let prev = pows.last().unwrap();
        pows.push(prev * prev);
    }
    fn dc(bytes: &[u8], radix: u32, pows: &[BigInt]) -> Option<BigInt> {
        if bytes.len() <= BASE {
            return BigInt::parse_bytes(bytes, radix);
        }
        let mut k = 0;
        while (BASE << (k + 1)) < bytes.len() {
            k += 1;
        }
        let split = bytes.len() - (BASE << k);
        let hi = dc(&bytes[..split], radix, pows)?;
        let lo = dc(&bytes[split..], radix, pows)?;
        Some(hi * &pows[k] + lo)
    }
    dc(bytes, radix, &pows)
}

fn mul_pow10(a: &BigInt, n: i64) -> BigInt {
    if n <= 0 {
        return a.clone();
    }
    a * pow10(n)
}

/// n / d rounded by mode
fn div_round(n: &BigInt, d: &BigInt, mode: Rounding) -> BigInt {
    let (mut q, r) = n.div_rem(d); // truncated, r has the sign of n
    if !r.is_zero() {
        let neg = (n.sign() == Sign::Minus) != (d.sign() == Sign::Minus);
        let r2: BigInt = (r * BigInt::from(2)).abs();
        let half = r2.cmp(&d.abs());
        if round_away(mode, neg, half, false, q.is_odd()) {
            if neg {
                q -= 1;
            } else {
                q += 1;
            }
        }
    }
    q
}

fn rescale(c: &BigInt, from: i64, to: i64, mode: Rounding) -> BigInt {
    if to >= from {
        return mul_pow10(c, to - from);
    }
    div_round(c, &pow10(from - to), mode)
}

/// drop trailing zeros while the scale is larger than floor
fn trim_to(c: &mut BigInt, scale: i64, floor: i64) -> i64 {
    if scale <= floor {
        return scale;
    }
    if c.is_zero() {
        return floor;
    }
    let mut scale = scale;
    let ten = BigInt::from(10);
    while scale > floor {
        let (q, r) = c.div_rem(&ten);
        if !r.is_zero() {
            break;
        }
        *c = q;
        scale -= 1;
    }
    scale
}

pub fn int_from_big(c: BigInt) -> Value {
    match c.to_i64() {
        Some(i) => Value::Int(i),
        None => Value::Big(gc(c)),
    }
}

/// a number from c / 10^scale: an Int or Num for scale 0
pub fn decimal_from(c: BigInt, scale: i64) -> Value {
    if scale <= 0 {
        return int_from_big(mul_pow10(&c, -scale));
    }
    Value::Dec(gc(Decimal { coef: c, scale }))
}

/// a number from c / 10^scale, dropping trailing zeros down to floor
pub fn decimal_trimmed(mut c: BigInt, scale: i64, floor: i64) -> Value {
    let scale = trim_to(&mut c, scale, floor);
    decimal_from(c, scale)
}

fn decimal_result(c: BigInt, scale: i64, floor: i64, ctx: NumCtx) -> Value {
    let cap = floor.max(ctx.precision);
    let (mut c, mut scale) = (c, scale);
    if scale > cap {
        c = rescale(&c, scale, cap, ctx.rounding);
        scale = cap;
    }
    let scale = trim_to(&mut c, scale, floor);
    decimal_from(c, scale)
}

/// an exact number (Int, Num, Decimal, null) as its coefficient and scale
pub fn exact_parts(v: &Value) -> Option<(BigInt, i64)> {
    Some(match v {
        Value::Int(i) => (BigInt::from(*i), 0),
        Value::Big(b) => ((**b).clone(), 0),
        Value::Dec(d) => (d.coef.clone(), d.scale),
        Value::Null => (BigInt::zero(), 0),
        _ => return None,
    })
}

pub fn scale_of(v: &Value) -> i64 {
    match v {
        Value::Dec(d) => d.scale,
        _ => 0,
    }
}

pub fn to_f64(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Big(b) => b.to_f64().unwrap_or(f64::NAN),
        Value::Dec(d) => decimal_to_f64(d),
        _ => 0.0,
    }
}

pub fn decimal_to_f64(d: &Decimal) -> f64 {
    decimal_text(d).parse::<f64>().unwrap_or(f64::NAN)
}

fn any_float(l: &Value, r: &Value) -> bool {
    matches!(l, Value::Float(_)) || matches!(r, Value::Float(_))
}

pub fn is_zero(v: &Value) -> bool {
    match v {
        Value::Int(i) => *i == 0,
        Value::Dec(d) => d.coef.is_zero(),
        Value::Null => true,
        Value::Big(_) => false,
        v => to_f64(v) == 0.0,
    }
}

// ---- operations; both sides are numbers (or null, as 0) ----

pub fn compare(l: &Value, r: &Value) -> Option<Ordering> {
    if any_float(l, r) {
        return to_f64(l).partial_cmp(&to_f64(r));
    }
    if let (Value::Int(a), Value::Int(b)) = (l, r) {
        return Some(a.cmp(b));
    }
    let (a, sa) = exact_parts(l)?;
    let (b, sb) = exact_parts(r)?;
    let s = sa.max(sb);
    Some(mul_pow10(&a, s - sa).cmp(&mul_pow10(&b, s - sb)))
}

pub fn add(l: &Value, r: &Value, sub: bool) -> Result<Value, &'static str> {
    if any_float(l, r) {
        let (a, b) = (to_f64(l), to_f64(r));
        return Ok(Value::Float(if sub { a - b } else { a + b }));
    }
    if let (Value::Int(a), Value::Int(b)) = (l, r) {
        let res = if sub { a.checked_sub(*b) } else { a.checked_add(*b) };
        if let Some(res) = res {
            return Ok(Value::Int(res));
        }
    }
    let (a, sa) = exact_parts(l).unwrap_or_default();
    let (b, sb) = exact_parts(r).unwrap_or_default();
    let s = sa.max(sb);
    if (s - sa) > MAX_PRECISION * 2 || (s - sb) > MAX_PRECISION * 2 {
        return Err("number is too large");
    }
    let est = a.bits().max(b.bits()).saturating_add(((s - sa.min(sb)).max(0) as u64).saturating_mul(4));
    if est > MAX_BIG_BITS + 64 {
        return Err("number is too large");
    }
    let (a, b) = (mul_pow10(&a, s - sa), mul_pow10(&b, s - sb));
    let res = if sub { a - b } else { a + b };
    if res.bits() > MAX_BIG_BITS {
        return Err("number is too large");
    }
    Ok(decimal_from(res, s))
}

pub fn mul(l: &Value, r: &Value, ctx: NumCtx) -> Result<Value, &'static str> {
    if any_float(l, r) {
        return Ok(Value::Float(to_f64(l) * to_f64(r)));
    }
    if let (Value::Int(a), Value::Int(b)) = (l, r) {
        if let Some(res) = a.checked_mul(*b) {
            return Ok(Value::Int(res));
        }
    }
    let (a, sa) = exact_parts(l).unwrap_or_default();
    let (b, sb) = exact_parts(r).unwrap_or_default();
    if a.bits().saturating_add(b.bits()) > MAX_BIG_BITS {
        return Err("number is too large");
    }
    Ok(decimal_result(a * b, sa + sb, sa.max(sb), ctx))
}

/// l / r rounded to the result rule, and the leftover l - q * r (exact); r is not zero
fn divide(l: &Value, r: &Value, floor: i64, ctx: NumCtx) -> (Value, Value) {
    let cap = floor.max(ctx.precision);
    let (a, sa) = exact_parts(l).unwrap_or_default();
    let (b, sb) = exact_parts(r).unwrap_or_default();
    let n = mul_pow10(&a, sb + cap - sa);
    let mut q = div_round(&n, &b, ctx.rounding);
    let qs = trim_to(&mut q, cap, floor);
    let t = sa.max(qs + sb);
    let qb = &q * &b;
    let mut rem = mul_pow10(&a, t - sa) - mul_pow10(&qb, t - (qs + sb));
    let rs = trim_to(&mut rem, t, floor);
    (decimal_from(q, qs), decimal_from(rem, rs))
}

/// l / r: the quotient and the leftover as two results; a Float gives one Float; None: by zero
pub fn div(l: &Value, r: &Value, ctx: NumCtx) -> Option<Value> {
    if any_float(l, r) {
        return Some(Value::Float(to_f64(l) / to_f64(r)));
    }
    if is_zero(r) {
        return None;
    }
    let (q, rem) = divide(l, r, scale_of(l).max(scale_of(r)), ctx);
    Some(Value::Result(gc(vec![q, rem])))
}

/// floored division and modulo; None: by zero
pub fn floor_divmod(l: &Value, r: &Value) -> Option<(Value, Value)> {
    if any_float(l, r) {
        let (a, b) = (to_f64(l), to_f64(r));
        if b == 0.0 {
            return None;
        }
        // as Python: the exact remainder, and the quotient that goes with it (16 // 0.1 is 159, as the
        // double 0.1 is a bit more than a tenth)
        let mut m = a % b;
        if a.is_infinite() || m.is_nan() {
            return Some((float_to_number((a / b).floor()), Value::Float(m)));
        }
        let mut q = (a - m) / b;
        if m != 0.0 && (m < 0.0) != (b < 0.0) {
            m += b;
            q -= 1.0;
        }
        return Some((float_to_number(q.round()), Value::Float(m)));
    }
    if is_zero(r) {
        return None;
    }
    if let (Value::Int(a), Value::Int(b)) = (l, r) {
        if !(*a == i64::MIN && *b == -1) {
            return Some((Value::Int(a.div_floor(b)), Value::Int(a.mod_floor(b))));
        }
    }
    let (a, sa) = exact_parts(l).unwrap_or_default();
    let (b, sb) = exact_parts(r).unwrap_or_default();
    let s = sa.max(sb);
    let (a, b) = (mul_pow10(&a, s - sa), mul_pow10(&b, s - sb));
    let (q, m) = a.div_mod_floor(&b);
    Some((int_from_big(q), decimal_from(m, s)))
}

pub fn neg(v: &Value) -> Value {
    match v {
        Value::Int(i) => match i.checked_neg() {
            Some(n) => Value::Int(n),
            None => int_from_big(-BigInt::from(*i)),
        },
        Value::Float(f) => Value::Float(-f),
        Value::Big(b) => int_from_big(-(**b).clone()),
        Value::Dec(d) => decimal_from(-d.coef.clone(), d.scale),
        v => v.clone(),
    }
}

/// whole number of a value if it is one (2 or 2.0)
fn whole_of(v: &Value) -> Option<BigInt> {
    match v {
        Value::Int(i) => Some(BigInt::from(*i)),
        Value::Big(b) => Some((**b).clone()),
        Value::Dec(d) => {
            let mut c = d.coef.clone();
            if trim_to(&mut c, d.scale, 0) == 0 {
                Some(c)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub enum PowError {
    Range,
    DivZero,
    NoResult,
}

pub fn pow(l: &Value, r: &Value, ctx: NumCtx) -> Result<Value, PowError> {
    if any_float(l, r) {
        return Ok(Value::Float(to_f64(l).powf(to_f64(r))));
    }
    if let Some(w) = whole_of(r) {
        let p = w.to_i64().filter(|p| p.abs() < 100000).ok_or(PowError::Range)?;
        let (c, sb) = exact_parts(l).unwrap_or_default();
        let abs_p = p.unsigned_abs();
        let bits = c.bits();
        if bits > 1 && (bits as u128).saturating_mul(abs_p as u128) > MAX_BIG_BITS as u128 {
            return Err(PowError::Range);
        }
        if sb > 0 && (sb as u128).saturating_mul(abs_p as u128) > (MAX_PRECISION * 2) as u128 {
            return Err(PowError::Range);
        }
        if !matches!(l, Value::Dec(_)) && p >= 0 {
            return Ok(int_from_big(num_traits::pow(c, p as usize)));
        }
        let cp = num_traits::pow(c, abs_p as usize);
        if p >= 0 {
            return Ok(decimal_result(cp, sb * p, sb, ctx));
        }
        let pos = decimal_from(cp, sb * -p);
        if is_zero(&pos) {
            return Err(PowError::DivZero);
        }
        return Ok(divide(&Value::Int(1), &pos, sb, ctx).0);
    }
    let d = to_f64(l).powf(to_f64(r));
    from_f64_rounded(d, scale_of(l).max(scale_of(r)).max(ctx.precision), ctx.rounding).ok_or(PowError::NoResult)
}

/// sqrt; None for a negative number
pub fn sqrt(v: &Value, ctx: NumCtx) -> Option<Value> {
    if let Value::Float(f) = v {
        return Some(Value::Float(f.sqrt()));
    }
    let (c, s) = exact_parts(v)?;
    if c.sign() == Sign::Minus {
        return None;
    }
    let cap = s.max(ctx.precision);
    let n = mul_pow10(&c, 2 * cap - s);
    let mut r = n.sqrt();
    let exact = &r * &r == n;
    let t: BigInt = num_traits::pow(&r * 2 + 1, 2);
    let half = if &n * 4 > t { Ordering::Greater } else { Ordering::Less };
    if round_away(ctx.rounding, false, half, exact, r.is_odd()) {
        r += 1;
    }
    let rs = trim_to(&mut r, cap, s);
    Some(decimal_from(r, rs))
}

/// a result of a math function on v: a Float for a Float, else a Decimal at the precision
pub fn from_math(v: &Value, d: f64, ctx: NumCtx) -> Option<Value> {
    if let Value::Float(_) = v {
        return Some(Value::Float(d));
    }
    from_f64_rounded(d, scale_of(v).max(ctx.precision), ctx.rounding)
}

/// round to digits after the point (keeps them)
pub fn round(v: &Value, digits: Option<i64>, mode: Rounding) -> Result<Value, &'static str> {
    if let Value::Float(x) = v {
        let rd = |x: f64| match mode {
            Rounding::Even => {
                let r = x.round();
                if (x - x.trunc()).abs() == 0.5 {
                    2.0 * (x / 2.0).round()
                } else {
                    r
                }
            }
            Rounding::Floor => x.floor(),
            Rounding::Ceil => x.ceil(),
            Rounding::Trunc => x.trunc(),
            Rounding::Half => x.round(),
        };
        return Ok(match digits {
            None => float_to_number(rd(*x)),
            Some(d) => {
                let p = 10f64.powi(d.clamp(-308, 308) as i32);
                Value::Float(rd(x * p) / p)
            }
        });
    }
    let digits = digits.unwrap_or(0);
    if digits.abs() > MAX_PRECISION {
        return Err("round: digits out of range");
    }
    let (c, s) = exact_parts(v).unwrap_or_default();
    if (digits - s).abs() > MAX_PRECISION * 2 {
        return Err("round: digits out of range");
    }
    Ok(decimal_from(rescale(&c, s, digits, mode), digits))
}

pub fn floor_ceil(v: &Value, ceil: bool) -> Value {
    match v {
        Value::Float(f) => float_to_number(if ceil { f.ceil() } else { f.floor() }),
        Value::Dec(d) => {
            let (q, r) = d.coef.div_rem(&pow10(d.scale));
            let mut q = q;
            if !r.is_zero() {
                if ceil && r.sign() != Sign::Minus {
                    q += 1;
                }
                if !ceil && r.sign() == Sign::Minus {
                    q -= 1;
                }
            }
            int_from_big(q)
        }
        v => v.clone(),
    }
}

pub fn trunc(v: &Value) -> Value {
    match v {
        Value::Float(f) => float_to_number(f.trunc()),
        Value::Dec(d) => int_from_big(&d.coef / pow10(d.scale)),
        v => v.clone(),
    }
}

/// a whole double as an Int (or Num), else a Float
pub fn float_to_number(d: f64) -> Value {
    if d.is_finite() && d == d.trunc() {
        if d.abs() < 9.0e18 {
            return Value::Int(d as i64);
        }
        if let Some(b) = num_bigint::BigInt::from_f64(d) {
            return int_from_big(b);
        }
    }
    Value::Float(d)
}

use num_traits::FromPrimitive;

/// the shortest decimal that reads back as d; None for inf and nan
pub fn from_f64(d: f64) -> Option<Value> {
    if !d.is_finite() {
        return None;
    }
    if d == d.trunc() && d.abs() < 4.6e18 {
        return Some(Value::Int(d as i64));
    }
    parse_decimal(&format_float(d))
}

pub fn from_f64_rounded(d: f64, digits: i64, mode: Rounding) -> Option<Value> {
    let exact = from_f64(d)?;
    if scale_of(&exact) <= digits {
        return Some(exact);
    }
    let (c, s) = exact_parts(&exact)?;
    Some(decimal_result(c, s, 0, NumCtx { precision: digits, rounding: mode }))
}

/// parse [+-]digits[.digits][e[+-]digits], underscores between digits; None if not a number
pub fn parse_decimal(s: &str) -> Option<Value> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut digits = Vec::new();
    let (mut scale, mut point, mut any) = (0i64, false, false);
    while i < b.len() {
        let ch = b[i];
        if ch.is_ascii_digit() {
            if !digits.is_empty() || ch != b'0' {
                digits.push(ch);
            }
            any = true;
            if point {
                scale += 1;
                if scale > MAX_PRECISION {
                    return None;
                }
            }
        } else if ch == b'_' && any {
        } else if ch == b'.' && !point {
            point = true;
        } else {
            break;
        }
        i += 1;
    }
    if !any {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        let mut eneg = false;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            eneg = b[i] == b'-';
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        let mut e = 0i64;
        while i < b.len() {
            if !b[i].is_ascii_digit() {
                return None;
            }
            e = e * 10 + (b[i] - b'0') as i64;
            if e > MAX_PRECISION {
                return None;
            }
            i += 1;
        }
        scale += if eneg { e } else { -e };
    }
    if i != b.len() || scale.abs() > MAX_PRECISION {
        return None;
    }
    if digits.is_empty() {
        return Some(decimal_from(BigInt::zero(), scale));
    }
    // ~301,030 decimal digits ≈ MAX_BIG_BITS (1,000,000 bits)
    const MAX_DEC_DIGITS: usize = 301_030;
    let extra_zeros = if scale < 0 { (-scale) as usize } else { 0 };
    if digits.len() + extra_zeros > MAX_DEC_DIGITS {
        return None;
    }
    let mut c = parse_big_radix(&digits, 10)?;
    if c.bits() > MAX_BIG_BITS {
        return None;
    }
    if scale < 0 {
        c = mul_pow10(&c, -scale);
        if c.bits() > MAX_BIG_BITS {
            return None;
        }
        scale = 0;
    }
    if neg {
        c = -c;
    }
    Some(decimal_from(c, scale))
}

pub fn decimal_text(d: &Decimal) -> String {
    let neg = d.coef.sign() == Sign::Minus;
    let digits = d.coef.abs().to_string();
    let len = digits.len() as i64;
    let whole = len - d.scale;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if whole > 0 {
        out.push_str(&digits[..whole as usize]);
    } else {
        out.push('0');
    }
    out.push('.');
    for _ in whole..0 {
        out.push('0');
    }
    let from = whole.max(0) as usize;
    out.push_str(&digits[from..]);
    out
}

/// C's printf("%.*g", p, d)
fn format_g(d: f64, p: usize) -> String {
    if d.is_nan() {
        return "nan".into();
    }
    if d.is_infinite() {
        return if d < 0.0 { "-inf".into() } else { "inf".into() };
    }
    let p = p.max(1);
    let e = format!("{:.*e}", p - 1, d);
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if exp < -4 || exp >= p as i32 {
        let mut m = mant.to_string();
        if m.contains('.') {
            while m.ends_with('0') {
                m.pop();
            }
            if m.ends_with('.') {
                m.pop();
            }
        }
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", m, sign, exp.abs())
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        let mut s = format!("{:.*}", decimals, d);
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        s
    }
}

/// the shortest %g text that reads back as d
pub fn format_float(d: f64) -> String {
    let mut s = String::new();
    for p in 1..=17 {
        s = format_g(d, p);
        if !d.is_finite() || s.parse::<f64>().ok() == Some(d) {
            break;
        }
    }
    s
}

/// a Float as hotel code: `1.5f`, `Float("1e+20")`
pub fn float_code(d: f64) -> String {
    let text = format_float(d);
    if d.is_finite() && !text.contains('e') {
        format!("{}f", text)
    } else {
        format!("Float(\"{}\")", text)
    }
}

pub fn to_string(v: &Value) -> String {
    match v {
        Value::Int(i) => i.to_string(),
        Value::Big(b) => b.to_string(),
        Value::Dec(d) => decimal_text(d),
        Value::Float(f) => format_float(*f),
        _ => String::new(),
    }
}

/// the integer value of a number, truncated, saturating
pub fn to_i64(v: &Value) -> i64 {
    match v {
        Value::Int(i) => *i,
        Value::Big(b) => b.to_i64().unwrap_or(if b.is_negative() { i64::MIN } else { i64::MAX }),
        Value::Float(f) => *f as i64,
        Value::Dec(d) => (&d.coef / pow10(d.scale)).to_i64().unwrap_or(0),
        Value::Bool(true) => 1,
        _ => 0,
    }
}

pub fn big_one() -> BigInt {
    BigInt::one()
}

impl crate::heap::Trace for Decimal {
    const MAY_CYCLE: bool = false;
}
