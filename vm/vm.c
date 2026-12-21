// author: Onne Gorter, license: MIT (see license.txt)

// the vm itself, this is the library starting point

#include "../llib/lqueue.h"
#include "../llib/lhashmap.h"

#include "platform.h"
#include "vm.h"

#include "../llib/lqueue.c"
#include "../llib/lhashmap.c"

#include "../boot/init.tlb.h"
#include "../boot/compiler.tlb.h"

#include "buffer.h"
#include "value.h"
#include "number.h"
#include "string.h"
#include "bin.h"
#include "mutablebytes.h"
#include "sym.h"
#include "list.h"
#include "keyset.h"
#include "object.h"
#include "map.h"
#include "set.h"
#include "mutableset.h"
#include "graphics.h"

// evaluator internals
#include "frame.h"
#include "error.h"
#include "args.h"
#include "native.h"
#include "worker.h"
#include "task.h"
#include "lock.h"
#include "mutable.h"
#include "eval.h"
#include "bcode.h"
#include "env.h"
#include "debugger.h"
#include "var.h"
#include "array.h"
#include "hashmap.h"
#include "journal.h"
#include "trace.h"
#include "controlflow.h"

// extras
#include "queue.h"
#include "evio.h"
#include "time.h"
#include "regex.h"
#include "serialize.h"
#include "idset.h"
#include "weakmap.h"

void tlDumpTaskTrace();

static bool didbacktrace = false;

__attribute__((__noreturn__)) void tlabort() {
    if (didbacktrace) abort();
    didbacktrace = true;

    void *bt[128];
    char **strings;

    int size = backtrace(bt, 128);
    strings = backtrace_symbols(bt, size);

    fprintf(stderr, "\nfatal error; backtrace:\n");
    for (int i = 0; i < size; i++) {
        fprintf(stderr, "%s\n", strings[i]);
    }
    fflush(stderr);

    tlDumpTaskTrace();

    abort();
}

static bool didabort = false;
void tlbacktrace_fatal(int x) {
    if (didabort) return;
    didabort = true;
    tlabort();
}

tlHandle _dlopen(tlTask* task, tlArgs* args);

// return a hash
// values that compare by identity (all mutable values, functions, tasks, ...) hash by identity too
// (the gc does not move objects, so an address is stable)
uint32_t tlHandleHash(tlHandle v, tlHandle* unhashable) {
    tlKind* kind = tl_kind(v);
    if (!kind->hash) {
        if (!kind->equals) {
            uintptr_t p = (uintptr_t)v;
            uint32_t hash = murmurhash2a(&p, sizeof(p));
            return hash | !hash;
        }
        if (unhashable) *unhashable = v;
        if (!unhashable) warning("no hash for kind: %s", kind->name);
        return 0;
    }
    return kind->hash(v, unhashable);
}
bool tlHandleHashable(tlHandle v) {
    tlKind* kind = tl_kind(v);
    // only values that hold other values can hold an object that is not fully constructed
    if (kind != tlListKind && kind != tlObjectKind && kind != tlMapKind && kind != tlSetKind &&
            kind != tlUserObjectKind) {
        return kind->hash || !kind->equals;
    }
    tlHandle unhashable = null;
    tlHandleHash(v, &unhashable);
    return !unhashable;
}
// return true if equal, false otherwise
bool tlHandleEquals(tlHandle left, tlHandle right) {
    if (left == right) return true;
    tlKind* kleft = tl_kind(left);
    tlKind* kright = tl_kind(right);
    if (kleft != kright) {
        if (tlNumberIs(left) && tlNumberIs(right)) {
            return tlNumberCompare(left, right) == tlEqual;
        }
        if (kleft == tlIntKind && kright == tlFloatKind) return tlFloatKind->equals(left, right);
        if (kleft == tlFloatKind && kright == tlIntKind) return tlFloatKind->equals(left, right);
        if (kleft == tlSymKind && kright == tlStringKind) return tlSymKind->equals(left, right);
        if (kleft == tlStringKind && kright == tlSymKind) return tlSymKind->equals(left, right);
        return false;
    }
    if (!kleft->equals) return false;
    return kleft->equals(left, right);
}
// return left - right
tlHandle tlCOMPARE(intptr_t i) {
    if (i < 0) return tlSmaller;
    if (i > 0) return tlLarger;
    return tlEqual;
}
// TODO this makes absolute ordering depending on runtime pointers ...
tlHandle tlHandleCompare(tlHandle left, tlHandle right) {
    if (tlUndefinedIs(left)) return left;
    if (tlUndefinedIs(right)) return right;

    if (left == right) return tlEqual;
    tlKind* kleft = tl_kind(left);
    tlKind* kright = tl_kind(right);
    if (kleft != kright) {
        if (tlNumberIs(left) && tlNumberIs(right)) {
            return tlNumberCompare(left, right);
        }
        if (kleft == tlIntKind && kright == tlFloatKind) return tlFloatKind->cmp(left, right);
        if (kleft == tlFloatKind && kright == tlIntKind) return tlFloatKind->cmp(left, right);

        if (kleft == tlIntKind && kright == tlNumKind) return tlNumKind->cmp(left, right);
        if (kleft == tlNumKind && kright == tlIntKind) return tlNumKind->cmp(left, right);
        if (kleft == tlFloatKind && kright == tlNumKind) return tlNumKind->cmp(left, right);
        if (kleft == tlNumKind && kright == tlFloatKind) return tlNumKind->cmp(left, right);

        if (kleft == tlSymKind && kright == tlStringKind) return tlSymKind->cmp(left, right);
        if (kleft == tlStringKind && kright == tlSymKind) return tlSymKind->cmp(left, right);
        return null;
        // TODO maybe return undefined because compare cannot be done here?
        // but actually, we need to let the interpreter execute user level code here
        // return tlCOMPARE((intptr_t)kleft - (intptr_t)kright);
    }
    if (!kleft->cmp) return tlCOMPARE((intptr_t)left - (intptr_t)right);
    tlHandle res = kleft->cmp(left, right);
    assert(res == tlSmaller || res == tlEqual || res == tlLarger || res == null);
    return res;
}

static tlHandle _out(tlTask* task, tlArgs* args) {
    trace("out(%d)", tlArgsSize(args));
    for (int i = 0; i < 1000; i++) {
        tlHandle v = tlArgsGet(args, i);
        if (!v) break;
        printf("%s", tlStringData(tltoString(v)));
    }
    fflush(stdout);
    return tlNull;
}

static tlHandle _type(tlTask* task, tlArgs* args) {
    tlHandle c = tlArgsGet(args, 0);
    if (tlUserObjectIs(c)) return tlUserClassFor(c);
    tlKind* kind = tl_kind(c);
    if (kind->cls) return kind->cls;
    if (kind->klass) return kind->klass; // TOOD for now only
    return tlNull;
}

//. bool(v, t=true, f=false): return #t unless v is null or false or undefined
static tlHandle _bool(tlTask* task, tlArgs* args) {
    tlHandle c = tlArgsGet(args, 0);
    if (tl_bool(c)) {
        tlHandle res = tlArgsGet(args, 1);
        return res? res : tlTrue;
    }
    tlHandle res = tlArgsGet(args, 2);
    return res? res : tlFalse;
}

static tlHandle _not(tlTask* task, tlArgs* args) {
    trace("!%s", tl_str(tlArgsGet(args, 0)));
    return tlBOOL(!tl_bool(tlArgsGet(args, 0)));
}
static tlHandle _eq(tlTask* task, tlArgs* args) {
    trace("%p == %p", tlArgsGet(args, 0), tlArgsGet(args, 1));
    return tlBOOL(tlHandleEquals(tlArgsGet(args, 0), tlArgsGet(args, 1)));
}
static tlHandle _neq(tlTask* task, tlArgs* args) {
    trace("%p != %p", tlArgsGet(args, 0), tlArgsGet(args, 1));
    return tlBOOL(!tlHandleEquals(tlArgsGet(args, 0), tlArgsGet(args, 1)));
}
//. compare: compare two values, and always return a ordering, order will be runtime dependent sometimes
static tlHandle _compare(tlTask* task, tlArgs* args) {
    tlHandle left = tlArgsGet(args, 0); tlHandle right = tlArgsGet(args, 1);
    tlHandle cmp = tlHandleCompare(left, right);
    if (!cmp || tlUndefinedIs(cmp)) {
        tlKind* lk = tl_kind(left);
        tlKind* rk = tl_kind(right);
        if (lk->index != rk->index) return tlCOMPARE(rk->index - lk->index); // inverse ...
        int r = strcmp(lk->name, rk->name);
        if (r) return tlCOMPARE(r);

        // ultimate fallback, will depend on runtime pointers, cannot be equals
        if (tl_kind(left) < tl_kind(right)) return tlSmaller;
        return tlLarger;
    }
    assert(cmp == tlSmaller || cmp == tlEqual || cmp == tlLarger);
    return cmp;
}
// `<` and friends need two values that compare: an undefined, or values of kinds that do not
// compare (1 < "a"), throw instead of giving an answer an `if` would quietly take as false
static tlHandle compareOrThrow(tlTask* task, const char* op, tlHandle left, tlHandle right) {
    if (tlUndefinedIs(left) || tlUndefinedIs(right)) {
        char _s[256];
        snprintf(_s, sizeof(_s), "cannot compare %s %s %s", tl_preview(left), op, tl_preview(right));
        tlUndefinedErrorThrowFrom(task, tlStringFromCopy(_s, 0), tlUndefinedIs(left)? left : right);
        return null;
    }
    tlHandle res = tlHandleCompare(left, right);
    if (!res || tlUndefinedIs(res)) {
        TL_THROW_NORETURN("cannot compare %s %s %s", tl_preview(left), op, tl_preview(right));
        return null;
    }
    return res;
}
static tlHandle _lt(tlTask* task, tlArgs* args) {
    tlHandle left = tlArgsGet(args, 0); tlHandle right = tlArgsGet(args, 1);
    trace("%s < %s", tl_str(left), tl_str(right));
    tlHandle res = compareOrThrow(task, "<", left, right);
    if (!res) return null;
    assert(res == tlSmaller || res == tlEqual || res == tlLarger);
    return tlBOOL(res == tlSmaller);
}
static tlHandle _lte(tlTask* task, tlArgs* args) {
    tlHandle left = tlArgsGet(args, 0); tlHandle right = tlArgsGet(args, 1);
    trace("%s <= %s", tl_str(left), tl_str(right));
    tlHandle res = compareOrThrow(task, "<=", left, right);
    if (!res) return null;
    assert(res == tlSmaller || res == tlEqual || res == tlLarger);
    return tlBOOL(res != tlLarger);
}
static tlHandle _gt(tlTask* task, tlArgs* args) {
    tlHandle left = tlArgsGet(args, 0); tlHandle right = tlArgsGet(args, 1);
    trace("%s > %s", tl_str(left), tl_str(right));
    tlHandle res = compareOrThrow(task, ">", left, right);
    if (!res) return null;
    assert(res == tlSmaller || res == tlEqual || res == tlLarger);
    return tlBOOL(res == tlLarger);
}
static tlHandle _gte(tlTask* task, tlArgs* args) {
    tlHandle left = tlArgsGet(args, 0); tlHandle right = tlArgsGet(args, 1);
    trace("%s >= %s", tl_str(left), tl_str(right));
    tlHandle res = compareOrThrow(task, ">=", left, right);
    if (!res) return null;
    assert(res == tlSmaller || res == tlEqual || res == tlLarger);
    return tlBOOL(res != tlSmaller);
}

// operators pass an undefined on (the left one when both are): it stays a value that is not there,
// and only throws, with where it came from, when something needs it; see error.c
#define UNDEF_PASS(l, r) do { if (tlUndefinedIs(l)) return l; if (tlUndefinedIs(r)) return r; } while (0)

// binary operators
static tlHandle _bnot(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (tlUndefinedIs(v)) return v;
    if (tlNumberIs(v)) {
        uint32_t vs = (uint32_t)tlNumberToInt64(v);
        uint32_t res = ~vs;
        return tlNUM((intptr_t)res);
    }
    TL_THROW("'~' is not an operator for: %s", tl_preview(v));
}
// both a Set or MutableSet, for the set operators | & -
static bool bothSets(tlHandle l, tlHandle r) {
    return (tlSetIs(l) || tlMutableSetIs(l)) && (tlSetIs(r) || tlMutableSetIs(r));
}
static tlHandle _band(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) {
        uint32_t lhs = (uint32_t)tlNumberToInt64(l);
        uint32_t rhs = (uint32_t)tlNumberToInt64(r);
        uint32_t res = lhs & rhs;
        return tlNUM((intptr_t)res);
    }
    if (bothSets(l, r)) return tlSetOperation(task, '&', l, r);
    TL_THROW("'&' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _bor(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) {
        uint32_t lhs = (uint32_t)tlNumberToInt64(l);
        uint32_t rhs = (uint32_t)tlNumberToInt64(r);
        uint32_t res = lhs | rhs;
        return tlNUM((intptr_t)res);
    }
    if (bothSets(l, r)) return tlSetOperation(task, '|', l, r);
    TL_THROW("'|' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _bxor(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) {
        uint32_t lhs = (uint32_t)tlNumberToInt64(l);
        uint32_t rhs = (uint32_t)tlNumberToInt64(r);
        uint32_t res = lhs ^ rhs;
        return tlNUM((intptr_t)res);
    }
    TL_THROW("'^' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
// TODO shifting should work on arbitrary size number include tlNUM
static tlHandle _blshift(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) {
        int64_t lhs = tlNumberToInt64(l);
        int rhs = tl_int(r);
        if (rhs <= -64 || rhs >= 64) return tlZero;
        uint64_t res = rhs >= 0? lhs << rhs : lhs >> -rhs;
        return tlNUM((intptr_t)res);
    }
    TL_THROW("'<<' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _brshift(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) {
        int64_t lhs = tlNumberToInt64(l);
        int rhs = tl_int(r);
        if (rhs <= -64 || rhs >= 64) return tlZero;
        uint64_t res = rhs >= 0? lhs >> rhs : lhs << -rhs;
        return tlNUM((intptr_t)res);
    }
    TL_THROW("'>>' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _brrshift(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) {
        uint32_t lhs = tlNumberToInt64(l);
        int rhs = tl_int(r);
        if (rhs < -64 || rhs > 64) return tlZero;
        uint32_t res = rhs >= 0? lhs >> rhs : lhs << -rhs;
        return tlNUM((uint32_t)res);
    }
    TL_THROW("'>>>' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}

// int/float/bigint
static tlHandle _neg(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (tlUndefinedIs(v)) return v;
    if (tlNumberIs(v)) return tlNumberNeg(v); // -TL_MIN_INT does not fit an Int
    TL_THROW("'-' is not an operator for: %s", tl_preview(v));
}
tlHandle _String_text(tlTask* task, tlArgs* args); // in string.c

static tlHandle _add(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    // a String and anything else, null and undefined too: the other as toString gives it, "$l$r"
    if (tlStringIs(l) && tlStringIs(r)) return tlStringCat(tlStringAs(l), tlStringAs(r));
    if (tlStringIs(l) || tlStringIs(r)) return _String_text(task, args);
    UNDEF_PASS(l, r);
    // null and undefined are no value: with anything but a String, they throw
    if (tlIntIs(l) && tlIntIs(r)) return tlNUM(tlIntToInt(l) + tlIntToInt(r));
    if (tlNumberIs(l) && tlNumberIs(r)) return tlNumberAdd(task, l, r, false);
    if (tlBinIs(l) && tlBinIs(r)) return tlBinCat(tlBinAs(l), tlBinAs(r));
    {
        // Bytes or MutableBytes on both sides: their bytes together, as Bytes
        const uint8_t *ld, *rd; int llen, rlen;
        if (tlBytesData(l, &ld, &llen) && tlBytesData(r, &rd, &rlen)) {
            char* data = malloc_atomic(llen + rlen + 1);
            memcpy(data, ld, llen); memcpy(data + llen, rd, rlen); data[llen + rlen] = 0;
            return tlBinFromTake(data, llen + rlen);
        }
    }

    {
        tlList* ll = tlListCast(l);
        if (!ll && tlArgsIs(l)) ll = tlArgsList(tlArgsAs(l));
        tlList* rl = tlListCast(r);
        if (!rl && tlArgsIs(r)) rl = tlArgsList(tlArgsAs(r));
        if (ll && rl) return tlListCat(ll, rl);
    }
    TL_THROW("'+' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _sub(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlIntIs(l) && tlIntIs(r)) return tlNUM(tlIntToInt(l) - tlIntToInt(r));
    if (tlNumberIs(l) && tlNumberIs(r)) return tlNumberAdd(task, l, r, true);
    if (bothSets(l, r)) return tlSetOperation(task, '-', l, r);
    TL_THROW("'-' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _mul(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlIntIs(l) && tlIntIs(r)) {
        // TODO figure out better limits, or let tlNum be smarter when to return small int
        if (tl_int(l) > -32000 && tl_int(l) < 32000 && tl_int(r) > -32000 && tl_int(r) < 32000) {
            return tlNUM(tl_int(l) * tl_int(r));
        }
    }
    if (tlNumberIs(l) && tlNumberIs(r)) return tlNumberMul(task, l, r);
    TL_THROW("'*' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
//. div(l, r): `l / r`, the quotient and the leftover `l - q * r` as a second result
//. the quotient keeps the digits of the most precise of l and r, and is exact up to the task's
//. precision (Decimal.precision, 6 by default), beyond that rounded (Decimal.rounding, half away
//. from zero by default); a Float on either side gives a Float (and no leftover)
//. > 1 / 4 == 0.25
//. > 1 / 3 == 0.333333
//. > share, left = 10.00 / 3   # with Decimal.precision(2): 3.33 and 0.01
static tlHandle _div(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) return tlNumberDiv(task, l, r);
    TL_THROW("'/' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _idiv(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (!tlNumberIs(l) || !tlNumberIs(r)) TL_THROW("'//' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
    if (tl_double(r) == 0) TL_THROW("divide by zero");
    // floored, see there; the modulo is a second result: `q, m = a // b`
    return tlResultFrom(tlNumberFloorDiv(l, r), tlNumberMod(l, r), null);
}
static tlHandle _fdiv(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) return tlFLOAT(tl_double(l) / tl_double(r));
    TL_THROW("'/.' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _mod(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (!tlNumberIs(l) || !tlNumberIs(r)) TL_THROW("'%%' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
    if (tl_double(r) == 0) TL_THROW("modulo by zero");
    return tlNumberMod(l, r); // floored, see there
}
static tlHandle _pow(tlTask* task, tlArgs* args) {
    tlHandle l = tlArgsGet(args, 0); tlHandle r = tlArgsGet(args, 1);
    UNDEF_PASS(l, r);
    if (tlNumberIs(l) && tlNumberIs(r)) return tlNumberPow(task, l, r);
    TL_THROW("'**' is not an operator for: %s and %s", tl_preview(l), tl_preview(r));
}
static tlHandle _sqrt(tlTask* task, tlArgs* args) {
    tlHandle a = tlArgsGet(args, 0);
    if (tlNumberIs(a)) return tlNumberSqrt(task, a);
    TL_THROW("sqrt needs a number, not: %s", tl_preview(a));
}

// a whole number for gcd and lcm: an integer, or a float without a fraction; else null
static tlHandle wholeNumber(tlHandle v) {
    if (tlIntIs(v) || tlNumIs(v)) return v;
    if (tlFloatIs(v)) {
        double d = tl_double(v);
        if (isfinite(d) && d == floor(d)) return tlNumberFromDouble(d);
    }
    if (tlDecimalIs(v) && tlNumberCompare(v, tlNumberFloorDiv(v, tlOne)) == tlEqual) return tlNumberFloorDiv(v, tlOne);
    return null;
}

//. gcd(numbers*): the greatest common divisor of whole numbers, never negative
//. gcd(0, n) is n (also negative n made positive), and gcd() is 0; works on numbers of any size
//. > gcd(12, 18) == 6
//. > gcd(12, 18, 8) == 2
static tlHandle _gcd(tlTask* task, tlArgs* args) {
    tlHandle res = tlZero;
    for (int i = 0; i < tlArgsSize(args); i++) {
        tlHandle n = wholeNumber(tlArgsGet(args, i));
        if (!n) TL_THROW("gcd expects whole numbers, not: %s", tl_str(tlArgsGet(args, i)));
        res = tlNumberGcd(res, n);
    }
    return res;
}

//. lcm(numbers*): the least common multiple of whole numbers, never negative
//. lcm with a 0 is 0, and lcm() is 1; works on numbers of any size
//. > lcm(4, 6) == 12
//. > lcm(4, 6, 10) == 60
static tlHandle _lcm(tlTask* task, tlArgs* args) {
    tlHandle res = tlOne;
    for (int i = 0; i < tlArgsSize(args); i++) {
        tlHandle n = wholeNumber(tlArgsGet(args, i));
        if (!n) TL_THROW("lcm expects whole numbers, not: %s", tl_str(tlArgsGet(args, i)));
        res = tlNumberLcm(res, n);
    }
    return res;
}

// the state of random numbers (xorshift64*); recorded in journals like a mutable value, so undoing
// a journal also draws the same random numbers again
static struct { uint64_t s; intptr_t epoch; } rng = { 88172645463325252ULL, 0 };

static void rngSeed(uint64_t seed) {
    rng.s = seed? seed : 88172645463325252ULL;
}

static void rngRestore(tlJournalEntry* entry) {
    rng.s = (uint64_t)entry->a;
    rng.epoch = entry->epoch;
}

static uint64_t rngNext(tlTask* task) {
    // read-only: draw from a copy, the state the script draws from stays as it is
    if (tlJournalReadOnly(task)) {
        uint64_t s = rng.s;
        s ^= s >> 12; s ^= s << 25; s ^= s >> 27;
        return s * 2685821657736338717ULL;
    }
    intptr_t epoch = rng.epoch;
    tlJournal* journal = tlJournalFor(task, &rng.epoch);
    if (journal) tlJournalAdd(journal, rngRestore, null, epoch, null, (intptr_t)rng.s, 0);
    if (task && task->journal) task->journal->random += 1;
    rng.s ^= rng.s >> 12;
    rng.s ^= rng.s << 25;
    rng.s ^= rng.s >> 27;
    return rng.s * 2685821657736338717ULL;
}

int tlRngRange(tlTask* task, int upto) {
    if (upto <= 0) return 0;
    uint64_t bound = (uint64_t)upto;
    uint64_t threshold = (-bound) % bound;
    for (;;) {
        uint64_t r = rngNext(task);
        if (r >= threshold) return (int)(r % bound);
    }
}

typedef struct {
    tlFrame frame;
    tlHandle offset;
} randomPauseFrame;

static tlHandle resumeRandomPause(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    if (!value) return null;
    randomPauseFrame* rf = (randomPauseFrame*)_frame;
    tlHandle offset = rf->offset;
    tlTaskPopFrame(task, _frame);
    if (offset && offset != tlZero) return tlNumberAdd(task, offset, value, false);
    return value;
}

static tlHandle randomFloat(tlTask* task, double lo, double hi) {
    if (!isfinite(lo) || !isfinite(hi)) TL_THROW("random: expected finite numbers");
    if (lo > hi) TL_THROW("random: min must be <= max");
    if (lo == hi) return tlFLOAT(lo);
    double u = (double)(rngNext(task) >> 11) * (1.0 / 9007199254740992.0);
    double diff = hi - lo;
    double r = isfinite(diff)? lo + u * diff : lo * (1.0 - u) + hi * u;
    if (r >= hi) {
        r = nextafter(hi, lo);
        if (r < lo) r = lo;
    }
    return tlFLOAT(r);
}

static bool isIntLike(tlHandle v) {
    return tlIntIs(v) || tlNumIs(v);
}

//. random(): a Decimal from 0 up to 1 (not 1), at Decimal.precision digits
//. random(n): a number from 0 up to n (not n); Int for Int, Decimal for Decimal, Float for Float
//. random(a, b): a number between a and b; inclusive Int for Ints, else [a, b) Decimal or Float
static tlHandle _random(tlTask* task, tlArgs* args) {
    int n = tlArgsSize(args);
    if (n == 0) {
        return tlNumberRandomDecimal(task, tlZero, tlINT(1), rngNext);
    }
    if (n == 1) {
        tlHandle v = tlArgsGet(args, 0);
        if (!tlNumberIs(v)) TL_THROW("random: expected a number");
        if (tlFloatIs(v)) {
            double hi = tl_double(v);
            if (!isfinite(hi)) TL_THROW("random: expected a finite number");
            if (hi < 0.0) TL_THROW("random: min must be <= max");
            return randomFloat(task, 0.0, hi);
        }
        if (isIntLike(v)) {
            int pauseUpto = 0;
            tlHandle res = tlNumberRandomInt(task, tlZero, v, false, rngNext,
                tlSchedulerShouldPauseRandom(task)? &pauseUpto : null);
            if (!res && pauseUpto > 0) {
                randomPauseFrame* rf = (randomPauseFrame*)tlFrameAlloc(resumeRandomPause, sizeof(randomPauseFrame));
                rf->offset = null;
                tlTaskPushFrame(task, (tlFrame*)rf);
                tlSchedulerPauseRandom(task, pauseUpto);
                return null;
            }
            return res;
        }
        return tlNumberRandomDecimal(task, tlZero, v, rngNext);
    }
    if (n == 2) {
        tlHandle a = tlArgsGet(args, 0);
        tlHandle b = tlArgsGet(args, 1);
        if (!tlNumberIs(a) || !tlNumberIs(b)) TL_THROW("random: expected numbers");
        if (tlFloatIs(a) || tlFloatIs(b)) {
            return randomFloat(task, tl_double(a), tl_double(b));
        }
        if (isIntLike(a) && isIntLike(b)) {
            int pauseUpto = 0;
            tlHandle res = tlNumberRandomInt(task, a, b, true, rngNext,
                tlSchedulerShouldPauseRandom(task)? &pauseUpto : null);
            if (!res && pauseUpto > 0) {
                randomPauseFrame* rf = (randomPauseFrame*)tlFrameAlloc(resumeRandomPause, sizeof(randomPauseFrame));
                rf->offset = a;
                tlTaskPushFrame(task, (tlFrame*)rf);
                tlSchedulerPauseRandom(task, pauseUpto);
                return null;
            }
            return res;
        }
        return tlNumberRandomDecimal(task, a, b, rngNext);
    }
    TL_THROW("random: expected 0, 1 or 2 arguments");
}

//. _random_seed(n?): start random numbers from seed n, or from the time if no n is given
static tlHandle _random_seed(tlTask* task, tlArgs* args) {
    tlHandle n = tlArgsGet(args, 0);
    if (n && tlIntIs(n)) {
        rngSeed((uint64_t)tl_int(n));
    } else {
        struct timeval tv;
        gettimeofday(&tv, null);
        rngSeed(((uint64_t)tv.tv_sec << 20) ^ (uint64_t)tv.tv_usec ^ ((uint64_t)getpid() << 40));
    }
    return tlNull;
}
static tlHandle _sin(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("sin needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, sin(tl_double(v)));
}
static tlHandle _cos(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("cos needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, cos(tl_double(v)));
}
static tlHandle _tan(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("tan needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, tan(tl_double(v)));
}
static tlHandle _asin(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("asin needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, asin(tl_double(v)));
}
static tlHandle _acos(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("acos needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, acos(tl_double(v)));
}
static tlHandle _atan(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("atan needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, atan(tl_double(v)));
}
static tlHandle _atan2(tlTask* task, tlArgs* args) {
    tlHandle va = tlArgsGet(args, 0), vb = tlArgsGet(args, 1);
    if (!tlNumberIs(va) || !tlNumberIs(vb)) TL_THROW("atan2 needs two numbers, not: %s and %s", tl_preview(va), tl_preview(vb));
    double res = atan2(tl_double(va), tl_double(vb));
    return tlNumberFromMath(task, tlFloatIs(vb)? vb : va, res);
}
static tlHandle _sinh(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("sinh needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, sinh(tl_double(v)));
}
static tlHandle _cosh(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("cosh needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, cosh(tl_double(v)));
}
static tlHandle _tanh(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!tlNumberIs(v)) TL_THROW("tanh needs a number, not: %s", tl_preview(v));
    return tlNumberFromMath(task, v, tanh(tl_double(v)));
}

// TODO remove and use tlNUMBER or such instead?
static tlHandle _int_parse(tlTask* task, tlArgs* args) {
    tlString* str = tlStringCast(tlArgsGet(args, 0));
    if (!str) TL_THROW("expect a String");
    int base = tl_int_or(tlArgsGet(args, 1), 10);
    if (base < 2 || base > 36) TL_THROW("invalid base");
    const char* begin = tlStringData(str);
    char* end;
    long long res = strtol(begin, &end, base);
    if (end == begin) return tlNull;
    return tlNUM(res);
}

static tlHandle _base64encode(tlTask* task, tlArgs* args) {
    static const char* b64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    //static const char* u64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

    tlString* str = tlStringCast(tlArgsGet(args, 0));
    const uint8_t* data; int len;
    if (str) {
        data = (const uint8_t*)tlStringData(str); len = tlStringSize(str);
    } else if (!tlBytesData(tlArgsGet(args, 0), &data, &len)) {
        TL_THROW("expected a String or Bytes");
    }

    int pad = len % 3;
    uint8_t* out = malloc_atomic(((len + 2) / 3) * 4 + 1);

    int i = 0;
    int j = 0;
    for (; i < len - pad; i += 3, j += 4) {
        uint32_t n = 0;
        n |= data[i + 0] << 16;
        n |= data[i + 1] <<  8;
        n |= data[i + 2] <<  0;

        out[j + 0] = b64[(n >> 18) & 0x3F];
        out[j + 1] = b64[(n >> 12) & 0x3F];
        out[j + 2] = b64[(n >>  6) & 0x3F];
        out[j + 3] = b64[(n >>  0) & 0x3F];
    }

    for (; i < len; i += 3, j += 4) {
        uint32_t n = 0;
        n |= i + 0 < len? data[i + 0] << 16 : 0;
        n |= i + 1 < len? data[i + 1] <<  8 : 0;
        n |= i + 2 < len? data[i + 2] <<  0 : 0;

        out[j + 0] = i + 0 < len? b64[(n >> 18) & 0x3F] : '=';
        out[j + 1] = i + 0 < len? b64[(n >> 12) & 0x3F] : '=';
        out[j + 2] = i + 1 < len? b64[(n >>  6) & 0x3F] : '=';
        out[j + 3] = i + 2 < len? b64[(n >>  0) & 0x3F] : '=';
    }
    out[j] = 0;
    return tlStringFromTake((char*)out, j);
}

static tlHandle _base64decode(tlTask* task, tlArgs* args) {

    static const unsigned char lookup[256] = {
    //  .0  .1  .2  .3   .4  .5  .6  .7    .8  .9  .A  .B   .C  .D  .E  .F
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // 0.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // 1.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 62,  64, 62,128, 63, // 2. 2D = - = 62
        52, 53, 54, 55,  56, 57, 58, 59,   60, 61, 64, 64,  64,128, 64, 64, // 3.
        64,  0,  1,  2,   3,  4,  5,  6,    7,  8,  9, 10,  11, 12, 13, 14, // 4.
        15, 16, 17, 18,  19, 20, 21, 22,   23, 24, 25, 64,  64, 64, 64, 63, // 5. 5F = _ = 63
        64, 26, 27, 28,  29, 30, 31, 32,   33, 34, 35, 36,  37, 38, 39, 40, // 6.
        41, 42, 43, 44,  45, 46, 47, 48,   49, 50, 51, 64,  64, 64, 64, 64, // 7.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // 8.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // 9.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // A.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // B.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // C.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // D.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64, // E.
        64, 64, 64, 64,  64, 64, 64, 64,   64, 64, 64, 64,  64, 64, 64, 64  // F.
    };

    tlString* str = tlStringCast(tlArgsGet(args, 0));
    if (!str) TL_THROW("expect a String");

    int len = tlStringSize(str);
    if (len == 0) return tlStringEmpty();
    if (len % 4 != 0) TL_THROW("invalid base64");

    const unsigned char* data = (const unsigned char*)tlStringData(str);
    int padding = (lookup[data[len - 1]] == 128) + (lookup[data[len - 2]] == 128);
    if (padding == 2 && data[len - 1] != data[len - 2]) TL_THROW("invalid base64");
    int outlen = len * 3 / 4 - padding;

    // outlen + padding == len*3/4; the tail block always writes 3 bytes into that space,
    // so +1 ensures the null terminator at out[outlen] never writes past the allocation
    unsigned char* out = malloc_atomic(outlen + padding + 1);

    int i = 0;
    int j = 0;
    for (; i < len - 4; i += 4, j += 3) {
        unsigned char d0 = lookup[data[i + 0]];
        unsigned char d1 = lookup[data[i + 1]];
        unsigned char d2 = lookup[data[i + 2]];
        unsigned char d3 = lookup[data[i + 3]];
        if ((d0 | d1 | d2 | d3) & 0xC0) TL_THROW("invalid base64");
        out[j + 0] = d0 << 2 | d1 >> 4;
        out[j + 1] = d1 << 4 | d2 >> 2;
        out[j + 2] = d2 << 6 | d3 >> 0;
    }

    unsigned char d0 = lookup[data[i + 0]];
    unsigned char d1 = lookup[data[i + 1]];
    unsigned char d2 = lookup[data[i + 2]];
    unsigned char d3 = lookup[data[i + 3]];
    if ((d0 | d1 | d2 | d3) & 0x40) TL_THROW("invalid base64"); // here we allow = or .
    out[j + 0] = d0 << 2 | d1 >> 4;
    out[j + 1] = d1 << 4 | d2 >> 2;
    out[j + 2] = d2 << 6 | d3 >> 0;

    out[outlen] = 0;
    return tlStringFromTake((char*)out, outlen);
}

static tlHandle _urlencode(tlTask* task, tlArgs* args) {
    tlString* str = tlStringCast(tlArgsGet(args, 0));
    if (!str) TL_THROW("expect a String");

    const char* data = tlStringData(str);
    int len = tlStringSize(str);
    int plen = 0;
    for (int i = 0; i < len; i++) {
        char c = data[i];
        if (!(isalnum(c) || c == '-' || c == '_' || c == '.' || c == '~')) plen += 2;
    }

    char* res = malloc_atomic(len + plen);
    int j = 0;
    for (int i = 0; i < len; i++) {
        char c = data[i];
        if (isalnum(c) || c == '-' || c == '_' || c == '.' || c == '~') {
            res[j++] = c;
        } else {
            static char hex[] = "0123456789ABCDEF";
            res[j++] = '%';
            res[j++] = hex[(c >> 4) & 0x0F];
            res[j++] = hex[c & 0x0F];
        }
    }

    res[j] = 0;
    return tlStringFromTake(res, j);
}

static tlHandle _urldecode(tlTask* task, tlArgs* args) {
    tlString* str = tlStringCast(tlArgsGet(args, 0));
    if (!str) TL_THROW("expect a String");

    const char* data = tlStringData(str);
    int len = tlStringSize(str);
    int percent = 0;
    for (int i = 0; i < len; i++) if (data[i] == '%') percent++;
    if (!percent) return str;

    char* res = malloc_atomic(len);
    int i;
    int j = 0;
    for (i = 0; i < len; i++) {
        if (data[i] != '%') { res[j++] = data[i]; continue; }
        if (!(i < len - 2)) break;
        char c = 0;
        char c1 = data[++i];
        char c2 = data[++i];

        if (c1 >= '0' && c1 <= '9') {
            c += (c1 - '0') * 16;
        } else if (c1 >= 'A' && c1 <= 'F') {
            c += (10 + c1 - 'A') * 16;
        } else if (c1 >= 'a' && c1 <= 'f') {
            c += (10 + c1 - 'a') * 16;
        } else {
            i -= 2;
            continue;
        }

        if (c2 >= '0' && c2 <= '9') {
            c += c2 - '0';
        } else if (c2 >= 'A' && c2 <= 'F') {
            c += 10 + c2 - 'A';
        } else if (c2 >= 'a' && c2 <= 'f') {
            c += 10 + c2 - 'a';
        } else {
            i -= 2;
            continue;
        }

        // TODO validate chars, how not to overflow utf8 bytes?
        if (c < 32 && c != '\n' && c != '\r' && c != '\t') continue;
        if (c > 127) continue;

        res[j++] = c;
    }
    res[j] = 0;
    return tlStringFromTake(res, j);
}

void tl_init() {
    static bool tl_inited;
    if (tl_inited) return;
    tl_inited = true;

#ifdef HAVE_LOCALE
    setlocale(LC_NUMERIC, "C");
#endif


#ifdef HAVE_BOEHMGC
#if GC_VERSION_MAJOR >= 7 && GC_VERSION_MINOR >= 4
    GC_set_handle_fork(0);
    GC_set_dont_expand(0);
#endif
    GC_set_free_space_divisor(1); // default is 3; space vs collections, lower is more space
    GC_init();
    // start with a larger heap, hotel allocates a lot and a small heap collects often while it
    // grows; GC_INITIAL_HEAP_SIZE=<bytes> overrides it
    if (!getenv("GC_INITIAL_HEAP_SIZE")) GC_expand_hp(128 * 1024 * 1024);
#endif
    signal(SIGSEGV, tlbacktrace_fatal);
    signal(SIGBUS, tlbacktrace_fatal);
    signal(SIGSYS, tlbacktrace_fatal);

    class_init_first();
    sym_init_first();
    string_init_first();
    keyset_init_first();
    native_init_first();

    // assert assumptions on memory layout, pointer size etc
    //assert(sizeof(tlHead) <= sizeof(intptr_t));
    assert(!tlSymIs(tlFalse));
    assert(!tlSymIs(tlTrue));
    assert(tl_kind(tlTrue) == tlBoolKind);
    assert(tl_kind(tlFalse) == tlBoolKind);

    trace("    field size: %zd", sizeof(tlHandle));
    trace(" call overhead: %zd (%zd)", sizeof(tlCall), sizeof(tlCall)/sizeof(tlHandle));
    trace("frame overhead: %zd (%zd)", sizeof(tlFrame), sizeof(tlFrame)/sizeof(tlHandle));
    trace(" task overhead: %zd (%zd)", sizeof(tlTask), sizeof(tlTask)/sizeof(tlHandle));

    sym_string_init();

    keyset_init();
    object_init();
    list_init();

    class_init();
    set_init();
    map_init();
    bin_init();


    value_init();
    number_init();
    args_init();
    native_init();

    env_init();
    eval_init();
    frame_init();
    bcode_init();
    task_init();
    error_init();
    queue_init();

    var_init();
    array_init();
    hashmap_init();
    journal_init();
    trace_init();
    controlflow_init();
    mutable_init();
    vm_init();
    debugger_init();

    buffer_init();
    evio_init();
    time_init();
    serialize_init();

    idset_init();
    mutableset_init();
    mutablebytes_init();
    graphics_record_init();
    weakmap_init();

    // the natives that take an undefined: operators pass it on, == compares it, and those that
    // ask about it or write it; any other function given one throws (see tlBCallTakesUndefined)
    const char* takesUndefined[] = {
        "add", "sub", "mul", "div", "idiv", "fdiv", "mod", "pow", "neg",
        "bnot", "band", "bor", "bxor", "lsh", "rsh", "rrsh", "eq", "neq", "lt", "lte", "gt", "gte",
        "isUndefined", "isDefined", "repr", "type", "_type_name", "_String_text", "return", "goto",
        "_same", "isArray", "isBignum", "isBin", "isBool", "isBuffer", "isBytes", "isDecimal",
        "isFloat", "isFrame", "isFunction", "isHashMap", "isInt", "isList", "isMap", "isMutableBytes",
        "isMutableList", "isMutableMap", "isMutableSet", "isNull", "isNumber", "isObject", "isRegex",
        "isSet", "isString", "isVar", "isMutableObject", "_is_user_object", "_String_cat",
        "_names_of", "_fields_of", "_values_of", "out", "isUserClass", 0
    };
    // a condition takes undefined as false, as it does null: `if m[k]:`, `while row[y]`, guards
    // (OP_CCALL), `not`, `xor`, `bool(cond, a, b)`; comparisons still throw (`compareOrThrow`)
    tl_allow_undefined("if", 0x1);
    tl_allow_undefined("_opassign", 0x8); // the value of `x op= value`, as the operator would take it
    tl_allow_undefined("not", ~0u);
    tl_allow_undefined("xor", ~0u);
    tl_allow_undefined("bool", 0x7);
    // `and` passes an undefined on as the operators do, `or` takes the other side: `m[k] or 0`
    tl_allow_undefined("and", 0x1);
    tl_allow_undefined("or", 0x1);
    for (int i = 0; takesUndefined[i]; i++) tl_allow_undefined(takesUndefined[i], ~0u);

    assert(!tlArgsIs(0));
    assert(tlArgsAs(0) == 0);
}

void hotelparser_init();
void jsonparser_init();
void xmlparser_init();

tlVm* tlVmNew(tlSym procname, tlArgs* args) {
    srandom(time(0));
    rngSeed(((uint64_t)time(0) << 20) ^ ((uint64_t)getpid() << 40) ^ (uint64_t)clock());
    tlVm* vm = tlAlloc(tlVmKind, sizeof(tlVm));
    vm->waiter = tlWorkerNew(vm);
    vm->globals = tlObjectEmpty();
    vm->procname = tlOR_NULL(procname);
    vm->args = tlOR_NULL(args);

    error_vm_default(vm);
    env_vm_default(vm);
    task_vm_default(vm);
    queue_vm_default(vm);
    var_vm_default(vm);
    evio_vm_default(vm);
    buffer_init_vm(vm);
    regex_init_vm(vm);

    hotelparser_init();
    jsonparser_init();
    xmlparser_init();

    vm->locals = tlObjectFrom("cwd", tl_cwd, null);
    vm->exitcode = -1;
    return vm;
}

void tlVmDelete(tlVm* vm) {
#ifdef HAVE_BOEHMGC
    GC_gcollect();
    GC_gcollect();
    GC_gcollect();
    GC_gcollect();
#endif
    free(vm);
}

int tlVmExitCode(tlVm* vm) {
    if (vm->exitcode >= 0) return vm->exitcode;
    if (vm->main && tlTaskIsDone(vm->main)) {
        return tlTaskGetThrowValue(vm->main)?1:0;
    }
    return 0;
}

void tlVmSetExitCode(tlVm* vm, int code) {
    assert(code >= 0);
    assert(vm->exitcode == -1);
    vm->exitcode = code;
}

static tlHandle _set_exitcode(tlTask* task, tlArgs* args) {
    int code = tl_int_or(tlArgsGet(args, 0), 1);
    tlVm* vm = tlVmCurrent(task);
    if (vm->exitcode >= 0) warning("exitcode already set: %d new: %d", vm->exitcode, code);
    vm->exitcode = code;
    return tlNull;
}

tlHandle tlVmGlobalGet(tlVm* vm, tlSym key) {
    return tlObjectGet(vm->globals, key);
}

void tlVmGlobalSet(tlVm* vm, tlSym key, tlHandle v) {
    assert(tlSymIs_(key));
    trace("%s = %s", tl_str(key), tl_str(v));
    vm->globals = tlObjectSet(vm->globals, key, v);
    assert(tlVmGlobalGet(vm, key) == v);
}

tlObject* tlVmGlobals(tlVm* vm) {
    return vm->globals;
}

tlBuffer* tlVmGetInit() {
    tlBuffer* buf = tlBufferNew();
    tlBufferWrite(buf, modules_init, modules_init_len);
    return buf;
}

tlBuffer* tlVmGetCompiler() {
    tlBuffer* buf = tlBufferNew();
    tlBufferWrite(buf, modules_compiler, modules_compiler_len);
    return buf;
}

extern tlBModule* g_init_module;

tlTask* tlVmEvalInitBuffer(tlVm* vm, tlBuffer* buf, const char* name, tlArgs* args) {
    const char* error = null;
    tlBModule* mod = tlBModuleFromBuffer(buf, tlSTR(name), &error);
    if (error) fatal("error loading init: %s", error);
    g_init_module = mod;

    tlBModuleLink(mod, tlVmGlobals(vm), &error);
    if (error) fatal("error linking init: %s", error);

    tlTask* task = tlBModuleCreateTask(vm, mod, args);
    tlVmRun(vm, task);
    return task;
}

tlTask* tlVmEvalInit(tlVm* vm, tlArgs* args) {
    return tlVmEvalInitBuffer(vm, tlVmGetInit(), "<init>", args);
}

static tlHandle _vm_get_compiler(tlTask* task, tlArgs* args) {
    return tlVmGetCompiler();
}

tlHandle _undefined(tlTask* task, tlArgs* args);
tlHandle _bless(tlTask* task, tlArgs* args);
tlHandle _Buffer_new(tlTask* task, tlArgs* args);

static const tlNativeCbs __vm_natives[] = {
    { "_undefined", _undefined },
    { "out",  _out },
    { "bool", _bool },
    { "type", _type },

    { "eq",   _eq },
    { "neq",  _neq },
    { "not",  _not },
    { "neg",  _neg },

    { "compare", _compare },
    { "lt",   _lt },
    { "lte",  _lte },
    { "gt",   _gt },
    { "gte",  _gte },

    { "bnot",  _bnot },
    { "band",  _band },
    { "bor",   _bor },
    { "bxor",  _bxor },
    { "lsh",  _blshift },
    { "rsh",  _brshift },
    { "rrsh", _brrshift },

    { "add",  _add },
    { "sub",  _sub },
    { "mul",  _mul },
    { "div",  _div },
    { "idiv",  _idiv },
    { "fdiv",  _fdiv },
    { "mod",  _mod },
    { "pow", _pow },

    { "random", _random },
    { "_random_seed", _random_seed },

    { "sqrt", _sqrt },
    { "gcd", _gcd },
    { "lcm", _lcm },
    { "sin", _sin },
    { "cos", _cos },
    { "tan", _tan },
    { "asin", _asin },
    { "acos", _acos },
    { "atan", _atan },
    { "atan2", _atan2 },
    { "sinh", _sinh },
    { "cosh", _cosh },
    { "tanh", _tanh },

    { "_bless", _bless },

    { "_int_parse", _int_parse },
    { "_urlencode", _urlencode },
    { "_urldecode", _urldecode },
    { "_base64encode", _base64encode },
    { "_base64decode", _base64decode },

    { "_Buffer_new", _Buffer_new },
    { "_vm_get_compiler", _vm_get_compiler },

    { "_set_exitcode", _set_exitcode },
    { "dlopen", _dlopen },

    { 0, 0 },
};

static tlKind _tlVmKind = {
    .name = "Vm"
};
static tlKind _tlWorkerKind = {
    .name = "Worker"
};
tlKind* tlVmKind;
tlKind* tlWorkerKind;

#include <limits.h> // PATH_MAX
#include <stdlib.h> // realpath
#ifdef __APPLE__
#include <mach-o/dyld.h> // _NSGetExecutablePath
#endif

// the absolute path of the running tl binary, symlinks resolved, or tlNull if unknown; init.tl
// uses it to find the modules of a source checkout next to a ./tl
static tlHandle executablePath() {
    char buf[PATH_MAX + 1];
    char real[PATH_MAX + 1];
#ifdef __APPLE__
    uint32_t size = sizeof(buf);
    if (_NSGetExecutablePath(buf, &size) != 0) return tlNull;
#else
    ssize_t len = readlink("/proc/self/exe", buf, sizeof(buf) - 1);
    if (len <= 0) return tlNull;
    buf[len] = 0;
#endif
    if (!realpath(buf, real)) return tlNull;
    return tlStringFromCopy(real, 0);
}

void vm_init() {
    tl_register_natives(__vm_natives);
    tlObject* system = tlObjectFrom(
            "prefix", tlSTR(TL_PREFIX),
            "exe", executablePath(),
            "version", tlSTR(TL_VERSION),
            "platform", tlSTR(PLATFORM),
            "cpu", tlSTR(CPU),
#ifdef M32
            "wordsize", tlINT(32),
#else
            "wordsize", tlINT(64),
#endif
            null);
    tl_register_global("system", system);

    INIT_KIND(tlVmKind);
    INIT_KIND(tlWorkerKind);
}

void tlVmRun(tlVm* vm, tlTask* task) {
    tlWorker* worker = tlWorkerNew(vm);
    vm->main = task;
    vm->running = true;

    tlWorkerRun(worker);
}

// TODO tl_str is for debugging, and this should all be done in language
//. print(values*): print values separated by a space, followed by a newline
//. [sep=" "] separator between values
//. [begin=""] text before the values
//. [end="\n"] text after the values
//. values are written as toString(value) gives them: `print [1, "a"]` prints `[1, "a"]`
//. > print "x", [1, 2], sep=": "
//. show(values*): in the live editor, opens an inspector for the values (or draws a Canvas/Graphics directly);
//. outside the live editor, an alias for #print
bool tlTextIsPlain(tlHandle v);

// the hotel function print calls when a value or option is no plain value (see _set_print_fallback)
static tlHandle s_print_fallback;

// set by init.tl: a print that writes each value with toString, then calls this one
static tlHandle _set_print_fallback(tlTask* task, tlArgs* args) {
    s_print_fallback = tlArgsGet(args, 0)? tlArgsGet(args, 0) : tlArgsBlock(args);
    return tlNull;
}

static tlHandle _print(tlTask* task, tlArgs* args) {
    tlHandle opts[3] = {
        tlArgsGetNamed(args, tlSYM("sep")),
        tlArgsGetNamed(args, tlSYM("begin")),
        tlArgsGetNamed(args, tlSYM("end"))
    };
    if (s_print_fallback) {
        bool plain = true;
        for (int i = 0; plain && i < 3; i++) plain = tlTextIsPlain(opts[i]);
        for (int i = 0; plain && i < tlArgsSize(args); i++) plain = tlTextIsPlain(tlArgsGet(args, i));
        if (!plain) return tlInvoke(task, tlArgsFrom(args, s_print_fallback, null, null));
    }

    // a missing or undefined option is its default, null or false writes nothing
    const char* sep = " ";
    tlHandle v = opts[0];
    if (v && !tlUndefinedIs(v)) {
        sep = tl_bool(v)? tl_str(v) : "";
    }

    const char* begin = "";
    v = opts[1];
    if (v && !tlUndefinedIs(v)) {
        begin = tl_bool(v)? tl_str(v) : "";
    }

    const char* end = "\n";
    v = opts[2];
    if (v && !tlUndefinedIs(v)) {
        end = tl_bool(v)? tl_str(v) : "";
    }

    if (begin) printf("%s", begin);
    for (int i = 0; i < 1000; i++) {
        v = tlArgsGet(args, i);
        if (!v) break;
        if (i > 0) printf("%s", sep);
        if (tlStringIs(v)) fwrite(tlStringData(tlStringAs(v)), 1, tlStringSize(tlStringAs(v)), stdout);
        else printf("%s", tl_str(v));
    }
    printf("%s", end);
    fflush(stdout);
    return tlNull;
}

//. assert(conditions...): throws "Assertion Failed" with the code of the condition when one is false
//. a block is an error: in `assert f x: block == y` the block goes to assert, not to f (a block
//. after a call without parentheses goes to the outer call); write `assert(f(x): block) == y`
static tlHandle _assert(tlTask* task, tlArgs* args) {
    tlString* str = tlStringCast(tlArgsGetNamed(args, tlSYM("string")));
    if (!str) str = tlStringEmpty();
    if (tlArgsBlock(args)) {
        TL_THROW("assert was given a block, so it checks nothing: the block goes to assert, not to the call before the ':'; write assert(call: block)");
    }
    for (int i = 0; i < 1000; i++) {
        tlHandle v = tlArgsGet(args, i);
        if (!v) break;
        if (tlUndefinedIs(v)) TL_THROW_UNDEF(v, "Assertion Failed: %s (undefined)", tlStringData(str));
        if (!tl_bool(v)) TL_THROW("Assertion Failed: %s", tlStringData(str));
    }
    return tlNull;
}

void tlVmInitDefaultEnv(tlVm* vm) {
    tlNative* print = tlNativeNew(_print, tlSYM("print"));
    tlVmGlobalSet(vm, tlNativeName(print), print);
    tlVmGlobalSet(vm, tlSYM("show"), print);
    tlNative* fallback = tlNativeNew(_set_print_fallback, tlSYM("_set_print_fallback"));
    tlVmGlobalSet(vm, tlNativeName(fallback), fallback);

    print->undef = ~0u;
    tlNative* assert = tlNativeNew(_assert, tlSYM("assert"));
    assert->undef = ~0u;
    tlVmGlobalSet(vm, tlNativeName(assert), assert);
}

#include <dlfcn.h>
typedef tlHandle(*tlCModuleLoad)();
tlHandle _dlopen(tlTask* task, tlArgs* args) {
    tlString* name = tlStringAs(tlArgsGet(args, 0));
    void* lib = dlopen(tlStringData(name), RTLD_NOW|RTLD_LOCAL);
    if (!lib) TL_THROW("dlopen: %s", dlerror());

    void* tl_load = dlsym(lib, "tl_load");
    if (!tl_load) {
        dlclose(lib);
        TL_THROW("dlopen: %s", dlerror());
    }

    tlHandle res = ((tlCModuleLoad)tl_load)();
    if (!res || !tl_kind(res)->name) {
        dlclose(lib);
        TL_THROW("dlopen: unable to initialize lib");
    }
    return res;
}

