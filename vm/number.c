// author: Onne Gorter, license: MIT (see license.txt)

// most of the int/float/char/bignum implementations are here, for now bignum is libtommath based

// TODO move *all* int and float related stuff here
// Decimal (see "** decimal **" below) is libtommath based too: a bignum coefficient and a scale

#include <tommath.h>

#include "platform.h"
#include "number.h"

#include "value.h"
#include "string.h"
#include "buffer.h"
#include "task.h"
#include "frame.h"

static tlHandle decimalTrunc(tlDecimal* d);
static double decimalToDouble(tlDecimal* d);
static tlHandle exactFloorDivMod(tlHandle l, tlHandle r, tlHandle* mod);

// ** int **

static const char* inttoString(tlHandle v, char* buf, int size) {
    snprintf(buf, size, "%zd", tlIntToInt(v)); return buf;
}
// numbers that are == hash the same: 1, 1.0 and the char with code 1
static unsigned int hashInt(intptr_t i) {
    return murmurhash2a(&i, sizeof(i));
}
static unsigned int intHash(tlHandle v, tlHandle* unhashable) {
    return hashInt(tlIntToInt(v));
}
static bool intEquals(tlHandle left, tlHandle right) {
    return left == right;
}
static tlHandle intCmp(tlHandle left, tlHandle right) {
    intptr_t l = tlIntToInt(left);
    intptr_t r = tlIntToInt(right);
    if (l < r) return tlSmaller;
    if (l > r) return tlLarger;
    return tlEqual;
}
static tlKind _tlIntKind = {
        .name = "Int",
        .index = -3,
        .toString = inttoString,
        .hash = intHash,
        .equals = intEquals,
        .cmp = intCmp,
};

static tlHandle _int_hash(tlTask* task, tlArgs* args) {
    return tlINT(intHash(tlArgsTarget(args), null));
}

//. toChar: the one character String of this code point: `97.toChar == "a"`, see String.code; throws
//. for a number that is no code point (below 0, past 0x10FFFF, or a surrogate 0xD800 to 0xDFFF)
static tlHandle _int_toChar(tlTask* task, tlArgs* args) {
    intptr_t c = tlIntToInt(tlArgsTarget(args));
    if (!tlCodePointIs(c)) TL_THROW("toChar: %lld is no code point", (long long)c);
    return tlStringFromCode((int)c);
}

static tlHandle _int_toString(tlTask* task, tlArgs* args) {
    intptr_t c = tlIntToInt(tlArgsTarget(args));
    int base = tl_int_or(tlArgsGet(args, 0), 10);
    char buf[128];
    int len = 0;
    switch (base) {
        case 2:
        {
            // TODO 7 == 0111; -7 = 1001; ~7 = 11111111111111111111111111111000
            int at = 0;
            bool zero = true;
            for (int i = 31; i >= 0; i--) {
                if ((c >> i) & 1) {
                    zero = false;
                    buf[at++] = '1';
                } else {
                    if (zero) continue;
                    buf[at++] = '0';
                }
                len = at;
                buf[len] = 0;
            }
        }
            break;
        case 8:
            len = snprintf(buf, sizeof(buf), "%zo", c);
            break;
        case 10:
            len = snprintf(buf, sizeof(buf), "%zd", c);
            break;
        case 16:
            len = snprintf(buf, sizeof(buf), "%zx", c);
            break;
        default:
            TL_THROW("base must be 10 (default), 2, 8 or 16");
    }
    return tlStringFromCopy(buf, len);
}

// TODO upto 8 bytes, this shouldn't be architecture dependend
static tlHandle _int_bytes(tlTask* task, tlArgs* args) {
    intptr_t n = tlIntToInt(tlArgsTarget(args));
    uint8_t bytes[4];
    for (int i = 0; i < 4; i++) bytes[3 - i] = (uint8_t)(n >> (8 * i));
    return tlBinFromCopy((const char*)bytes, 4);
}

static tlHandle _int_self(tlTask* task, tlArgs* args) {
    return tlArgsTarget(args);
}

static tlHandle _int_abs(tlTask* task, tlArgs* args) {
    intptr_t i = tlIntToInt(tlArgsTarget(args));
    if (i < 0) return tlNUM(-i); // -TL_MIN_INT does not fit an Int
    return tlArgsTarget(args);
}

// ** utf8 **

// error char: 0xFFFD
// max char: 0x10FFFF
void write_utf8(int c, char buf[], int* len) {
    if (c < 0) {
        write_utf8(0xFFFD, buf, len);
    } else if (c < 0x80) { // 7 bits
        buf[0] = c;
        *len = 1;
    } else if (c < 0x800) { // 11 bits
        buf[0] = 0xC0 | (c >> 6);
        buf[1] = 0x80 | (c & 0x3F);
        *len = 2;
    } else if (c < 0x10000) { // 16 bits
        buf[0] = 0xE0 | (c >> 12);
        buf[1] = 0x80 | ((c >> 6) & 0x3F);
        buf[2] = 0x80 | (c & 0x3F);
        *len = 3;
    } else if (c < 0x110000) { // 21 bits
        buf[0] = 0xF0 | (c >> 18);
        buf[1] = 0x80 | ((c >> 12) & 0x3F);
        buf[2] = 0x80 | ((c >> 6) & 0x3F);
        buf[3] = 0x80 | (c & 0x3F);
        *len = 4;
    } else {
        // encode the error char
        write_utf8(0xFFFD, buf, len);
    }
}

// ** float **

struct tlFloat {
    tlHead* head;
    double value;
};

tlHandle tlFLOAT(double d) {
    tlFloat* f = tlAlloc(tlFloatKind, sizeof(tlFloat));
    f->value = d;
    return f;
}

// the shortest text that reads back as d (0.1 is "0.1", 0.1 + 0.2 is "0.30000000000000004")
int tlFloatFormat(double d, char* buf, int size) {
    int len = 0;
    for (int p = 1; p <= 17; p++) {
        len = snprintf(buf, size, "%.*g", p, d);
        if (!isfinite(d) || strtod(buf, null) == d) break;
    }
    return len;
}

// d as hotel code: `1.5f`, `1f`; one without a literal (an exponent, inf, nan) as `Float("1e+20")`
int tlFloatCode(double d, char* buf, int size) {
    char text[64];
    tlFloatFormat(d, text, sizeof(text));
    bool literal = isfinite(d) && !strchr(text, 'e');
    return snprintf(buf, size, literal? "%sf" : "Float(\"%s\")", text);
}

static const char* floattoString(tlHandle v, char* buf, int size) {
    tlFloatFormat(tl_double(v), buf, size); return buf;
}
static uint32_t floatHash(tlHandle h, tlHandle* unhashable) {
    double d = tlFloatAs(h)->value;
    if (d >= (double)TL_MIN_INT && d < -(double)TL_MIN_INT && d == (double)(intptr_t)d) return hashInt((intptr_t)d);
    if (d == 0) d = 0; // -0.0 == 0.0
    return murmurhash2a((uint8_t*)&d, sizeof(double)) + 3;
}
static bool floatEquals(tlHandle left, tlHandle right) {
    return tl_double(left) == tl_double(right);
}
static tlHandle floatCmp(tlHandle left, tlHandle right) {
    double l = tl_double(left);
    double r = tl_double(right);
    if (l > r) return tlLarger;
    if (l < r) return tlSmaller;
    if (l == r) return tlEqual;
    // TODO this is almost impossible ... but NaN <> NaN causes this
    return null;
}

static tlKind _tlFloatKind = {
    .name = "Float",
    .index = -4,
    .toString = floattoString,
    .hash = floatHash,
    .equals = floatEquals,
    .cmp = floatCmp,
};
tlKind* tlFloatKind;

static tlHandle _float_hash(tlTask* task, tlArgs* args) {
    return tlINT(floatHash(tlArgsTarget(args), null));
}
static tlHandle _float_bytes(tlTask* task, tlArgs* args) {
    union { uint64_t n; double f; } u;
    u.f = tl_double(tlArgsTarget(args));
    char bytes[8];
    for (int i = 0; i < 8; i++) bytes[7 - i] = u.n >> (8 * i);
    return tlBinFromCopy(bytes, 8);
}
static tlHandle _float_abs(tlTask* task, tlArgs* args) {
    return tlFLOAT(fabs(tl_double(tlArgsTarget(args))));
}
static tlHandle _float_floor(tlTask* task, tlArgs* args) {
    return tlNumberFromDouble(floor(tl_double(tlArgsTarget(args))));
}
static tlHandle _float_trunc(tlTask* task, tlArgs* args) {
    return tlNumberFromDouble(trunc(tl_double(tlArgsTarget(args))));
}
static tlHandle _float_ceil(tlTask* task, tlArgs* args) {
    return tlNumberFromDouble(ceil(tl_double(tlArgsTarget(args))));
}
static tlHandle _float_toString(tlTask* task, tlArgs* args) {
    double c = tl_double(tlArgsTarget(args));
    int base = 10;
    char buf[255];
    int len = 0;
    if (tlArgsSize(args) == 1) {
        if (!tlNumberIs(tlArgsGet(args, 0))) TL_THROW("Float.toString(base=10) base must be a number");
        base = tl_int(tlArgsGet(args, 0));
    }

    if (base == 10) {
        len = tlFloatFormat(c, buf, sizeof(buf));
    } else if (base == 16) {
        len = snprintf(buf, sizeof(buf), "%a", c);
    } else {
        TL_THROW("Float.toString() does not support a base of %d", base);
    }
    return tlStringFromCopy(buf, len);
}

// ** bignum **

struct tlNum {
    tlHead* head;
    mp_int value;
};

void numFinalizer(tlHandle handle) {
    tlNum* num = tlNumAs(handle);
    mp_clear(&num->value);
}

// TODO implement from double ...
tlNum* tlNumNew(intptr_t l) {
    tlNum* num = tlAlloc(tlNumKind, sizeof(tlNum));
    mp_init(&num->value);
    mp_set_signed(&num->value, l);
    return num;
}

tlNum* tlNumFrom(mp_int n) {
    tlNum* num = tlAlloc(tlNumKind, sizeof(tlNum));
    num->value = n;
    return num;
}

// return a int or bignum depending on how many bits the representation needs
static mp_int MIN_INT_BIGNUM;
static mp_int MAX_INT_BIGNUM;
tlHandle tlNumberFrom(mp_int n) {
    if (mp_cmp(&n, &MIN_INT_BIGNUM) >= 0 && mp_cmp(&n, &MAX_INT_BIGNUM) <= 0) {
        tlHandle res = tlINT(mp_get_signed(&n));
        mp_clear(&n);
        return res;
    }
    return tlNumFrom(n);
}

tlHandle tlNumberFromDouble(double d) {
    if (d >= TL_MIN_INT && d <= TL_MAX_INT) return tlINT((intptr_t)d);
    warning("might be an incorrect number conversion: %f == %lld", d, (long long)d);
    return tlNumNew((int64_t)d);
}

tlNum* tlNumTo(tlHandle h) {
    assert(tlNumberIs(h));
    if (tlNumIs(h)) return tlNumAs(h);
    // (not through tl_int, which is an int: a small int above 2**31 would be cut off)
    if (tlIntIs(h)) return tlNumNew(tlIntToInt(h));
    if (tlDecimalIs(h)) {
        tlHandle n = decimalTrunc(tlDecimalAs(h));
        if (tlNumIs(n)) return tlNumAs(n);
        return tlNumNew(tlIntToInt(n));
    }
    // a float: its whole part
    tlHandle n = tlNumberFromDouble(trunc(tl_double(h)));
    if (tlNumIs(n)) return tlNumAs(n);
    return tlNumNew(tlIntToInt(n));
}

intptr_t tlNumToInt(tlNum* num) {
    return mp_get_signed(&num->value);
}
double tlNumToDouble(tlNum* num) {
    // all its digits, most significant first (mp_get_int gives only the lowest 32 bits)
    double res = 0;
    for (int i = num->value.used - 1; i >= 0; i--) res = ldexp(res, DIGIT_BIT) + (double)num->value.dp[i];
    return num->value.sign == MP_NEG? -res : res;
}
tlNum* tlNumNeg(tlNum* num) {
    mp_int res; mp_init(&res);
    mp_neg(&num->value, &res);
    return tlNumberFrom(res);
}
tlNum* tlNumAdd(tlNum* l, tlNum* r) {
    mp_int res; mp_init(&res);
    mp_add(&l->value, &r->value, &res);
    return tlNumberFrom(res);
}
tlNum* tlNumSub(tlNum* l, tlNum* r) {
    mp_int res; mp_init(&res);
    mp_sub(&l->value, &r->value, &res);
    return tlNumberFrom(res);
}
tlNum* tlNumMul(tlNum* l, tlNum* r) {
    mp_int res; mp_init(&res);
    mp_mul(&l->value, &r->value, &res);
    return tlNumberFrom(res);
}
tlNum* tlNumDiv(tlNum* l, tlNum* r) {
    mp_int res; mp_init(&res);
    mp_int remainder; mp_init(&remainder);
    mp_div(&l->value, &r->value, &res, &remainder);
    mp_clear(&remainder);
    return tlNumberFrom(res);
}
tlNum* tlNumRem(tlNum* l, tlNum* r) {
    mp_int res; mp_init(&res);
    mp_int remainder; mp_init(&remainder);
    mp_div(&l->value, &r->value, &res, &remainder);
    mp_clear(&res);
    return tlNumberFrom(remainder);
}
tlNum* tlNumMod(tlNum* l, tlNum* r) {
    mp_int res; mp_init(&res);
    mp_mod(&l->value, &r->value, &res);
    return tlNumberFrom(res);
}
// floored division and modulo, as in Python: the remainder has the sign of the divisor, so
// -1 % 5 == 4 and a == (a // b) * b + a % b, for small ints, bignums and floats alike (// of a
// float gives a whole number); r must not be zero, callers throw
tlHandle tlNumberFloorDiv(tlHandle l, tlHandle r) {
    if (tlIntIs(l) && tlIntIs(r)) {
        intptr_t a = tlIntToInt(l), b = tlIntToInt(r);
        intptr_t q = a / b, m = a % b;
        if (m != 0 && ((m < 0) != (b < 0))) q -= 1;
        return tlNUM(q); // TL_MIN_INT // -1 does not fit a small int
    }
    if (tlFloatIs(l) || tlFloatIs(r)) return tlNumberFromDouble(floor(tl_double(l) / tl_double(r)));
    if (tlDecimalIs(l) || tlDecimalIs(r)) return exactFloorDivMod(l, r, null);
    tlNum* rn = tlNumTo(r);
    mp_int q; mp_init(&q);
    mp_int m; mp_init(&m);
    mp_div(&tlNumTo(l)->value, &rn->value, &q, &m);
    if (!mp_iszero(&m) && m.sign != rn->value.sign) mp_sub_d(&q, 1, &q);
    mp_clear(&m);
    return tlNumberFrom(q);
}
tlHandle tlNumberMod(tlHandle l, tlHandle r) {
    if (tlIntIs(l) && tlIntIs(r)) {
        intptr_t b = tlIntToInt(r), m = tlIntToInt(l) % b;
        if (m != 0 && ((m < 0) != (b < 0))) m += b;
        return tlINT(m);
    }
    if (tlFloatIs(l) || tlFloatIs(r)) {
        double b = tl_double(r), m = fmod(tl_double(l), b);
        if (m != 0 && ((m < 0) != (b < 0))) m += b;
        return tlFLOAT(m);
    }
    if (tlDecimalIs(l) || tlDecimalIs(r)) {
        tlHandle mod = null;
        exactFloorDivMod(l, r, &mod);
        return mod;
    }
    return tlNumMod(tlNumTo(l), tlNumTo(r)); // mp_mod is floored already
}

// greatest common divisor and least common multiple of two integers (small or big), never negative
tlHandle tlNumberGcd(tlHandle l, tlHandle r) {
    if (tlIntIs(l) && tlIntIs(r)) {
        intptr_t a = tlIntToInt(l), b = tlIntToInt(r);
        if (a < 0) a = -a;
        if (b < 0) b = -b;
        while (b) { intptr_t t = a % b; a = b; b = t; }
        return tlNUM(a); // -TL_MIN_INT does not fit a small int
    }
    mp_int res; mp_init(&res);
    mp_gcd(&tlNumTo(l)->value, &tlNumTo(r)->value, &res);
    return tlNumberFrom(res);
}
tlHandle tlNumberLcm(tlHandle l, tlHandle r) {
    if (l == tlZero || r == tlZero) return tlZero;
    mp_int res; mp_init(&res);
    mp_lcm(&tlNumTo(l)->value, &tlNumTo(r)->value, &res);
    return tlNumberFrom(res);
}

tlNum* tlNumPow(tlNum* l, intptr_t r) {
    mp_int res; mp_init(&res);
    mp_expt_d(&l->value, r, &res);
    return tlNumberFrom(res);
}

static tlHandle _num_abs(tlTask* task, tlArgs* args) {
    tlNum* num = tlNumAs(tlArgsTarget(args));
    if (num->value.sign == MP_NEG) return tlNumNeg(num);
    return num;
}
static tlHandle _num_toString(tlTask* task, tlArgs* args) {
    tlNum* num = tlNumAs(tlArgsTarget(args));
    int base = tl_int_or(tlArgsGet(args, 0), 10);
    char buf[1024];
    switch (base) {
        case 2:
        mp_toradix_n(&num->value, buf, 2, sizeof(buf));
        break;
        case 8:
        mp_toradix_n(&num->value, buf, 8, sizeof(buf));
        break;
        case 10:
        mp_toradix_n(&num->value, buf, 10, sizeof(buf));
        break;
        case 16:
        mp_toradix_n(&num->value, buf, 16, sizeof(buf));
        break;
        default:
        TL_THROW("base must be 10 (default), 2, 8 or 16");
    }
    return tlStringFromCopy(buf, 0);
}

static tlHandle _num_bytes(tlTask* task, tlArgs* args) {
    tlNum* num = tlNumAs(tlArgsTarget(args));

    // count how many bytes
    mp_int t;
    mp_digit d;
    mp_init_copy(&t, &num->value);

    int bytes = 1; // first bit is sign
    mp_div_d(&t, (mp_digit)128, &t, &d);

    while (mp_iszero(&t) == MP_NO) {
        bytes += 1;
        mp_div_d(&t, (mp_digit)256, &t, &d);
    }
    mp_clear(&t);

    // now output them into a tlBin
    tlBin* bin = tlBinNew(bytes);

    mp_init_copy(&t, &num->value);
    mp_div_d(&t, 128, &t, &d);
    assert(d <= 127);
    tlBinSet_(bin, 0, d | t.sign << 7);

    bytes = 0;
    while (mp_iszero(&t) == MP_NO) {
        bytes += 1;
        mp_div_d(&t, 256, &t, &d);
        tlBinSet_(bin, bytes, d);
    }

    mp_clear(&t);
    return bin;
}

tlNum* tlNumFromBin(tlBin* bin) {
    mp_int t;
    mp_init(&t);
    mp_set(&t, 0);

    for (int i = tlBinSize(bin) - 1; i >= 1; i--) {
        mp_mul_2d(&t, 8, &t);
        mp_add_d(&t, (mp_digit)tlBinGet(bin, i), &t);
    }
    mp_mul_2d(&t, 7, &t);
    mp_add_d(&t, (mp_digit)(tlBinGet(bin, 0) & 0x7F), &t);
    t.sign = (tlBinGet(bin, 0) & 0x80) == 0x80? MP_NEG : MP_ZPOS;

    return tlNumFrom(t);
}

tlNum* tlNumFromBuffer(tlBuffer* buf, int len) {
    assert(tlBufferSize(buf) >= len);
    mp_int t;
    mp_init(&t);
    mp_set(&t, 0);

    for (int i = len - 1; i >= 1; i--) {
        mp_mul_2d(&t, 8, &t);
        mp_add_d(&t, (mp_digit)tlBufferPeekByte(buf, i), &t);
    }

    int last = tlBufferPeekByte(buf, 0);
    mp_mul_2d(&t, 7, &t);
    mp_add_d(&t, (mp_digit)(last & 0x7F), &t);
    t.sign = (last & 0x80) == 0x80? MP_NEG : MP_ZPOS;

    tlBufferReadSkip(buf, len);
    return tlNumFrom(t);
}

static tlHandle _Num_fromBytes(tlTask* task, tlArgs* args) {
    tlBin* bin = tlBinCast(tlArgsGet(args, 0));
    if (!bin) TL_THROW("expected Bytes as args[1]");
    return tlNumFromBin(bin);
}

static const char* numtoString(tlHandle v, char* buf, int size) {
    mp_toradix_n(&tlNumAs(v)->value, buf, 10, size); return buf;
}
static uint32_t numHash(tlHandle h, tlHandle* unhashable) {
    mp_int* n = &tlNumAs(h)->value;
    return murmurhash2a((uint8_t*)n->dp, n->used * sizeof(mp_digit)) + n->sign;
}
static bool numEquals(tlHandle left, tlHandle right) {
    return mp_cmp(&tlNumAs(left)->value, &tlNumAs(right)->value) == MP_EQ;
}
static tlHandle numCmp(tlHandle left, tlHandle right) {
    int cmp;
    if (!tlNumIs(left)) {
        mp_int nleft; mp_init(&nleft);
        if (tlFloatIs(left)) mp_set_double(&nleft, tl_double(left));
        else mp_set_signed(&nleft, tlIntToInt(left));
        cmp = mp_cmp(&nleft, &tlNumAs(right)->value);
    } else if (!tlNumIs(right)) {
        mp_int nright; mp_init(&nright);
        if (tlFloatIs(right)) mp_set_double(&nright, tl_double(right));
        else mp_set_signed(&nright, tlIntToInt(right));
        cmp = mp_cmp(&tlNumAs(left)->value, &nright);
    } else {
        cmp = mp_cmp(&tlNumAs(left)->value, &tlNumAs(right)->value);
    }
    if (cmp < 0) return tlSmaller;
    if (cmp > 0) return tlLarger;
    return tlEqual;
}

static tlKind _tlNumKind = {
    .name = "Number",
    .index = -5,
    .toString = numtoString,
    .hash = numHash,
    .equals = numEquals,
    .cmp = numCmp,
    .finalizer = numFinalizer,
};
tlKind* tlNumKind;


// ** decimal **

// A Decimal is an exact decimal number: coef / 10^scale, where coef is an Int or a Num and scale > 0
// (with scale 0 it would be an Int or a Num). The scale, the digits after the point, is also its
// precision: `0.10` has scale 2 and prints as "0.10", it is == 0.1.
//
// One rule decides the digits of every result (see decimalResult): a result keeps at least the digits
// of its most precise operand (the floor), and it is exact up to the larger of that and the task's
// precision (6 unless set with Decimal.precision); beyond it, it is rounded by the task's rounding
// mode (half away from zero unless set with Decimal.rounding).
// Trailing zeros past the floor are dropped. So: 0.1 + 0.2 == 0.3, 2.50 * 2 == 5.00, 1 / 4 == 0.25,
// 1 / 3 == 0.333333, 10.00 / 3 == 3.333333 (with Decimal.precision(2): 3.33).
// A Float only appears when asked for (Float(x)); a Float in an operation makes the result a Float.

struct tlDecimal {
    tlHead* head;
    int scale;      // > 0
    tlHandle coef;  // an Int or a Num
};
tlKind* tlDecimalKind;

#define TL_DEFAULT_PRECISION 6
#define TL_MAX_PRECISION 10000

static inline int imax(int a, int b) { return a > b? a : b; }

int tlTaskPrecision(tlTask* task) {
    // stored off by one, so a new (zeroed) task has the default
    if (!task || !task->precision) return TL_DEFAULT_PRECISION;
    return task->precision - 1;
}
void tlTaskSetPrecision(tlTask* task, int precision) {
    task->precision = precision + 1;
}

// how a result that has more digits than it may keep is rounded (Decimal.rounding); a new (zeroed)
// task has ROUND_HALF
enum { ROUND_HALF = 0, ROUND_EVEN, ROUND_FLOOR, ROUND_CEIL, ROUND_TRUNC, ROUND_MODES };
static const char* ROUND_NAMES[] = { "half", "even", "floor", "ceil", "trunc" };

int tlTaskRounding(tlTask* task) {
    return task? task->rounding : ROUND_HALF;
}

// a rounding mode by name, -1 if it is not one
static int roundingFrom(tlHandle h) {
    if (!h || !tlStringIs(h)) return -1;
    const char* name = tlStringData(tlStringAs(h));
    for (int i = 0; i < ROUND_MODES; i++) if (!strcmp(name, ROUND_NAMES[i])) return i;
    return -1;
}

// whether a result truncated towards zero gets one more unit away from zero; neg: the exact value
// is negative; half: the dropped part compared to one half (-1, 0, 1); exact: nothing was dropped;
// odd: the truncated result is odd. All rounding goes through here.
static bool roundAway(int mode, bool neg, int half, bool exact, bool odd) {
    if (exact) return false;
    switch (mode) {
        case ROUND_EVEN: return half > 0 || (half == 0 && odd);
        case ROUND_FLOOR: return neg;
        case ROUND_CEIL: return !neg;
        case ROUND_TRUNC: return false;
        default: return half >= 0;
    }
}

// powers of ten that fit an int64
static const int64_t POW10[] = {
    1LL, 10LL, 100LL, 1000LL, 10000LL, 100000LL, 1000000LL, 10000000LL, 100000000LL,
    1000000000LL, 10000000000LL, 100000000000LL, 1000000000000LL, 10000000000000LL,
    100000000000000LL, 1000000000000000LL, 10000000000000000LL, 100000000000000000LL,
    1000000000000000000LL,
};

static bool mulPow10Small(int64_t c, int n, int64_t* out) {
    if (n < 0 || n > 18) return false;
    return !__builtin_mul_overflow(c, POW10[n], out);
}

// an exact number as small parts: coef and scale, if its coef is an Int
static bool smallParts(tlHandle h, int64_t* c, int* s) {
    if (tlIntIs(h)) { *c = tlIntToInt(h); *s = 0; return true; }
    if (tlDecimalIs(h)) {
        tlDecimal* d = tlDecimalAs(h);
        if (!tlIntIs(d->coef)) return false;
        *c = tlIntToInt(d->coef); *s = d->scale; return true;
    }
    if (tlNullIs(h)) { *c = 0; *s = 0; return true; }
    return false;
}

// an exact number (Int, Num, Decimal, null) as parts: c (mp_init'ed by caller) and its scale
static int exactParts(tlHandle h, mp_int* c) {
    if (tlIntIs(h)) { mp_set_signed(c, tlIntToInt(h)); return 0; }
    if (tlNumIs(h)) { mp_copy(&tlNumAs(h)->value, c); return 0; }
    if (tlDecimalIs(h)) { tlDecimal* d = tlDecimalAs(h); exactParts(d->coef, c); return d->scale; }
    mp_zero(c);
    return 0;
}

static int scaleOf(tlHandle h) {
    return tlDecimalIs(h)? tlDecimalAs(h)->scale : 0;
}

// out = a * 10^n, n >= 0; out may be a
static void mulPow10(mp_int* a, int n, mp_int* out) {
    if (n <= 0) { if (a != out) mp_copy(a, out); return; }
    mp_int p; mp_init(&p);
    if (n <= 18) mp_set_signed(&p, POW10[n]);
    else { mp_set(&p, 10); mp_expt_d(&p, n, &p); }
    mp_mul(a, &p, out);
    mp_clear(&p);
}

// q = n / d, rounded by mode
static void divRound(mp_int* n, mp_int* d, mp_int* q, int mode) {
    mp_int quo, rem; mp_init(&quo); mp_init(&rem);
    mp_div(n, d, &quo, &rem); // truncated, rem has the sign of n
    if (!mp_iszero(&rem)) {
        bool neg = (n->sign == MP_NEG) != (d->sign == MP_NEG);
        mp_mul_2(&rem, &rem);
        int half = mp_cmp_mag(&rem, d);
        half = half == MP_LT? -1 : half == MP_GT? 1 : 0;
        if (roundAway(mode, neg, half, false, mp_isodd(&quo))) {
            if (neg) mp_sub_d(&quo, 1, &quo); else mp_add_d(&quo, 1, &quo);
        }
    }
    mp_exch(&quo, q);
    mp_clear(&quo); mp_clear(&rem);
}

// c from scale `from` to scale `to`, rounding by mode when it gets less digits
static void rescale(mp_int* c, int from, int to, int mode) {
    if (to >= from) { mulPow10(c, to - from, c); return; }
    mp_int d; mp_init(&d); mp_set(&d, 1);
    mulPow10(&d, from - to, &d);
    divRound(c, &d, c, mode);
    mp_clear(&d);
}

// drop trailing zeros while the scale is larger than floor; returns the new scale
static int trimTo(mp_int* c, int scale, int floor) {
    if (scale <= floor) return scale;
    if (mp_iszero(c)) return floor;
    mp_int q; mp_init(&q);
    while (scale > floor) {
        mp_digit r;
        mp_div_d(c, 10, &q, &r);
        if (r) break;
        mp_exch(&q, c);
        scale--;
    }
    mp_clear(&q);
    return scale;
}

// c / p rounded by mode, p > 0
static int64_t roundSmall(int64_t c, int64_t p, int mode) {
    int64_t q = c / p, r = c % p;
    if (r < 0) r = -r;
    int half = r < p - r? -1 : r > p - r? 1 : 0;
    if (roundAway(mode, c < 0, half, r == 0, q % 2 != 0)) q += c < 0? -1 : 1;
    return q;
}

// a number from c / 10^scale; an Int or Num for scale 0; takes c
static tlHandle decimalFrom(mp_int c, int scale) {
    if (scale <= 0) {
        if (scale < 0) mulPow10(&c, -scale, &c);
        return tlNumberFrom(c);
    }
    tlDecimal* d = tlAlloc(tlDecimalKind, sizeof(tlDecimal));
    d->scale = scale;
    d->coef = tlNumberFrom(c);
    return d;
}

static tlHandle decimalSmall(int64_t c, int scale) {
    if (scale <= 0) return tlNUM(c);
    tlDecimal* d = tlAlloc(tlDecimalKind, sizeof(tlDecimal));
    d->scale = scale;
    d->coef = tlNUM(c);
    return d;
}

// round an exact result with `scale` digits to the result rule: at most max(floor, precision)
// digits, trailing zeros dropped down to floor
static tlHandle decimalResult(mp_int c, int scale, int floor, int precision, int mode) {
    int cap = imax(floor, precision);
    if (scale > cap) { rescale(&c, scale, cap, mode); scale = cap; }
    scale = trimTo(&c, scale, floor);
    return decimalFrom(c, scale);
}

static tlHandle decimalResultSmall(int64_t c, int scale, int floor, int precision, int mode) {
    int cap = imax(floor, precision);
    if (scale > cap) {
        if (scale - cap > 18) {
            // all digits dropped: c is less than one unit, only floor, ceil (or 0) are left
            bool away = roundAway(mode, c < 0, -1, c == 0, false);
            c = away? (c < 0? -1 : 1) : 0;
        } else c = roundSmall(c, POW10[scale - cap], mode);
        scale = cap;
    }
    if (c == 0) scale = floor;
    while (scale > floor && c % 10 == 0) { c /= 10; scale--; }
    return decimalSmall(c, scale);
}

tlHandle tlDecimalFromParts(tlHandle coef, int scale) {
    mp_int c; mp_init(&c);
    exactParts(coef, &c);
    return decimalFrom(c, scale);
}

// parse a decimal number: [+-]digits[.digits][e[+-]digits], underscores between digits are allowed;
// returns null if it is not one
tlHandle tlDecimalParse(const char* s, int len) {
    if (len < 0) len = (int)strlen(s);
    char digits[len + 2];
    int n = 0, scale = 0, i = 0;
    bool neg = false, point = false, any = false;
    if (i < len && (s[i] == '-' || s[i] == '+')) { neg = s[i] == '-'; i++; }
    digits[n++] = neg? '-' : '+';
    for (; i < len; i++) {
        char ch = s[i];
        if (ch >= '0' && ch <= '9') { digits[n++] = ch; any = true; if (point) scale++; continue; }
        if (ch == '_' && any) continue;
        if (ch == '.' && !point) { point = true; continue; }
        break;
    }
    if (!any) return null;
    if (i < len && (s[i] == 'e' || s[i] == 'E')) {
        i++;
        bool eneg = false;
        if (i < len && (s[i] == '-' || s[i] == '+')) { eneg = s[i] == '-'; i++; }
        if (i >= len) return null;
        long e = 0;
        for (; i < len; i++) {
            if (s[i] < '0' || s[i] > '9') return null;
            e = e * 10 + (s[i] - '0');
            if (e > 100000) return null;
        }
        scale += eneg? (int)e : -(int)e;
    }
    if (i != len) return null;
    digits[n] = 0;
    mp_int c; mp_init(&c);
    mp_read_radix(&c, digits[0] == '+'? digits + 1 : digits, 10);
    return decimalFrom(c, scale);
}

// the shortest decimal that reads back as d; null for inf and nan
tlHandle tlDecimalFromDouble(double d) {
    if (!isfinite(d)) return null;
    if (d == trunc(d) && d >= (double)TL_MIN_INT && d <= (double)TL_MAX_INT) return tlINT((intptr_t)d);
    char buf[64];
    for (int p = 1; p <= 17; p++) {
        snprintf(buf, sizeof(buf), "%.*g", p, d);
        if (strtod(buf, null) == d) break;
    }
    return tlDecimalParse(buf, -1);
}

// d rounded to digits after the point by mode (trailing zeros dropped); null for inf and nan
static tlHandle decimalFromDoubleRounded(double d, int digits, int mode) {
    if (!isfinite(d)) return null;
    tlHandle exact = tlDecimalFromDouble(d);
    if (scaleOf(exact) <= digits) return exact;
    mp_int c; mp_init(&c);
    int s = exactParts(exact, &c);
    return decimalResult(c, s, 0, digits, mode);
}
tlHandle tlDecimalFromDoubleRounded(double d, int digits) {
    return decimalFromDoubleRounded(d, digits, ROUND_HALF);
}

static char* decimalToCString(tlDecimal* d, char* buf, int size, bool alloc) {
    mp_int c; mp_init(&c);
    exactParts(d->coef, &c);
    bool neg = c.sign == MP_NEG;
    mp_abs(&c, &c);
    int n = 0;
    mp_radix_size(&c, 10, &n); // includes the terminating zero
    char digits[n + 1];
    mp_toradix(&c, digits, 10);
    mp_clear(&c);
    int len = (int)strlen(digits);
    int whole = len - d->scale;
    int total = (neg? 1 : 0) + (whole > 0? whole : 1) + 1 + d->scale + 1;
    if (alloc || total > size) { buf = malloc_atomic(total); }
    char* p = buf;
    if (neg) *p++ = '-';
    if (whole > 0) { memcpy(p, digits, whole); p += whole; }
    else *p++ = '0';
    *p++ = '.';
    for (int i = whole; i < 0; i++) *p++ = '0';
    int from = whole > 0? whole : 0;
    memcpy(p, digits + from, len - from); p += len - from;
    *p = 0;
    return buf;
}

static const char* decimaltoString(tlHandle v, char* buf, int size) {
    return decimalToCString(tlDecimalAs(v), buf, size, false);
}

static double decimalToDouble(tlDecimal* d) {
    if (tlIntIs(d->coef) && d->scale <= 22) {
        int64_t c = tlIntToInt(d->coef);
        if (c > -(1LL << 53) && c < (1LL << 53)) {
            static const double P[] = { 1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11,
                    1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22 };
            return (double)c / P[d->scale]; // both exact, so correctly rounded
        }
    }
    char* s = decimalToCString(d, null, 0, true);
    return strtod(s, null);
}

// the whole part of a decimal (towards zero) as an Int or Num
static tlHandle decimalTrunc(tlDecimal* d) {
    mp_int c; mp_init(&c);
    exactParts(d->coef, &c);
    mp_int p; mp_init(&p); mp_set(&p, 1); mulPow10(&p, d->scale, &p);
    mp_int r; mp_init(&r);
    mp_div(&c, &p, &c, &r);
    mp_clear(&p); mp_clear(&r);
    return tlNumberFrom(c);
}

static tlHandle decimalFloorCeil(tlDecimal* d, bool ceil) {
    mp_int c; mp_init(&c);
    exactParts(d->coef, &c);
    mp_int p; mp_init(&p); mp_set(&p, 1); mulPow10(&p, d->scale, &p);
    mp_int r; mp_init(&r);
    mp_div(&c, &p, &c, &r);
    if (!mp_iszero(&r)) {
        if (ceil && r.sign != MP_NEG) mp_add_d(&c, 1, &c);
        if (!ceil && r.sign == MP_NEG) mp_sub_d(&c, 1, &c);
    }
    mp_clear(&p); mp_clear(&r);
    return tlNumberFrom(c);
}

// numbers that are == hash the same: a decimal with no fraction like an Int or Num, else like a Float
static uint32_t decimalHash(tlHandle h, tlHandle* unhashable) {
    tlDecimal* d = tlDecimalAs(h);
    mp_int c; mp_init(&c);
    int s = trimTo(&c, exactParts(d, &c), 0);
    if (s == 0) {
        tlHandle n = tlNumberFrom(c);
        return tl_kind(n)->hash(n, null);
    }
    mp_clear(&c);
    double v = decimalToDouble(d);
    return murmurhash2a((uint8_t*)&v, sizeof(double)) + 3;
}

static bool decimalEquals(tlHandle left, tlHandle right);
static tlHandle decimalCmp(tlHandle left, tlHandle right);

static tlKind _tlDecimalKind = {
    .name = "Decimal",
    .toString = decimaltoString,
    .hash = decimalHash,
    .equals = decimalEquals,
    .cmp = decimalCmp,
};

// ** arithmetic on all numbers **
// Int, Num and Decimal are exact; a Float on either side makes it a Float operation

static inline bool anyFloat(tlHandle l, tlHandle r) { return tlFloatIs(l) || tlFloatIs(r); }

tlHandle tlNumberCompare(tlHandle l, tlHandle r) {
    if (anyFloat(l, r)) {
        double a = tl_double(l), b = tl_double(r);
        if (a < b) return tlSmaller;
        if (a > b) return tlLarger;
        if (a == b) return tlEqual;
        return null; // NaN
    }
    int64_t ca, cb; int sa, sb;
    if (smallParts(l, &ca, &sa) && smallParts(r, &cb, &sb)) {
        int s = imax(sa, sb);
        int64_t A, B;
        if (mulPow10Small(ca, s - sa, &A) && mulPow10Small(cb, s - sb, &B)) {
            return A < B? tlSmaller : A > B? tlLarger : tlEqual;
        }
    }
    mp_int a, b; mp_init(&a); mp_init(&b);
    sa = exactParts(l, &a); sb = exactParts(r, &b);
    int s = imax(sa, sb);
    mulPow10(&a, s - sa, &a); mulPow10(&b, s - sb, &b);
    int cmp = mp_cmp(&a, &b);
    mp_clear(&a); mp_clear(&b);
    return cmp < 0? tlSmaller : cmp > 0? tlLarger : tlEqual;
}

static bool decimalEquals(tlHandle left, tlHandle right) {
    return tlNumberCompare(left, right) == tlEqual;
}
static tlHandle decimalCmp(tlHandle left, tlHandle right) {
    return tlNumberCompare(left, right);
}

tlHandle tlNumberAdd(tlTask* task, tlHandle l, tlHandle r, bool sub) {
    if (anyFloat(l, r)) return tlFLOAT(sub? tl_double(l) - tl_double(r) : tl_double(l) + tl_double(r));
    int64_t ca, cb; int sa, sb;
    if (smallParts(l, &ca, &sa) && smallParts(r, &cb, &sb)) {
        int s = imax(sa, sb);
        int64_t A, B, res;
        if (mulPow10Small(ca, s - sa, &A) && mulPow10Small(cb, s - sb, &B)) {
            bool overflow = sub? __builtin_sub_overflow(A, B, &res) : __builtin_add_overflow(A, B, &res);
            if (!overflow) return decimalSmall(res, s);
        }
    }
    mp_int a, b; mp_init(&a); mp_init(&b);
    sa = exactParts(l, &a); sb = exactParts(r, &b);
    int s = imax(sa, sb);
    mulPow10(&a, s - sa, &a); mulPow10(&b, s - sb, &b);
    if (sub) mp_sub(&a, &b, &a); else mp_add(&a, &b, &a);
    mp_clear(&b);
    return decimalFrom(a, s);
}

tlHandle tlNumberMul(tlTask* task, tlHandle l, tlHandle r) {
    if (anyFloat(l, r)) return tlFLOAT(tl_double(l) * tl_double(r));
    int precision = tlTaskPrecision(task), mode = tlTaskRounding(task);
    int64_t ca, cb; int sa, sb;
    if (smallParts(l, &ca, &sa) && smallParts(r, &cb, &sb)) {
        int64_t res;
        if (!__builtin_mul_overflow(ca, cb, &res)) {
            return decimalResultSmall(res, sa + sb, imax(sa, sb), precision, mode);
        }
    }
    mp_int a, b; mp_init(&a); mp_init(&b);
    sa = exactParts(l, &a); sb = exactParts(r, &b);
    mp_mul(&a, &b, &a);
    mp_clear(&b);
    return decimalResult(a, sa + sb, imax(sa, sb), precision, mode);
}

// l / r, rounded to the result rule; *rem gets the leftover l - q * r (exact); r must not be zero
static tlHandle numberDivide(tlHandle l, tlHandle r, int floor, int precision, int mode, tlHandle* rem) {
    int cap = imax(floor, precision);
    int64_t ca, cb; int sa, sb;
    if (smallParts(l, &ca, &sa) && smallParts(r, &cb, &sb) && cb != 0) {
        // all in int64: n = ca * 10^(sb + cap - sa), q = round(n / cb), leftover ca * 10^(t - sa) - q * cb
        int64_t n;
        if (mulPow10Small(ca, sb + cap - sa, &n) && !(n == INT64_MIN && cb == -1)) {
            int64_t q = n / cb, m = n % cb;
            int64_t am = m < 0? -m : m, ab = cb < 0? -cb : cb;
            bool neg = (n < 0) != (cb < 0);
            int half = am < ab - am? -1 : am > ab - am? 1 : 0;
            if (roundAway(mode, neg, half, m == 0, q % 2 != 0)) q += neg? -1 : 1;
            int qs = cap;
            if (q == 0) qs = floor;
            while (qs > floor && q % 10 == 0) { q /= 10; qs--; }
            if (!rem) return decimalSmall(q, qs);
            int t = imax(sa, qs + sb);
            int64_t A, QB, R;
            if (mulPow10Small(ca, t - sa, &A) && !__builtin_mul_overflow(q, cb, &QB) &&
                    mulPow10Small(QB, t - (qs + sb), &QB) && !__builtin_sub_overflow(A, QB, &R)) {
                int rs = t;
                if (R == 0) rs = floor;
                while (rs > floor && R % 10 == 0) { R /= 10; rs--; }
                *rem = decimalSmall(R, rs);
                return decimalSmall(q, qs);
            }
        }
    }
    mp_int a, b, q; mp_init(&a); mp_init(&b); mp_init(&q);
    sa = exactParts(l, &a); sb = exactParts(r, &b);
    // q at scale cap: a * 10^(sb + cap - sa) / b, where cap >= sa
    mp_int n; mp_init(&n);
    mulPow10(&a, sb + cap - sa, &n);
    divRound(&n, &b, &q, mode);
    mp_clear(&n);
    int qs = trimTo(&q, cap, floor);
    if (rem) {
        // l - q * r, at scale max(sa, qs + sb)
        mp_int qb; mp_init(&qb);
        mp_mul(&q, &b, &qb);
        int t = imax(sa, qs + sb);
        mulPow10(&a, t - sa, &a);
        mulPow10(&qb, t - (qs + sb), &qb);
        mp_sub(&a, &qb, &a);
        mp_clear(&qb);
        int rs = trimTo(&a, t, floor);
        *rem = decimalFrom(a, rs);
    } else {
        mp_clear(&a);
    }
    mp_clear(&b);
    return decimalFrom(q, qs);
}

static bool numberIsZero(tlHandle h) {
    if (tlIntIs(h)) return h == tlZero;
    if (tlDecimalIs(h)) return tlDecimalAs(h)->coef == tlZero;
    if (tlNullIs(h)) return true;
    if (tlNumIs(h)) return false;
    return tl_double(h) == 0;
}

// l / r: the quotient and the leftover (l - q * r) as two results; a Float gives one Float
tlHandle tlNumberDiv(tlTask* task, tlHandle l, tlHandle r) {
    if (anyFloat(l, r)) return tlFLOAT(tl_double(l) / tl_double(r));
    if (numberIsZero(r)) TL_THROW("divide by zero: %s / 0", tl_str(l));
    tlHandle rem = null;
    tlHandle q = numberDivide(l, r, imax(scaleOf(l), scaleOf(r)), tlTaskPrecision(task), tlTaskRounding(task), &rem);
    return tlResultFrom(q, rem, null);
}

// floored division and modulo of exact numbers at their common scale; the quotient is whole
static tlHandle exactFloorDivMod(tlHandle l, tlHandle r, tlHandle* mod) {
    mp_int a, b, q, m; mp_init(&a); mp_init(&b); mp_init(&q); mp_init(&m);
    int sa = exactParts(l, &a), sb = exactParts(r, &b);
    int s = imax(sa, sb);
    mulPow10(&a, s - sa, &a); mulPow10(&b, s - sb, &b);
    mp_div(&a, &b, &q, &m);
    if (!mp_iszero(&m) && m.sign != b.sign) {
        mp_sub_d(&q, 1, &q);
        mp_add(&m, &b, &m);
    }
    mp_clear(&a); mp_clear(&b);
    if (mod) *mod = decimalFrom(m, s); else mp_clear(&m);
    return tlNumberFrom(q);
}

static tlHandle decimalPowInt(tlHandle base, intptr_t p, int precision, int mode) {
    int sb = scaleOf(base);
    mp_int c; mp_init(&c);
    exactParts(base, &c);
    mp_expt_d(&c, (mp_digit)(p < 0? -p : p), &c);
    if (p >= 0) return decimalResult(c, sb * (int)p, sb, precision, mode);
    tlHandle pos = decimalFrom(c, sb * (int)-p);
    if (numberIsZero(pos)) return null;
    return numberDivide(tlOne, pos, sb, precision, mode, null);
}

// a value as a whole number if it is one (2 or 2.0), else null
static tlHandle wholeOf(tlHandle h) {
    if (tlIntIs(h) || tlNumIs(h)) return h;
    if (tlDecimalIs(h)) {
        mp_int c; mp_init(&c);
        int s = trimTo(&c, exactParts(h, &c), 0);
        if (s == 0) return tlNumberFrom(c);
        mp_clear(&c);
    }
    return null;
}

tlHandle tlNumberPow(tlTask* task, tlHandle l, tlHandle r) {
    if (anyFloat(l, r)) return tlFLOAT(pow(tl_double(l), tl_double(r)));
    int precision = tlTaskPrecision(task), mode = tlTaskRounding(task);
    tlHandle whole = wholeOf(r);
    if (whole && tlIntIs(whole)) {
        intptr_t p = tlIntToInt(whole);
        if (p >= 100000 || p <= -100000) TL_THROW("'**' out of range: %s ** %s", tl_str(l), tl_str(r));
        if (!tlDecimalIs(l) && p >= 0) {
            mp_int c; mp_init(&c);
            exactParts(l, &c);
            mp_expt_d(&c, (mp_digit)p, &c);
            return tlNumberFrom(c);
        }
        tlHandle res = decimalPowInt(l, p, precision, mode);
        if (!res) TL_THROW("divide by zero: %s ** %s", tl_str(l), tl_str(r));
        return res;
    }
    if (whole) TL_THROW("'**' out of range: %s ** %s", tl_str(l), tl_str(r));
    // a fractional power: through a double, rounded to the result rule
    double d = pow(tl_double(l), tl_double(r));
    tlHandle res = decimalFromDoubleRounded(d, imax(imax(scaleOf(l), scaleOf(r)), precision), mode);
    if (!res) TL_THROW("'**' has no number result: %s ** %s", tl_str(l), tl_str(r));
    return res;
}

tlHandle tlNumberSqrt(tlTask* task, tlHandle v) {
    if (tlFloatIs(v)) return tlFLOAT(sqrt(tl_double(v)));
    mp_int c; mp_init(&c);
    int s = exactParts(v, &c);
    if (c.sign == MP_NEG) TL_THROW("sqrt of a negative number: %s", tl_str(v));
    int cap = imax(s, tlTaskPrecision(task));
    // sqrt(c / 10^s) * 10^cap == sqrt(n) with n = c * 10^(2 * cap - s); r = floor(sqrt(n)), and the
    // dropped part is more than a half when 4n > (2r + 1)^2 (never equal: one is even, one odd)
    mp_int n, r, t; mp_init(&n); mp_init(&r); mp_init(&t);
    mulPow10(&c, 2 * cap - s, &n);
    mp_sqrt(&n, &r);
    mp_sqr(&r, &t);
    bool exact = mp_cmp(&t, &n) == MP_EQ;
    mp_mul_2(&r, &t); mp_add_d(&t, 1, &t); mp_sqr(&t, &t);
    mp_mul_2d(&n, 2, &n);
    int half = mp_cmp(&n, &t) == MP_GT? 1 : -1;
    if (roundAway(tlTaskRounding(task), false, half, exact, mp_isodd(&r))) mp_add_d(&r, 1, &r);
    mp_clear(&n); mp_clear(&t); mp_clear(&c);
    int rs = trimTo(&r, cap, s);
    return decimalFrom(r, rs);
}

// a result of a math function (sin, cos, ...) on v: a Float for a Float, else a Decimal rounded to
// the task's precision (or to the digits of v, if it has more)
tlHandle tlNumberFromMath(tlTask* task, tlHandle v, double d) {
    if (tlFloatIs(v)) return tlFLOAT(d);
    tlHandle res = decimalFromDoubleRounded(d, imax(scaleOf(v), tlTaskPrecision(task)), tlTaskRounding(task));
    if (!res) TL_THROW("no number result for: %s", tl_str(v));
    return res;
}

static uint64_t rngU64(tlTask* task, uint64_t bound, uint64_t (*next)(tlTask*)) {
    if (bound <= 1) return 0;
    uint64_t threshold = (-bound) % bound;
    for (;;) {
        uint64_t r = next(task);
        if (r >= threshold) return r % bound;
    }
}

// uniform mp_int in [0, bound) for bound > 0; out must be mp_init'ed
static void rngBig(tlTask* task, mp_int* bound, uint64_t (*next)(tlTask*), mp_int* out) {
    int bits = mp_count_bits(bound);
    if (bits <= 62) {
        uint64_t b = (uint64_t)mp_get_signed(bound);
        uint64_t k = rngU64(task, b, next);
        mp_set_signed(out, (intptr_t)k);
        return;
    }
    int words = (bits + 31) / 32;
    int topBits = bits % 32;
    uint32_t topMask = topBits == 0? 0xFFFFFFFFu : ((1u << topBits) - 1u);
    mp_int cand; mp_init(&cand);
    for (;;) {
        mp_zero(&cand);
        int i = words - 1;
        while (i >= 0) {
            uint64_t r = next(task);
            uint32_t hi = (uint32_t)(r >> 32);
            uint32_t lo = (uint32_t)(r & 0xFFFFFFFFu);
            if (i == words - 1) hi &= topMask;
            mp_mul_2d(&cand, 32, &cand);
            mp_add_d(&cand, hi, &cand);
            i--;
            if (i >= 0) {
                mp_mul_2d(&cand, 32, &cand);
                mp_add_d(&cand, lo, &cand);
                i--;
            }
        }
        if (mp_cmp(&cand, bound) == MP_LT) {
            mp_copy(&cand, out);
            mp_clear(&cand);
            return;
        }
    }
}

tlHandle tlNumberRandomDecimal(tlTask* task, tlHandle lo, tlHandle hi, uint64_t (*next)(tlTask*)) {
    mp_int a, b; mp_init(&a); mp_init(&b);
    int sa = exactParts(lo, &a);
    int sb = exactParts(hi, &b);
    int prec = tlTaskPrecision(task);
    int maxS = imax(sa, sb);
    int scale = imax(maxS, prec);
    int floor = scale == 0? 0 : imax(maxS, 1);
    mulPow10(&a, scale - sa, &a);
    mulPow10(&b, scale - sb, &b);
    if (mp_cmp(&a, &b) == MP_GT) {
        mp_clear(&a); mp_clear(&b);
        TL_THROW("random: min must be <= max");
    }
    mp_int span; mp_init(&span);
    mp_sub(&b, &a, &span);
    if (mp_iszero(&span)) {
        mp_clear(&b); mp_clear(&span);
        int rs = trimTo(&a, scale, floor);
        return decimalFrom(a, rs);
    }
    mp_int k; mp_init(&k);
    rngBig(task, &span, next, &k);
    mp_add(&a, &k, &a);
    mp_clear(&b); mp_clear(&span); mp_clear(&k);
    int rs = trimTo(&a, scale, floor);
    return decimalFrom(a, rs);
}

tlHandle tlNumberRandomInt(tlTask* task, tlHandle lo, tlHandle hi, bool inclusive, uint64_t (*next)(tlTask*), int* pauseUpto) {
    mp_int a, b; mp_init(&a); mp_init(&b);
    exactParts(lo, &a);
    exactParts(hi, &b);
    if (mp_cmp(&a, &b) == MP_GT) {
        mp_clear(&a); mp_clear(&b);
        TL_THROW("random: min must be <= max");
    }
    mp_int span; mp_init(&span);
    mp_sub(&b, &a, &span);
    if (inclusive) mp_add_d(&span, 1, &span);
    if (mp_iszero(&span)) {
        mp_clear(&b); mp_clear(&span);
        return tlNumberFrom(a);
    }
    if (pauseUpto && mp_count_bits(&span) <= 31) {
        intptr_t s = mp_get_signed(&span);
        if (s > 0 && s <= INT_MAX) {
            mp_clear(&a); mp_clear(&b); mp_clear(&span);
            *pauseUpto = (int)s;
            return null;
        }
    }
    mp_int k; mp_init(&k);
    rngBig(task, &span, next, &k);
    mp_add(&a, &k, &a);
    mp_clear(&b); mp_clear(&span); mp_clear(&k);
    return tlNumberFrom(a);
}

tlHandle tlNumberNeg(tlHandle v) {
    if (tlIntIs(v)) return tlNUM(-tlIntToInt(v));
    if (tlFloatIs(v)) return tlFLOAT(-tl_double(v));
    if (tlNumIs(v)) return tlNumNeg(tlNumAs(v));
    mp_int c; mp_init(&c);
    int s = exactParts(v, &c);
    mp_neg(&c, &c);
    return decimalFrom(c, s);
}

static tlHandle _decimal_abs(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsTarget(args);
    if (tlNumberCompare(v, tlZero) == tlSmaller) return tlNumberNeg(v);
    return v;
}
static tlHandle _decimal_floor(tlTask* task, tlArgs* args) {
    return decimalFloorCeil(tlDecimalAs(tlArgsTarget(args)), false);
}
static tlHandle _decimal_ceil(tlTask* task, tlArgs* args) {
    return decimalFloorCeil(tlDecimalAs(tlArgsTarget(args)), true);
}
static tlHandle _decimal_trunc(tlTask* task, tlArgs* args) {
    return decimalTrunc(tlDecimalAs(tlArgsTarget(args)));
}

// the rounding mode of a `rounding=` argument, or the task's; -1 if it names no mode
static int roundingArg(tlTask* task, tlArgs* args) {
    tlHandle name = tlArgsGetNamed(args, tlSYM("rounding"));
    if (!name || tlNullIs(name)) return tlTaskRounding(task);
    return roundingFrom(name);
}
#define ROUNDING_ERROR(what) TL_THROW("%s: rounding must be \"half\", \"even\", \"floor\", \"ceil\" or \"trunc\", not: %s", \
        what, tl_str(tlArgsGetNamed(args, tlSYM("rounding"))))

static double roundDouble(double x, int mode) {
    switch (mode) {
        case ROUND_EVEN: return nearbyint(x); // the default floating point mode: ties to even
        case ROUND_FLOOR: return floor(x);
        case ROUND_CEIL: return ceil(x);
        case ROUND_TRUNC: return trunc(x);
        default: return round(x);
    }
}

//. Number.round(digits=0, rounding): the number rounded to #digits after the point; half away from
//. zero, unless the task's rounding (Decimal.rounding) or [rounding] says otherwise
//. without digits it is a whole number; with them it has exactly that many digits (it keeps them)
//. [rounding] "half" (2.5 is 3, -2.5 is -3), "even" (2.5 is 2, 3.5 is 4), "floor", "ceil" or "trunc"
//. > 2.5.round == 3
//. > 3.14159.round(2) == 3.14
//. > toString(5.round(2)) == "5.00"
//. > 0.125.round(2, rounding="even") == 0.12
static tlHandle _number_round(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsTarget(args);
    tlHandle d = tlArgsGet(args, 0);
    int digits = d? tl_int(d) : 0;
    if (digits < 0 || digits > TL_MAX_PRECISION) TL_THROW("round(digits) needs 0 to %d digits", TL_MAX_PRECISION);
    int mode = roundingArg(task, args);
    if (mode < 0) ROUNDING_ERROR("round");
    if (tlFloatIs(v)) {
        double x = tl_double(v);
        if (!d) return tlNumberFromDouble(roundDouble(x, mode));
        double p = pow(10, digits);
        return tlFLOAT(roundDouble(x * p, mode) / p);
    }
    mp_int c; mp_init(&c);
    int s = exactParts(v, &c);
    rescale(&c, s, digits, mode);
    return decimalFrom(c, digits);
}

//. Number.precision: the digits after the point this number has: 0 for whole numbers, 2 for 0.10,
//. null for a Float
static tlHandle _number_precision(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsTarget(args);
    if (tlFloatIs(v)) return tlNull;
    return tlINT(scaleOf(v));
}

static tlHandle _decimal_toString(tlTask* task, tlArgs* args) {
    int base = tl_int_or(tlArgsGet(args, 0), 10);
    if (base != 10) TL_THROW("a Decimal can only be written in base 10");
    return tlStringFromTake(decimalToCString(tlDecimalAs(tlArgsTarget(args)), null, 0, true), 0);
}
static tlHandle _decimal_hash(tlTask* task, tlArgs* args) {
    return tlINT(decimalHash(tlArgsTarget(args), null));
}

//. object Float: a binary floating point number (a double); only made when asked for: Float(x)
//. Float(x): x as a Float; x can be a number or a String; `1.5f` is a Float literal
//. a Float prints plain (`print 1.5f` writes 1.5), and as code in collections and repr: `[1.5f]`
//. > Float(0.1) + Float(0.2) != 0.3
static tlHandle _Float(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (tlFloatIs(v)) return v;
    if (tlNumberIs(v)) return tlFLOAT(tl_double(v));
    if (tlStringIs(v)) {
        const char* s = tlStringData(tlStringAs(v));
        char* end = null;
        double d = strtod(s, &end);
        if (end == s || *end) return tlNull;
        return tlFLOAT(d);
    }
    TL_THROW("Float() needs a number or a string, not: %s", tl_str(v));
}

//. object Decimal: an exact decimal number, like 0.1 or 2.50, its digits after the point are its
//. precision; results of operations keep the digits of the most precise number, and are exact up
//. to the precision of the task (6 by default, see Decimal.precision), beyond that rounded
//. Decimal(x, digits, rounding): x as an exact number; a Float becomes the shortest decimal that
//. reads as it, with digits it is rounded to that many digits after the point (see round)
//. > Decimal(Float(0.1)) == 0.1
//. > Decimal(1, 2) == 1.00
static tlHandle _Decimal(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    tlHandle d = tlArgsGet(args, 1);
    tlHandle res = null;
    if (tlFloatIs(v)) {
        res = tlDecimalFromDouble(tl_double(v));
        if (!res) TL_THROW("Decimal() cannot hold: %s", tl_str(v));
    } else if (tlNumberIs(v)) {
        res = v;
    } else if (tlStringIs(v)) {
        tlString* str = tlStringAs(v);
        res = tlDecimalParse(tlStringData(str), tlStringSize(str));
        if (!res) return tlNull;
    } else {
        TL_THROW("Decimal() needs a number or a string, not: %s", tl_str(v));
    }
    if (!d) return res;
    int digits = tl_int(d);
    if (digits < 0 || digits > TL_MAX_PRECISION) TL_THROW("Decimal(x, digits) needs 0 to %d digits", TL_MAX_PRECISION);
    int mode = roundingArg(task, args);
    if (mode < 0) ROUNDING_ERROR("Decimal");
    mp_int c; mp_init(&c);
    int s = exactParts(res, &c);
    rescale(&c, s, digits, mode);
    return decimalFrom(c, digits);
}

// a block that runs with a setting of the task (precision or rounding), which is put back after
typedef struct SettingFrame {
    tlFrame frame;
    bool rounding; // else precision
    int old;
} SettingFrame;

static void settingRestore(tlTask* task, SettingFrame* frame) {
    if (frame->rounding) task->rounding = frame->old;
    else tlTaskSetPrecision(task, frame->old);
}

static tlHandle resumeSetting(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    settingRestore(task, (SettingFrame*)_frame);
    if (!value) return null; // an error or unwind passes on
    tlTaskPopFrame(task, _frame);
    return value;
}

// run block with the setting already changed; old is what to put back
static tlHandle settingRun(tlTask* task, tlHandle block, bool rounding, int old) {
    SettingFrame* frame = tlFrameAlloc(resumeSetting, sizeof(SettingFrame));
    frame->rounding = rounding;
    frame->old = old;
    tlTaskPushFrame(task, (tlFrame*)frame);
    tlHandle res = tlEval(task, tlCallFrom(block, null));
    if (!res) return null; // paused or threw: the frame puts the setting back
    tlTaskPopFrame(task, (tlFrame*)frame);
    settingRestore(task, frame);
    return res;
}

//. Decimal.precision(digits, [block]): the digits that results of `/`, `*`, `**`, sqrt, sin, ...
//. get at most (unless an operand has more); 6 by default
//. without arguments it gives the current precision; with digits and a block, the block runs with
//. that precision; with only digits it sets it for the rest of the task (returns the old one)
//. > Decimal.precision == 6
//. > Decimal.precision(2): 10.00 / 3 == 3.33
static tlHandle _Decimal_precision(tlTask* task, tlArgs* args) {
    int old = tlTaskPrecision(task);
    tlHandle n = tlArgsGet(args, 0);
    tlHandle block = tlArgsBlock(args);
    if (!n || tlNullIs(n)) return tlINT(old);
    if (!tlNumberIs(n)) TL_THROW("Decimal.precision(digits) needs a number, not: %s", tl_str(n));
    int p = tl_int(n);
    if (p < 0 || p > TL_MAX_PRECISION) TL_THROW("Decimal.precision(digits) needs 0 to %d digits", TL_MAX_PRECISION);
    tlTaskSetPrecision(task, p);
    if (!block) return tlINT(old);
    return settingRun(task, block, false, old);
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
static tlHandle _Decimal_rounding(tlTask* task, tlArgs* args) {
    int old = tlTaskRounding(task);
    tlHandle name = tlArgsGet(args, 0);
    tlHandle block = tlArgsBlock(args);
    if (!name || tlNullIs(name)) return tlSTR(ROUND_NAMES[old]);
    int mode = roundingFrom(name);
    if (mode < 0) TL_THROW("Decimal.rounding: mode must be \"half\", \"even\", \"floor\", \"ceil\" or \"trunc\", not: %s", tl_str(name));
    task->rounding = mode;
    if (!block) return tlSTR(ROUND_NAMES[old]);
    return settingRun(task, block, true, old);
}

// ** various conversions **
tlHandle tlPARSENUM(const char* s, int radix) {
    mp_int n;
    mp_init(&n);
    mp_read_radix(&n, s, radix);
    return tlNumberFrom(n);
}

tlHandle tlNUM(intptr_t l) {
    if (l >= TL_MIN_INT && l <= TL_MAX_INT) return tlINT(l);
    return tlNumNew(l);
}

int64_t tlNumberToInt64(tlHandle h) {
    if (tlIntIs(h)) return tlIntToInt(h);
    if (tlFloatIs(h)) return (int64_t)tlFloatAs(h)->value;
    if (tlNumIs(h)) return tlNumToInt(tlNumAs(h));
    if (tlDecimalIs(h)) return tlNumberToInt64(decimalTrunc(tlDecimalAs(h)));
    return INT64_MIN;
}

int tl_int(tlHandle h) {
    int64_t i;
    if (tlIntIs(h)) i = tlIntToInt(h);
    else if (tlFloatIs(h)) i = (int64_t)tlFloatAs(h)->value;
    else if (tlNumIs(h)) i = tlNumToInt(tlNumAs(h));
    else if (tlDecimalIs(h)) i = tlNumberToInt64(h);
    else { assert(false); return INT_MIN; }

    //if (!(i > INT_MIN && i < INT_MAX)) fatal("bad number: %s %lld", tl_str(h), i);
    if (i < INT_MIN) return INT_MIN;
    if (i > INT_MAX) return INT_MAX;
    return (int)i;
}

int tl_int_or(tlHandle h, int d) {
    int64_t i;
    if (tlIntIs(h)) i = tlIntToInt(h);
    else if (tlFloatIs(h)) i = (int64_t)tlFloatAs(h)->value;
    else if (tlNumIs(h)) i = tlNumToInt(tlNumAs(h));
    else if (tlDecimalIs(h)) i = tlNumberToInt64(h);
    else return d;

    //if (!(i > INT_MIN && i < INT_MAX)) fatal("bad number: %s %lld", tl_str(h), i);
    if (i < INT_MIN) return INT_MIN;
    if (i > INT_MAX) return INT_MAX;
    return (int)i;
}

double tl_double(tlHandle h) {
    if (tlNullIs(h)) return 0;
    if (tlFloatIs(h)) return tlFloatAs(h)->value;
    if (tlIntIs(h)) return tlIntToDouble(h);
    if (tlNumIs(h)) return tlNumToDouble(tlNumAs(h));
    if (tlDecimalIs(h)) return decimalToDouble(tlDecimalAs(h));
    assert(false);
    return NAN;
}

double tl_double_or(tlHandle h, double d) {
    if (tlFloatIs(h)) return tlFloatAs(h)->value;
    if (tlIntIs(h)) return tlIntToDouble(h);
    if (tlNumIs(h)) return tlNumToDouble(tlNumAs(h));
    if (tlDecimalIs(h)) return decimalToDouble(tlDecimalAs(h));
    return d;
}

//// math operators (as methods: `1.+(2)`; the operators themselves are in vm.c)

static tlHandle _number_add(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (tlIntIs(lhs) && tlIntIs(rhs)) return tlNUM(tlIntToInt(lhs) + tlIntToInt(rhs));
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    return tlNumberAdd(task, lhs, rhs, false);
}

static tlHandle _number_sub(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (tlIntIs(lhs) && tlIntIs(rhs)) return tlNUM(tlIntToInt(lhs) - tlIntToInt(rhs));
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    return tlNumberAdd(task, lhs, rhs, true);
}

static tlHandle _number_mul(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    return tlNumberMul(task, lhs, rhs);
}

static tlHandle _number_div(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    return tlNumberDiv(task, lhs, rhs);
}

static tlHandle _number_idiv(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    if (tl_double(rhs) == 0) TL_THROW("divide by zero");
    return tlResultFrom(tlNumberFloorDiv(lhs, rhs), tlNumberMod(lhs, rhs), null);
}

static tlHandle _number_fdiv(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    return tlFLOAT(tl_double(lhs) / tl_double(rhs));
}

static tlHandle _number_mod(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    if (tl_double(rhs) == 0) TL_THROW("modulo by zero");
    return tlNumberMod(lhs, rhs);
}

static tlHandle _number_pow(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args), rhs = tlArgsRhs(args);
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    return tlNumberPow(task, lhs, rhs);
}

// TODO shifting should work on arbitrary size number include tlNUM
static tlHandle _number_lshift(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsLhs(args);
    tlHandle r = tlArgsRhs(args);

    if (!tlNumberIs(l) || !tlNumberIs(r)) return tlUndef();

    int64_t lhs = tlNumberToInt64(l);
    int rhs = tl_int(r);
    if (rhs <= -64 || rhs >= 64) return tlZero;
    uint64_t res = rhs >= 0? lhs << rhs : lhs >> -rhs;
    return tlNUM((intptr_t)res);
}

static tlHandle _number_rshift(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsLhs(args);
    tlHandle r = tlArgsRhs(args);

    if (!tlNumberIs(l) || !tlNumberIs(r)) return tlUndef();

    int64_t lhs = tlNumberToInt64(l);
    int rhs = tl_int(r);
    if (rhs <= -64 || rhs >= 64) return tlZero;
    uint64_t res = rhs >= 0? lhs >> rhs : lhs << -rhs;
    return tlNUM((intptr_t)res);
}

static tlHandle _number_rrshift(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsLhs(args);
    tlHandle r = tlArgsRhs(args);

    if (!tlNumberIs(l) || !tlNumberIs(r)) return tlUndef();

    uint32_t lhs = tlNumberToInt64(l);
    int rhs = tl_int(r);
    if (rhs < -64 || rhs > 64) return tlZero;
    uint32_t res = rhs >= 0? lhs >> rhs : lhs << -rhs;
    return tlNUM((uint32_t)res);
}

static tlHandle number_cmp(tlHandle lhs, tlHandle rhs) {
    if (tlIntIs(lhs) && tlIntIs(rhs)) return intCmp(lhs, rhs);
    if (!tlNumberIs(lhs) || !tlNumberIs(rhs)) return tlUndef();
    return tlNumberCompare(lhs, rhs);
}

static tlHandle _number_lt(tlTask* task, tlArgs* args) {
    tlHandle res = number_cmp(tlArgsLhs(args), tlArgsRhs(args));
    if (res == tlSmaller) return tlTrue;
    if (res == tlEqual || res == tlLarger) return tlFalse;
    return res;
}

static tlHandle _number_lte(tlTask* task, tlArgs* args) {
    tlHandle res = number_cmp(tlArgsLhs(args), tlArgsRhs(args));
    if (res == tlSmaller || res == tlEqual) return tlTrue;
    if (res == tlLarger) return tlFalse;
    return res;
}

static tlHandle _number_gt(tlTask* task, tlArgs* args) {
    tlHandle res = number_cmp(tlArgsLhs(args), tlArgsRhs(args));
    if (res == tlSmaller || res == tlEqual) return tlFalse;
    if (res == tlLarger) return tlTrue;
    return res;
}

static tlHandle _number_gte(tlTask* task, tlArgs* args) {
    tlHandle res = number_cmp(tlArgsLhs(args), tlArgsRhs(args));
    if (res == tlSmaller) return tlFalse;
    if (res == tlEqual || res == tlLarger) return tlTrue;
    return res;
}

void number_init() {
    mp_init(&MIN_INT_BIGNUM);
    mp_init(&MAX_INT_BIGNUM);

    // mp_get_signed gives 62 or 31 bits, should work exactly ...
    mp_set_signed(&MIN_INT_BIGNUM, TL_MIN_INT);
    mp_set_signed(&MAX_INT_BIGNUM, TL_MAX_INT);

    assert(tl_int(tlINT(100)) == 100);
    assert(tl_int(tlINT(-100)) == -100);
    assert(tl_int(tlINT(123456)) == 123456);
    assert(tl_int(tlINT(-123456)) == -123456);
    assert(tlINT(0) == tlZero);
    assert(tlINT(1) == tlOne);
    assert(tlINT(2) == tlTwo);

    assert(tlINT(TL_MAX_INT) == tlIntMax);
    assert(tlINT(TL_MIN_INT) == tlIntMin);
    assert(tlIntToInt(tlIntMax) == TL_MAX_INT);
    assert(tlIntToInt(tlIntMin) == TL_MIN_INT);

    mp_int ZERO; mp_init(&ZERO); mp_set(&ZERO, 0);
    assert(mp_cmp(&MIN_INT_BIGNUM, &ZERO) == -1);
    mp_clear(&ZERO);

    mp_int test; mp_init(&test);
    mp_set_signed(&test, 1);
    assert(1 == mp_get_signed(&test));
    mp_set_signed(&test, -1);
    assert(-1 == mp_get_signed(&test));
    mp_set_signed(&test, -2000);
    assert(-2000 == mp_get_signed(&test));

    mp_set_signed(&test, TL_MAX_INT);
    assert(TL_MAX_INT == mp_get_signed(&test));

    mp_set_signed(&test, TL_MIN_INT);
    assert(TL_MIN_INT == mp_get_signed(&test));

    mp_set_double(&test, 0.1);
    assert(0 == mp_get_signed(&test));
    mp_set_double(&test, -0.1);
    assert(0 == mp_get_signed(&test));

    mp_set_double(&test, 1.1);
    assert(1 == mp_get_signed(&test));
    mp_set_double(&test, -1.1);
    assert(-1 == mp_get_signed(&test));

    mp_set_double(&test, 1.9);
    assert(2 == mp_get_signed(&test));
    mp_set_double(&test, 5);
    assert(5 == mp_get_signed(&test));

    mp_set_double(&test, 5000000.752341);
    assert(5000001 == mp_get_signed(&test));
    mp_set_double(&test, -5000000.752341);
    assert(-5000001 == mp_get_signed(&test));

    mp_set_double(&test, 1e100);
    assert(mp_cmp(&MAX_INT_BIGNUM, &test) == -1);
    // TODO assert ("%.0f", 1e100) == mp_to_char(test);

    mp_clear(&test);

    _tlIntKind.klass = tlClassObjectFrom(
        "hash", _int_hash,
        "bytes", _int_bytes,
        "abs", _int_abs,
        "toChar", _int_toChar,
        "toString", _int_toString,
        "floor", _int_self,
        "round", _number_round,
        "ceil", _int_self,
        "trunc", _int_self,
        "precision", _number_precision,
        "times", null,
        "to", null,

        "+", _number_add,
        "-", _number_sub,
        "*", _number_mul,
        "/", _number_div,
        "//", _number_idiv,
        "/.", _number_fdiv,
        "%", _number_mod,
        "**", _number_pow,

        "<<", _number_lshift,
        ">>", _number_rshift,
        ">>>", _number_rrshift,

        "<", _number_lt,
        "<=", _number_lte,
        ">", _number_gt,
        ">=", _number_gte,
        null
    );
    tlObject* intStatic = tlClassObjectFrom(
            "_methods", null,
            null
    );
    tlObjectSet_(intStatic, s__methods, _tlIntKind.klass);
    tl_register_global("Int", intStatic);
    INIT_KIND(tlIntKind);

    _tlFloatKind.klass = tlClassObjectFrom(
        "hash", _float_hash,
        "bytes", _float_bytes,
        "abs", _float_abs,
        "floor", _float_floor,
        "round", _number_round,
        "ceil", _float_ceil,
        "trunc", _float_trunc,
        "precision", _number_precision,
        "toString", _float_toString,

        "+", _number_add,
        "-", _number_sub,
        "*", _number_mul,
        "/", _number_div,
        "//", _number_idiv,
        "/.", _number_fdiv,
        "%", _number_mod,
        "**", _number_pow,

        "<<", _number_lshift,
        ">>", _number_rshift,
        ">>>", _number_rrshift,

        "<", _number_lt,
        "<=", _number_lte,
        ">", _number_gt,
        ">=", _number_gte,
        null
    );

    _tlNumKind.klass = tlClassObjectFrom(
        "toString", _num_toString,
        "abs", _num_abs,
        "bytes", _num_bytes,
        "floor", _int_self,
        "round", _number_round,
        "ceil", _int_self,
        "trunc", _int_self,
        "precision", _number_precision,

        "+", _number_add,
        "-", _number_sub,
        "*", _number_mul,
        "/", _number_div,
        "//", _number_idiv,
        "/.", _number_fdiv,
        "%", _number_mod,
        "**", _number_pow,


        "<<", _number_lshift,
        ">>", _number_rshift,
        ">>>", _number_rrshift,

        "<", _number_lt,
        "<=", _number_lte,
        ">", _number_gt,
        ">=", _number_gte,
        null
    );
    tlObject* nconstructor = tlClassObjectFrom(
        "fromBytes", _Num_fromBytes,
        "_methods", null,
        null
    );
    tlObjectSet_(nconstructor, s__methods, _tlNumKind.klass);
    tl_register_global("Num", nconstructor);

    tlObject* fconstructor = tlClassObjectFrom(
        "call", _Float,
        "_methods", null,
        null
    );
    tlObjectSet_(fconstructor, s__methods, _tlFloatKind.klass);
    tl_register_global("Float", fconstructor);

    _tlDecimalKind.klass = tlClassObjectFrom(
        "hash", _decimal_hash,
        "toString", _decimal_toString,
        "abs", _decimal_abs,
        "floor", _decimal_floor,
        "round", _number_round,
        "ceil", _decimal_ceil,
        "trunc", _decimal_trunc,
        "precision", _number_precision,

        "+", _number_add,
        "-", _number_sub,
        "*", _number_mul,
        "/", _number_div,
        "//", _number_idiv,
        "/.", _number_fdiv,
        "%", _number_mod,
        "**", _number_pow,

        "<<", _number_lshift,
        ">>", _number_rshift,
        ">>>", _number_rrshift,

        "<", _number_lt,
        "<=", _number_lte,
        ">", _number_gt,
        ">=", _number_gte,
        null
    );
    tlObject* dconstructor = tlClassObjectFrom(
        "call", _Decimal,
        "precision", _Decimal_precision,
        "rounding", _Decimal_rounding,
        "_methods", null,
        null
    );
    tlObjectSet_(dconstructor, s__methods, _tlDecimalKind.klass);
    tl_register_global("Decimal", dconstructor);


    INIT_KIND(tlFloatKind);
    INIT_KIND(tlNumKind);
    INIT_KIND(tlDecimalKind);
}

