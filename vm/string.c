// author: Onne Gorter, license: MIT (see license.txt)

// simple str type, wraps a char array with size and tag

#include "platform.h"
#include "string.h"

#include <wctype.h>
#include <locale.h>
#ifdef __APPLE__
#include <xlocale.h>
#endif

#include "value.h"
#include "args.h"
#include "bcode.h"

tlKind* tlStringKind;
static tlString* _tl_emptyString;

tlString* tlStringEmpty() { return _tl_emptyString; }

tlString* tlStringFromStatic(const char* s, int len) {
    trace("%s", s);
    tlString* str = tlAlloc(tlStringKind, sizeof(tlString));
    str->data = s;
    str->len = (len > 0)?len:strlen(s);
    return str;
}

tlString* tlStringFromTake(char* s, int len) {
    trace("%s", s);
    tlString* str = tlAlloc(tlStringKind, sizeof(tlString));
    str->data = s;
    str->len = (len > 0)?len:strlen(s);
    return str;
}

tlString* tlStringFromCopy(const char* s, int len) {
    trace("%s", s);
    if (len <= 0) len = strlen(s);
    //assert(len < TL_MAX_INT);
    char *data = malloc_atomic(len + 1);
    if (!data) return null;
    memcpy(data, s, len);
    data[len] = 0;
    return tlStringFromTake(data, len);
}

const char* tlStringData(tlString *str) {
    assert(tlStringIs(str));
    return str->data;
}

// returns the byte size, not the character count!
int tlStringSize(tlString* str) {
    assert(tlStringIs(str));
    return str->len;
}

bool tlStringIsInterned(tlString* str) {
    assert(tlStringIs(str));
    return str->interned;
}

#define mmix(h,k) { k *= m; k ^= k >> r; k *= m; h *= m; h ^= k; }
unsigned int murmurhash2a(const void * key, int len) {
    const unsigned int seed = 33;
    const unsigned int m = 0x5bd1e995;
    const int r = 24;
    unsigned int l = len;
    const unsigned char * data = (const unsigned char *)key;
    unsigned int h = seed;
    while(len >= 4) {
        unsigned int k = *(unsigned int*)data;
        mmix(h,k);
        data += 4;
        len -= 4;
    }
    unsigned int t = 0;
    switch(len) {
        case 3: t ^= data[2] << 16;
        case 2: t ^= data[1] << 8;
        case 1: t ^= data[0];
    }
    mmix(h,t);
    mmix(h,l);
    h ^= h >> 13;
    h *= m;
    h ^= h >> 15;
    return h;
}

// ** utf8 **

// Text is utf8. Bytes that are no valid utf8 (a stray continuation byte, a sequence cut short, an
// overlong form, a surrogate, a code point past U+10FFFF) count as one character for each maximal
// invalid part, read as U+FFFD; decoding bytes into a String (Bin.toString, Buffer.readString)
// writes U+FFFD in their place, so a String made from bytes is always valid utf8.

// whether c is a code point a character can have: 0 to 0x10FFFF, without the surrogates
bool tlCodePointIs(int64_t c) {
    return c >= 0 && c <= 0x10FFFF && !(c >= 0xD800 && c <= 0xDFFF);
}

// the byte length of the character at s, of avail bytes (at least 1), and its code point in *cp,
// 0xFFFD for an invalid part; *cut is set when a valid start is cut short by the end of avail
static int utf8_char(const char* s, int avail, int* cp, bool* cut) {
    const unsigned char* u = (const unsigned char*)s;
    unsigned char c = u[0];
    if (cut) *cut = false;
    if (c < 0x80) { if (cp) *cp = c; return 1; }
    int need = 0, value = 0;
    unsigned char lo = 0x80, hi = 0xBF;
    if (c >= 0xC2 && c <= 0xDF) { need = 1; value = c & 0x1F; }
    else if (c >= 0xE0 && c <= 0xEF) {
        need = 2; value = c & 0x0F;
        if (c == 0xE0) lo = 0xA0; // no overlong forms
        if (c == 0xED) hi = 0x9F; // no surrogates
    } else if (c >= 0xF0 && c <= 0xF4) {
        need = 3; value = c & 0x07;
        if (c == 0xF0) lo = 0x90; // no overlong forms
        if (c == 0xF4) hi = 0x8F; // nothing past U+10FFFF
    } else {
        if (cp) *cp = 0xFFFD;
        return 1;
    }
    int i = 1;
    for (; i <= need; i++) {
        if (i >= avail) { if (cut) *cut = true; break; }
        unsigned char b = u[i];
        if (i == 1? (b < lo || b > hi) : (b & 0xC0) != 0x80) break;
        value = (value << 6) | (b & 0x3F);
    }
    if (i <= need) { if (cp) *cp = 0xFFFD; return i; }
    if (cp) *cp = value;
    return need + 1;
}

// decodes len bytes of utf8 into valid utf8, in a new *into (if *into is null) that intolen and
// intochars describe: invalid parts become U+FFFD; unless final, a character cut short by the end
// is left unread (more bytes may follow); returns the bytes read
int process_utf8(const char* from, int len, bool final, char** into, int* intolen, int* intochars) {
    // the first pass counts, the second writes
    int size = 0, chars = 0, read = 0;
    while (read < len) {
        int cp; bool cut;
        int n = utf8_char(from + read, len - read, &cp, &cut);
        if (cut && !final) break;
        size += (cp == 0xFFFD)? 3 : n; // an invalid part is written as U+FFFD, 3 bytes
        read += n;
        chars++;
    }
    if (into) {
        char* data = *into;
        if (!data) *into = data = malloc_atomic(size + 1);
        int j = 0;
        for (int i = 0; i < read;) {
            int cp;
            int n = utf8_char(from + i, read - i, &cp, null);
            if (cp == 0xFFFD) {
                memcpy(data + j, "\xEF\xBF\xBD", 3); j += 3;
            } else {
                memcpy(data + j, from + i, n); j += n;
            }
            i += n;
        }
        assert(j == size);
        data[j] = 0;
    }
    if (intolen) *intolen = size;
    if (intochars) *intochars = chars;
    return read;
}

uint32_t tlStringHash(tlString* str) {
    assert(tlStringIs(str) || tlBinIs(str));
    if (str->hash) return str->hash;
    str->hash = murmurhash2a(str->data, str->len);
    return str->hash;
}
// strings may hold a zero byte, so these compare all bytes (utf8 bytes sort as code points do)
bool tlStringEquals(tlString* left, tlString* right) {
    if (left->len != right->len) return 0;
    if (left->hash && right->hash && left->hash != right->hash) return 0;
    return memcmp(left->data, right->data, left->len) == 0;
}
int tlStringCmp(tlString* left, tlString* right) {
    unsigned int len = left->len < right->len? left->len : right->len;
    int r = memcmp(left->data, right->data, len);
    if (r) return r;
    return (int)left->len - (int)right->len;
}

tlString* tlStringIntern(tlString* str) {
    if (str->interned) return str;
    //assert(str->len < 512);
    return tlStringFromSym(tlSymFromString(str));
}

// works in bytes, not characters!
tlString* tlStringSub(tlString* from, int offset, int len) {
    if (tlStringSize(from) == len) return from;
    if (len == 0) return tlStringEmpty();

    assert(len > 0);
    assert(offset >= 0);
    assert(offset + len <= tlStringSize(from));

    char* data = malloc_atomic(len + 1);
    memcpy(data, from->data + offset, len);
    data[len] = 0;

    return tlStringFromTake(data, len);
}

tlString* tlStringCat(tlString* left, tlString* right) {
    int size = tlStringSize(left) + tlStringSize(right);
    char* data = malloc_atomic(size + 1);
    if (!data) return null;
    memcpy(data, left->data, tlStringSize(left));
    memcpy(data + tlStringSize(left), right->data, tlStringSize(right));
    data[size] = 0;
    return tlStringFromTake(data, size);
}

int tlStringChars(tlString* str) {
    assert(tlStringIs(str));
    if (str->chars) return str->chars;

    int chars = 0;
    for (int byte = 0; byte < (int)str->len; chars++) {
        byte += utf8_char(str->data + byte, str->len - byte, null, null);
    }
    str->chars = chars;
    return str->chars;
}

// the byte length of the character at byte
static inline int charBytes(tlString* str, int byte) {
    return utf8_char(str->data + byte, str->len - byte, null, null);
}

// Positions are characters, the data is utf8: a position is found by walking the characters
// before it. A long string past ascii (at least STRING_INDEX_MIN bytes) keeps where every
// STRING_INDEX_STEP'th character starts, so a position takes at most that many steps, in any order
// (a loop over a string, like split, would otherwise walk from its start each time)
#define STRING_INDEX_STEP 64
#define STRING_INDEX_MIN 256

// the byte offsets of characters 0, STEP, 2 * STEP, ... up to and with the end (chars / STEP + 1)
static const unsigned int* stringIndex(tlString* str) {
    const unsigned int* index = __atomic_load_n(&str->index, __ATOMIC_ACQUIRE);
    if (index) return index;
    int chars = tlStringChars(str);
    unsigned int* build = malloc_atomic((chars / STRING_INDEX_STEP + 1) * sizeof(unsigned int));
    int byte = 0;
    for (int c = 0; c <= chars; c++) {
        if (c % STRING_INDEX_STEP == 0) build[c / STRING_INDEX_STEP] = byte;
        if (c < chars) byte += charBytes(str, byte);
    }
    // (two tasks may both make one: they are the same)
    __atomic_store_n(&str->index, build, __ATOMIC_RELEASE);
    return build;
}

// calculate byte position based on char position
// is used for lengths as well, so allow one-to-far
int tlStringByteForChar(tlString* str, int at) {
    int chars = tlStringChars(str);
    if (str->chars == str->len) return at;
    assert(at >= 0 && at <= chars);
    UNUSED(chars);

    int byte = 0;
    if (str->len >= STRING_INDEX_MIN && at >= STRING_INDEX_STEP) {
        byte = stringIndex(str)[at / STRING_INDEX_STEP];
        at %= STRING_INDEX_STEP;
    }
    while (at > 0 && byte < (int)str->len) {
        byte += charBytes(str, byte);
        at--;
    }
    return byte;
}

// calculate char position based on byte position
int tlStringCharForByte(tlString* str, int byte) {
    int chars = tlStringChars(str);
    if (str->chars == str->len) return byte;
    assert(byte >= 0 && byte <= (int)str->len);

    int b = 0;
    int c = 0;
    if (str->len >= STRING_INDEX_MIN) {
        // the last indexed character at or before byte
        const unsigned int* index = stringIndex(str);
        int lo = 0, hi = chars / STRING_INDEX_STEP;
        while (lo < hi) {
            int mid = (lo + hi + 1) / 2;
            if ((int)index[mid] <= byte) lo = mid; else hi = mid - 1;
        }
        b = index[lo];
        c = lo * STRING_INDEX_STEP;
    }
    while (b < byte) {
        b += charBytes(str, b);
        c++;
    }
    assert(c >= 0 && c <= chars);
    return c;
}

// the code point of the character at char position at (0 based), 0xFFFD for an invalid part
int tlStringGet(tlString* str, int at) {
    int chars = tlStringChars(str);
    assert(at >= 0 && at < chars);
    UNUSED(chars);

    int byte = tlStringByteForChar(str, at);
    int cp = 0xFFFD;
    utf8_char(str->data + byte, str->len - byte, &cp, null);
    return cp;
}

// the one character Strings of ascii, made once (string_init), so `s[i]` makes nothing new for them
static tlString* _ascii_strings[128];
static tlString* _replacement_string;

// the String of code point c (a valid one, see tlCodePointIs)
tlString* tlStringFromCode(int c) {
    if (c >= 0 && c < 128 && _ascii_strings[c]) return _ascii_strings[c];
    char buf[8];
    int len = 0;
    write_utf8(c, buf, &len);
    return tlStringFromCopy(buf, len);
}

// the String of the code points in list; null if an element is no code point, *bad its index
tlString* tlStringFromCodes(tlList* list, int* bad) {
    int n = tlListSize(list);
    char* data = malloc_atomic(n * 4 + 1);
    int j = 0;
    for (int i = 0; i < n; i++) {
        tlHandle v = tlListGet(list, i);
        if (!tlIntIs(v) || !tlCodePointIs(tlIntToInt(v))) { *bad = i; return null; }
        int len;
        write_utf8((int)tlIntToInt(v), data + j, &len);
        j += len;
    }
    data[j] = 0;
    return tlStringFromTake(data, j);
}

// the one character String at char position at (0 based); U+FFFD for an invalid part
static tlString* tlStringCharAt(tlString* str, int at) {
    int chars = tlStringChars(str);
    assert(at >= 0 && at < chars);
    if (chars == (int)str->len) return tlStringFromCode((unsigned char)str->data[at]);
    int byte = tlStringByteForChar(str, at);
    int cp;
    int len = utf8_char(str->data + byte, str->len - byte, &cp, null);
    if (len == 1) return cp < 128? _ascii_strings[cp] : _replacement_string;
    if (cp == 0xFFFD) return _replacement_string;
    return tlStringFromCopy(str->data + byte, len);
}

// the first char position from from up to and with upto (0 based) where code point c is, or -1
int tlStringFindChar(tlString* str, int c, int from, int upto) {
    int chars = tlStringChars(str);
    assert(from >= 0);
    if (upto >= chars) upto = chars - 1;

    int byte = tlStringByteForChar(str, from);
    for (int at = from; at <= upto; at++) {
        int cp;
        byte += utf8_char(str->data + byte, str->len - byte, &cp, null);
        if (cp == c) return at;
    }
    return -1;
}

// the last char position before from, down to and with upto (0 based) where code point c is, or -1
int tlStringFindCharBackward(tlString* str, int c, int from, int upto) {
    int chars = tlStringChars(str);
    assert(upto >= 0);
    if (from > chars) from = chars;

    int found = -1;
    int byte = tlStringByteForChar(str, upto);
    for (int at = upto; at < from; at++) {
        int cp;
        byte += utf8_char(str->data + byte, str->len - byte, &cp, null);
        if (cp == c) found = at;
    }
    return found;
}

// generated by parser for "foo: $foo" etc...
// TODO args.map(_.toString) do it more correctly invoking toString methods
tlHandle _String_cat(tlTask* task, tlArgs* args) {
    int argc = tlArgsSize(args);
    trace("%d", argc);
    tlList* list = null;
    int size = 0;
    // pre pass, to calculate the total size of string
    for (int i = 0; i < argc; i++) {
        tlHandle v = tlArgsGet(args, i);
        trace("%d: %s", i, tl_str(v));
        if (tlStringIs(v)) {
            size += tlStringAs(v)->len;
        } else {
            if (!list) list = tlListNew(argc);
            tlString* str = tlStringFromCopy(tl_str(tlArgsGet(args, i)), 0);
            size += str->len;
            tlListSet_(list, i, str);
        }
    }

    char* data = malloc_atomic(size + 1);
    if (!data) return null;

    // second pass, the actual work
    size = 0;
    for (int i = 0; i < argc; i++) {
        const char* s;
        int len;
        tlHandle v = tlArgsGet(args, i);
        if (tlStringIs(v)) {
            s = tlStringAs(v)->data;
            len = tlStringAs(v)->len;
        } else {
            assert(list); // matches above loop, so it must exist
            tlString* str = tlStringAs(tlListGet(list, i));
            s = str->data;
            len = str->len;
        }
        memcpy(data + size, s, len);
        size += len;
    }
    data[size] = 0;
    return tlStringFromTake(data, size);
}

// whether "$v" and print write v as the C text of its kind, without asking hotel for its toString
bool tlTextIsPlain(tlHandle v) {
    return !v || tlStringIs(v) || tlNumberIs(v) || tlSymIs_(v) || tlBoolIs(v)
        || tlNullIs(v) || tlUndefinedIs(v);
}

// the hotel function `"$a $b"` calls when a part is no plain value (see _set_text_fallback)
static tlHandle s_text_fallback;

// set by init.tl: a function of the same parts that writes each with toString
tlHandle _set_text_fallback(tlTask* task, tlArgs* args) {
    s_text_fallback = tlArgsGet(args, 0)? tlArgsGet(args, 0) : tlArgsBlock(args);
    return tlNull;
}

// `"a $b"` compiles to `_String_text("a ", b)`: plain parts are written natively, the rest goes to
// toString, so interpolation shows what toString(b) gives
tlHandle _String_text(tlTask* task, tlArgs* args) {
    if (s_text_fallback) {
        int argc = tlArgsSize(args);
        for (int i = 0; i < argc; i++) {
            if (!tlTextIsPlain(tlArgsGet(args, i))) {
                return tlInvoke(task, tlArgsFrom(args, s_text_fallback, null, null));
            }
        }
    }
    return _String_cat(task, args);
}

//. object String: represents a series of characters
//. toString: returns itself
static tlHandle _string_toString(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    return str;
}
static tlHandle _string_toSym(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    return tlSymFromString(str);
}
static tlHandle _string_isInterned(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    return tlBOOL(str->interned);
}
static tlHandle _string_intern(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    if (str->len > 512) TL_THROW("can only intern strings < 512 bytes");
    return tlStringIntern(str);
}
//. size: return the amount of characters in the #String
static tlHandle _string_size(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    return tlINT(tlStringChars(str));
}
//. bytes: the utf8 bytes of the #String, as #Bytes: `"€".bytes == Bytes(0xE2, 0x82, 0xAC)`
static tlHandle _string_toBytes(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    return tlBinFromCopy(tlStringData(str), tlStringSize(str));
}

//. byteSize: the number of bytes of the #String in utf8, at least its size: `"€".byteSize == 3`
static tlHandle _string_bytes(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    return tlINT(tlStringSize(str));
}
//. hash: return the hashcode for this #String
static tlHandle _string_hash(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    // TODO this can overflow/underflow ... sometimes, need to fix
    return tlINT(tlStringHash(str));
}

static tlHandle _string_find_backward(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));

    int at = 1;
    tlHandle afrom = tlArgsGetNamed(args, tlSYM("from"));
    if (!afrom) afrom = tlArgsGet(args, at++);
    int from = at_offset_max(afrom, tlStringChars(str));
    if (from < 0) TL_THROW("from must be Number, not: %s", tl_str(afrom));

    tlHandle aupto = tlArgsGetNamed(args, tlSYM("upto"));
    if (!aupto) aupto = tlArgsGet(args, at++);
    int upto = at_offset_min(aupto, tlStringChars(str));
    if (upto < 0) TL_THROW("upto must be Number, not: %s", tl_str(aupto));

    if (tlNumberIs(tlArgsGet(args, 0))) {
        int c = (int)tl_double(tlArgsGet(args, 0));
        int at = tlStringFindCharBackward(str, c, from, upto);
        if (at < 0) return tlNull;
        return tlINT(at + 1);
    }

    tlString* find = tlStringCast(tlArgsGet(args, 0));
    if (!find) TL_THROW("expected a String or a Number (a code point)");

    // the empty string is everywhere: the last place before from (in characters, the bytes below
    // would find it inside a character)
    if (tlStringSize(find) == 0) return from - 1 >= upto? tlINT(from) : tlNull;

    const char* data = tlStringData(str);
    const char* needle = tlStringData(find);
    int len = tlStringSize(find);
    from = tlStringByteForChar(str, from);
    upto = tlStringByteForChar(str, upto);
    for (int at = from - 1; at >= upto; at--) {
        if (at + len <= (int)str->len && !memcmp(data + at, needle, len)) return tlINT(tlStringCharForByte(str, at) + 1);
    }
    return tlNull;
}

//. find(s): find #s in #String, returns the position or #null if nothing was found
//. [from] start searching from this position
//. [upto] stop searching when reaching this position
//. [backward] if backward is true, search from the end of the #String
//. when #s is a #String find will return the first occurance of that string
//. when #s is a #Number it finds that code point: `"hello".find(111) == 5`
//. > "hello world".find('o') == 5
//. > "hello world".find("o", backward=true) == 8
static tlHandle _string_find(tlTask* task, tlArgs* args) {
    if (tl_bool(tlArgsGetNamed(args, tlSYM("backward")))) return _string_find_backward(task, args);

    tlString* str = tlStringAs(tlArgsTarget(args));

    int at = 1;
    tlHandle afrom = tlArgsGetNamed(args, tlSYM("from"));
    if (!afrom) afrom = tlArgsGet(args, at++);
    int from = at_offset_min(afrom, tlStringChars(str));
    if (from < 0) TL_THROW("from must be Number, not: %s", tl_str(afrom));

    tlHandle aupto = tlArgsGetNamed(args, tlSYM("upto"));
    if (!aupto) aupto = tlArgsGet(args, at++);
    int upto = at_offset_max(aupto, tlStringChars(str));
    if (upto < 0) TL_THROW("upto must be Number, not: %s", tl_str(aupto));

    if (tlNumberIs(tlArgsGet(args, 0))) {
        int c = (int)tl_double(tlArgsGet(args, 0));
        int at = tlStringFindChar(str, c, from, upto);
        if (at < 0) return tlNull;
        return tlINT(at + 1);
    }

    tlString* find = tlStringCast(tlArgsGet(args, 0));
    if (!find) TL_THROW("expected a String or a Number (a code point)");

    if (tlStringSize(find) == 0) return tlINT(from + 1); // the empty string is everywhere
    from = tlStringByteForChar(str, from);
    upto = tlStringByteForChar(str, upto);
    if (upto < from) return tlNull;
    const char* p = memmem(tlStringData(str) + from, upto - from, tlStringData(find), tlStringSize(find));
    if (!p) return tlNull;
    int byte = p - tlStringData(str);
    return tlINT(1 + tlStringCharForByte(str, byte));
}

//. cat: concatenate multiple #"String"s together
static tlHandle _string_cat(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    tlString* add = tlStringCast(tlArgsGet(args, 0));
    if (!add) TL_THROW("arg must be a String");

    return tlStringCat(str, add);
}

//. get(at): the character at position at (1 based, from the end when negative) as a String of one
//. character; undefined past the end: `"hello"[1] == "h"`, `"hello"[-1] == "o"`
static tlHandle _string_get(tlTask* task, tlArgs* args) {
    TL_TARGET(tlString, str);
    tlHandle vat = tlArgsGet(args, 0);
    int at = at_offset(vat, tlStringChars(str));
    if (!vat || vat == tlNull) at = 0;
    if (at < 0 || at >= tlStringChars(str)) return tlUndef();
    return tlStringCharAt(str, at);
}

//. code(at): the code point (a Number) of the character at position at, the first without at;
//. undefined past the end: `"a".code == 97`, `"hi".code(2) == 105`; `97.toChar` is the reverse
static tlHandle _string_code(tlTask* task, tlArgs* args) {
    TL_TARGET(tlString, str);
    tlHandle vat = tlArgsGet(args, 0);
    int at = at_offset(vat, tlStringChars(str));
    if (!vat || vat == tlNull) at = 0;
    if (at < 0 || at >= tlStringChars(str)) return tlUndef();
    return tlINT(tlStringGet(str, at));
}

// upper and lower case of all of unicode (its simple case mapping, one character to one), from the
// C library with a utf8 locale; only ascii when there is none
static locale_t _utf8_locale;

static int lowerCode(int c) {
    if (c < 128) return (c >= 'A' && c <= 'Z')? c + 32 : c;
    return _utf8_locale? (int)towlower_l(c, _utf8_locale) : c;
}
static int upperCode(int c) {
    if (c < 128) return (c >= 'a' && c <= 'z')? c - 32 : c;
    return _utf8_locale? (int)towupper_l(c, _utf8_locale) : c;
}

// str with each character mapped by fn
static tlString* mapCodes(tlString* str, int (*fn)(int)) {
    int len = str->len;
    // the first pass sizes, the second writes
    int size = 0;
    for (int byte = 0; byte < len;) {
        int cp;
        byte += utf8_char(str->data + byte, len - byte, &cp, null);
        char buf[8]; int n;
        write_utf8(fn(cp), buf, &n);
        size += n;
    }
    char* data = malloc_atomic(size + 1);
    int j = 0;
    for (int byte = 0; byte < len;) {
        int cp;
        byte += utf8_char(str->data + byte, len - byte, &cp, null);
        int n;
        write_utf8(fn(cp), data + j, &n);
        j += n;
    }
    data[j] = 0;
    return tlStringFromTake(data, j);
}

//. lower: the #String in lower case: `"ÉCOLE".lower == "école"`; one character becomes one
//. character (unicode's simple case mapping)
static tlHandle _string_lower(tlTask* task, tlArgs* args) {
    return mapCodes(tlStringAs(tlArgsTarget(args)), lowerCode);
}

//. upper: the #String in upper case: `"straße".upper == "STRAßE"`; one character becomes one
//. character (unicode's simple case mapping, so ß stays ß)
static tlHandle _string_upper(tlTask* task, tlArgs* args) {
    return mapCodes(tlStringAs(tlArgsTarget(args)), upperCode);
}

//. slice: return a subsection of the #String withing bounds of args[1], args[2]
static tlHandle _string_slice(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    int first = tl_int_or(tlArgsGet(args, 0), 1);
    int last = tl_int_or(tlArgsGet(args, 1), -1);

    int offset;
    int len = sub_offset(first, last, tlStringChars(str), &offset);
    if (len == 0) return tlStringEmpty();

    // work out bytes from chars
    len = tlStringByteForChar(str, len + offset);
    offset = tlStringByteForChar(str, offset);
    return tlStringSub(str, offset, len - offset);
}

// the letter after a '\' for c, 'u' for other control characters (written as \u00XX), or 0
static inline char escape(char c, bool cstr) {
    switch (c) {
        case '\t': return 't';
        case '\n': return 'n';
        case '\r': return 'r';
        case '"': return '"';
        case '\\': return '\\';
        case '$': if (cstr) return 0; else return '$';
        default:
            if ((unsigned char)c < 32 || c == 127) return 'u';
            return 0;
    }
}

// escapes a string, the result is valid in JSON (and in hotel, except for \u00XX)
tlString* tlStringEscape(tlString* str, bool cstr) {
    const char* data = tlStringData(str);
    int size = tlStringSize(str);
    int extra = 0;
    for (int i = 0; i < size; i++) {
        char c = escape(data[i], cstr);
        if (c == 'u') extra += 5; else if (c) extra += 1;
    }
    if (extra == 0) return str;

    static const char hex[] = "0123456789abcdef";
    char* ndata = malloc(size + extra + 1);
    int j = 0;
    for (int i = 0; i < size; i++) {
        char c = escape(data[i], cstr);
        if (!c) { ndata[j++] = data[i]; continue; }
        ndata[j++] = '\\';
        ndata[j++] = c;
        if (c == 'u') {
            unsigned char b = data[i];
            ndata[j++] = '0';
            ndata[j++] = '0';
            ndata[j++] = hex[b >> 4];
            ndata[j++] = hex[b & 15];
        }
    }
    assert(size + extra == j);
    ndata[j] = 0;
    return tlStringFromTake(ndata, j);
}

//. escape: return a #String that has all special characters escaped by a '\'
static tlHandle _string_escape(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    return tlStringEscape(str, tl_bool(tlArgsGet(args, 0)));
}

// whitespace as trim takes it: ascii spaces and control characters, and unicode's other spaces
static bool isSpaceCode(int c) {
    if (c <= 32 || c == 127) return true;
    switch (c) {
        case 0x85: case 0xA0: case 0x1680: case 0x2028: case 0x2029: case 0x202F: case 0x205F:
        case 0x3000: case 0xFEFF:
            return true;
    }
    return c >= 0x2000 && c <= 0x200A;
}

// whether code point c is one of the characters of chars
static bool containsCode(tlString* chars, int c) {
    for (int byte = 0; byte < (int)chars->len;) {
        int cp;
        byte += utf8_char(chars->data + byte, chars->len - byte, &cp, null);
        if (cp == c) return true;
    }
    return false;
}

static bool trimmed(tlString* chars, int c) {
    return chars? containsCode(chars, c) : isSpaceCode(c);
}

//. trim([chars]): the #String without whitespace at its start and end (spaces, tabs, new lines,
//. other control characters and unicode spaces like U+00A0); with #chars without those characters
//. > " hi\n".trim == "hi"
//. > "--hi-".trim("-") == "hi"
static tlHandle _string_trim(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    tlString* chars = tlStringCast(tlArgsGet(args, 0));
    int len = str->len;

    // left: the first byte to keep; right: the byte after the last character to keep
    int left = 0, right = 0;
    bool kept = false;
    for (int byte = 0; byte < len;) {
        int cp;
        int n = utf8_char(str->data + byte, len - byte, &cp, null);
        if (!trimmed(chars, cp)) {
            if (!kept) { left = byte; kept = true; }
            right = byte + n;
        }
        byte += n;
    }
    if (!kept) return _tl_emptyString;
    if (left == 0 && right == len) return str;
    return tlStringSub(str, left, right - left);
}

static tlHandle _string_reverse(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    int size = tlStringSize(str);
    if (size <= 1) return str;

    char* data = malloc_atomic(size + 1);
    const char* from = tlStringData(str);
    int byte = 0;
    while (byte < size) {
        int clen = charBytes(str, byte);
        for (int i = 0; i < clen; i++) {
            data[size - byte - clen + i] = from[byte + i];
        }
        byte += clen;
    }
    data[size] = 0;
    return tlStringFromTake(data, size);
}

static int intmin(int left, int right) { return (left<right)?left:right; }

//. startsWith(s, from): true when the #String begins with #s, or has it at position #from
//. > "hello".startsWith("he")
//. > "h€llo".startsWith("llo", 3)
static tlHandle _string_startsWith(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    tlString* start = tlStringCast(tlArgsGet(args, 0));
    if (!start) TL_THROW("arg must be a String");

    tlHandle vfrom = tlArgsGet(args, 1);
    int from = at_offset(vfrom, tlStringChars(str));
    if (!vfrom || vfrom == tlNull) from = 0;
    if (from < 0) return tlFalse;
    from = tlStringByteForChar(str, from);

    int strsize = tlStringSize(str);
    int startsize = tlStringSize(start);
    if (strsize - from < startsize) return tlFalse;

    int r = memcmp(tlStringData(str) + from, tlStringData(start), startsize);
    return tlBOOL(r == 0);
}

//. endsWith: return true when this #String ends with the #String in args[1]
static tlHandle _string_endsWith(tlTask* task, tlArgs* args) {
    tlString* str = tlStringAs(tlArgsTarget(args));
    tlString* start = tlStringCast(tlArgsGet(args, 0));
    if (!start) TL_THROW("arg must be a String");

    int strsize = tlStringSize(str);
    int startsize = tlStringSize(start);
    if (strsize < startsize) return tlFalse;

    int r = memcmp(tlStringData(str) + strsize - startsize, tlStringData(start), startsize);
    return tlBOOL(r == 0);
}

const char* stringtoString(tlHandle v, char* buf, int size) {
    return tlStringData(tlStringAs(v));
}

uint32_t stringHash(tlHandle v, tlHandle* unhashable) {
    return tlStringHash(tlStringAs(v));
}

static int stringEquals(tlHandle left, tlHandle right) {
    return tlStringEquals(tlStringAs(left), tlStringAs(right));
}

static tlHandle stringCmp(tlHandle left, tlHandle right) {
    return tlCOMPARE(tlStringCmp(tlStringAs(left), tlStringAs(right)));
}

static tlKind _tlStringKind = {
    .name = "String",
    .index = -11,
    .toString = stringtoString,
    .hash = stringHash,
    .equals = stringEquals,
    .cmp = stringCmp,
};

void string_init_first() {
    INIT_KIND(tlStringKind);
}

// TODO this one is likely better when implemented at the userlevel
//. "+"(other): concatenate the string and toString(other) together, returning a new string
static tlHandle _string_add(tlTask* task, tlArgs* args) {
    tlHandle lhs = tlArgsLhs(args);
    tlHandle rhs = tlArgsRhs(args);

    // at least one must be string, otherwise, why are we here?
    assert(tlStringIs(lhs) || tlStringIs(rhs));

    if (!tlStringIs(lhs)) lhs = tlStringFromCopy(tl_str(lhs), 0);
    if (!tlStringIs(rhs)) rhs = tlStringFromCopy(tl_str(rhs), 0);
    return tlStringCat(tlStringAs(lhs), tlStringAs(rhs));
}

//. "*"(n): returns a new string, with the string repeated n times
static tlHandle _string_mul(tlTask* task, tlArgs* args) {
    TL_TARGET(tlString, str);
    if (!tlNumberIs(tlArgsGet(args, 0))) return tlUndef();

    int times = tl_int(tlArgsGet(args, 0));
    if (times < 0) TL_THROW("String.* requires a positive number");

    int str_size = tlStringSize(str);
    if (str_size > 0 && times > (1024*1024*1024) / str_size) TL_THROW("String.* result too large");
    int size = str_size * times;
    if (size == 0) return tlStringEmpty();

    char* data = malloc_atomic(size + 1);
    const char* str_data = tlStringData(str);

    for (int i = 0; i < times; i++) {
        memcpy(data + i * str_size, str_data, str_size);
    }
    data[size] = 0;
    return tlStringFromTake(data, size);
}

void string_init() {
    tlClass* cls = tlCLASS("String", null,
    tlMETHODS(
        "toString", _string_toString,
        "toSym", _string_toSym,
        "intern", _string_intern,
        "isInterned", _string_isInterned,
        "size", _string_size,
        "byteSize", _string_bytes,
        "bytes", _string_toBytes,
        "hash", _string_hash,
        "startsWith", _string_startsWith,
        "endsWith", _string_endsWith,
        "find", _string_find,
        "get", _string_get,
        "call", _string_get,
        "code", _string_code,
        "lower", _string_lower,
        "upper", _string_upper,
        "slice", _string_slice,
        "cat", _string_cat,
        "escape", _string_escape,
        "trim", _string_trim,
        "reverse", _string_reverse,
        "times", null,
        "each", null,
        "map", null,
        "random", null,
        "split", null,
        "replace", null,
        "eval", null,
        "+", _string_add,
        "*", _string_mul,
        null
    ), tlMETHODS(
        "cat", _String_cat,
        null
    ));
    tlStringKind->cls = cls;
    tl_register_global("String", cls);

    _tl_emptyString = tlSTR("");
    for (int c = 0; c < 128; c++) {
        char buf[1] = { (char)c };
        _ascii_strings[c] = tlStringFromCopy(buf, 1);
    }
    _replacement_string = tlStringFromCopy("\xEF\xBF\xBD", 3);
    _utf8_locale = newlocale(LC_CTYPE_MASK, "C.UTF-8", (locale_t)0);
    if (!_utf8_locale) _utf8_locale = newlocale(LC_CTYPE_MASK, "en_US.UTF-8", (locale_t)0);
}

