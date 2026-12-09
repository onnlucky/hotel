// author: Onne Gorter, license: MIT (see license.txt)

// Bytes: an immutable list of bytes (the C type is still tlBin); and what it shares with
// MutableBytes (see mutablebytes.c): reading bytes from values, writing them as code, finding

#include "platform.h"
#include "bin.h"

#include "value.h"
#include "string.h"
#include "buffer.h"
#include "mutablebytes.h"

tlKind* tlBinKind;

static tlBin* _tl_emptyBin;

tlBin* tlBinEmpty() { return _tl_emptyBin; }

tlBin* tlBinNew(int len) {
    assert(len >= 0);
    tlBin* bin = tlAlloc(tlBinKind, sizeof(tlBin));
    char* data = malloc_atomic(len + 1);
    memset(data, 0, len + 1);
    bin->len = len;
    bin->data = data;
    return bin;
}

tlBin* tlBinFromCopy(const char* s, int len) {
    assert(len >= 0);

    char* data = malloc_atomic(len + 1);
    memcpy(data, s, len);
    data[len] = 0;
    tlBin* bin = tlAlloc(tlBinKind, sizeof(tlBin));
    bin->len = len;
    bin->data = data;
    return bin;
}

tlBin* tlBinFromTake(const char* s, int len) {
    assert(len >= 0);
    tlBin* bin = tlAlloc(tlBinKind, sizeof(tlBin));
    bin->len = len;
    bin->data = s;
    return bin;
}

tlBin* tlBinFromBufferTake(tlBuffer* buf) {
    int len = tlBufferSize(buf);
    const char* s = tlBufferTakeData(buf);
    return tlBinFromTake(s, len);
}

const char* tlBinData(tlBin *bin) {
    assert(tlBinIs(bin));
    return bin->data;
}

int tlBinSize(tlBin* bin) {
    assert(tlBinIs(bin));
    return bin->len;
}
int tlBinGet(tlBin* bin, int at) {
     if (at < 0 || at >= tlBinSize(bin)) return -1;
     return bin->data[at] & 0xFF;
}

void tlBinSet_(tlBin* bin, int at, char byte) {
    assert(at >= 0 && at < bin->len);
    assert(bin->data[at] == 0);
    ((char*)bin->data)[at] = byte;
}

tlBin* tlBinCat(tlBin* b1, tlBin* b2) {
    int b1s = tlBinSize(b1);
    if (b1s == 0) return b2;
    int b2s = tlBinSize(b2);
    if (b2s == 0) return b1;

    char* data = malloc_atomic(b1s + b2s + 1);
    memcpy(data, tlBinData(b1), b1s);
    memcpy(data + b1s, tlBinData(b2), b2s);
    data[b1s + b2s] = 0;
    return tlBinFromTake(data, b1s + b2s);
}

tlBin* tlBinSub(tlBin* from, int offset, int len) {
    if (tlBinSize(from) == len) return from;
    if (len == 0) return tlBinEmpty();

    assert(len > 0);
    assert(offset >= 0);
    assert(offset + len <= tlBinSize(from));

    char* data = malloc_atomic(len + 1);
    memcpy(data, from->data + offset, len);
    data[len] = 0;

    return tlBinFromTake(data, len);
}

// ---- shared by Bytes and MutableBytes ----

// the bytes of a Bytes or MutableBytes, false for other values
bool tlBytesData(tlHandle v, const uint8_t** data, int* len) {
    if (tlBinIs(v)) {
        *data = (const uint8_t*)tlBinAs(v)->data; *len = tlBinAs(v)->len;
        return true;
    }
    if (tlMutableBytesIs(v)) {
        *data = tlMutableBytesData(tlMutableBytesAs(v)); *len = tlMutableBytesSize(tlMutableBytesAs(v));
        return true;
    }
    return false;
}

// the byte a number is, or -1 when it is no whole number from 0 to 255
int tlByteOf(tlHandle v) {
    if (tlIntIs(v)) {
        intptr_t n = tlIntToInt(v);
        return (n >= 0 && n <= 255)? (int)n : -1;
    }
    if (tlNumberIs(v)) {
        double d = tl_double(v);
        if (d >= 0 && d <= 255 && d == (int)d) return (int)d;
    }
    return -1;
}

// all bytes of values, appended to buf: numbers from 0 to 255, Strings as utf8, Bytes,
// MutableBytes, Buffers (read empty) and lists of those; null adds nothing; on a value that is
// none of these, returns false with *error set
bool tlBytesWrite(tlBuffer* buf, tlHandle v, const char** error) {
    const char* err = null;
    buffer_write_object(buf, v, &err);
    if (err) { *error = err; return false; }
    return true;
}

static bool isTextByte(uint8_t c) {
    return (c >= 0x20 && c < 0x7F) || c == '\n' || c == '\t' || c == '\r';
}

// bytes written as hotel code, `Bytes(0x01, "text\n", 0xFF)`: a run of 4 or more printable ascii
// characters is written as text, as are all bytes when all are; past max characters it ends with
// `...)`
tlString* tlBytesCode(const uint8_t* d, int len, int max) {
    tlBuffer* buf = tlBufferNew();
    tlBufferWrite(buf, "Bytes(", 6);
    int i = 0;
    while (i < len) {
        if (tlBufferSize(buf) > max) {
            tlBufferWrite(buf, "...", 3);
            break;
        }
        if (i > 0) tlBufferWrite(buf, ", ", 2);
        int j = i;
        while (j < len && isTextByte(d[j])) j++;
        if (j - i >= 4 || (i == 0 && j == len)) {
            tlBufferWrite(buf, "\"", 1);
            for (int k = i; k < j && tlBufferSize(buf) <= max; k++) {
                uint8_t c = d[k];
                switch (c) {
                    case '"': tlBufferWrite(buf, "\\\"", 2); break;
                    case '\\': tlBufferWrite(buf, "\\\\", 2); break;
                    case '$': tlBufferWrite(buf, "\\$", 2); break;
                    case '\n': tlBufferWrite(buf, "\\n", 2); break;
                    case '\t': tlBufferWrite(buf, "\\t", 2); break;
                    case '\r': tlBufferWrite(buf, "\\r", 2); break;
                    default: tlBufferWriteByte(buf, c);
                }
            }
            tlBufferWrite(buf, "\"", 1);
            i = j;
            continue;
        }
        char hex[8];
        snprintf(hex, sizeof(hex), "0x%02X", d[i]);
        tlBufferWrite(buf, hex, 4);
        i += 1;
    }
    tlBufferWrite(buf, ")", 1);
    return tlStringFromCopy(tlBufferData(buf), tlBufferSize(buf));
}

// the bytes to look for: a byte, or the bytes of a String, Bytes or MutableBytes; false if v is none
static bool needleOf(tlHandle v, uint8_t* byte, const uint8_t** data, int* len) {
    int b = tlByteOf(v);
    if (b >= 0) { *byte = b; *data = byte; *len = 1; return true; }
    if (tlStringIs(v)) {
        *data = (const uint8_t*)tlStringData(tlStringAs(v)); *len = tlStringSize(tlStringAs(v));
        return true;
    }
    return tlBytesData(v, data, len);
}

#define TARGET_BYTES(d, len) \
    const uint8_t* d; int len; \
    if (!tlBytesData(tlArgsTarget(args), &d, &len)) TL_THROW("expected Bytes, not %s", tl_preview(tlArgsTarget(args)));

//. size: the number of bytes
tlHandle _bytes_size(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    return tlINT(len);
}

//. get(at, default): the byte at position #at, a number from 0 to 255; #default (or undefined)
//. when there is none; also `b[at]`, `b[-1]` is the last
tlHandle _bytes_get(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    int at = at_offset(tlArgsGet(args, 0), len);
    if (at < 0) {
        if (tlArgsSize(args) > 1) return tlArgsGet(args, 1);
        return tlUndef();
    }
    return tlINT(d[at]);
}

//. slice(from, to): the bytes from position #from to #to (inclusive) as #Bytes; also `b[2:4]`
tlHandle _bytes_slice(tlTask* task, tlArgs* args) {
    tlHandle target = tlArgsTarget(args);
    TARGET_BYTES(d, len);
    int first = tl_int_or(tlArgsGet(args, 0), 1);
    int last = tl_int_or(tlArgsGet(args, 1), -1);
    int offset;
    int n = sub_offset(first, last, len, &offset);
    if (tlBinIs(target)) return tlBinSub(tlBinAs(target), offset, n);
    return tlBinFromCopy((const char*)d + offset, n);
}

//. find(bytes, from): the position where #bytes (a byte, String, Bytes or MutableBytes) first is,
//. or null; [from] start looking at this position
//. > Bytes("a\r\nb").find("\r\n") == 2
tlHandle _bytes_find(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    uint8_t byte; const uint8_t* needle; int nlen;
    if (!needleOf(tlArgsGet(args, 0), &byte, &needle, &nlen)) {
        TL_THROW("find: expected a byte (0 to 255), String or Bytes, not %s", tl_preview(tlArgsGet(args, 0)));
    }
    tlHandle vfrom = tlArgsGetNamed(args, tlSYM("from"));
    if (!vfrom) vfrom = tlArgsGet(args, 1);
    int from = at_offset_min(vfrom, len);
    if (from < 0) from = 0;
    for (int at = from; at + nlen <= len; at++) {
        if (!memcmp(d + at, needle, nlen)) return tlINT(at + 1);
    }
    return tlNull;
}

//. startsWith(bytes): true when these bytes begin with #bytes (a byte, String or Bytes)
tlHandle _bytes_startsWith(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    uint8_t byte; const uint8_t* needle; int nlen;
    if (!needleOf(tlArgsGet(args, 0), &byte, &needle, &nlen)) TL_THROW("startsWith: expected a byte, String or Bytes");
    return tlBOOL(nlen <= len && !memcmp(d, needle, nlen));
}

//. endsWith(bytes): true when these bytes end with #bytes (a byte, String or Bytes)
tlHandle _bytes_endsWith(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    uint8_t byte; const uint8_t* needle; int nlen;
    if (!needleOf(tlArgsGet(args, 0), &byte, &needle, &nlen)) TL_THROW("endsWith: expected a byte, String or Bytes");
    return tlBOOL(nlen <= len && !memcmp(d + len - nlen, needle, nlen));
}

//. reverse: the bytes in reverse order, as #Bytes
tlHandle _bytes_reverse(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    char* data = malloc_atomic(len + 1);
    for (int i = 0; i < len; i++) data[i] = d[len - 1 - i];
    data[len] = 0;
    return tlBinFromTake(data, len);
}

//. toList: the bytes as a #List of numbers
tlHandle _bytes_toList(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    tlList* list = tlListNew(len);
    for (int i = 0; i < len; i++) tlListSet_(list, i, tlINT(d[i]));
    return list;
}

//. toBytes: the bytes as (immutable) #Bytes
tlHandle _bytes_toBytes(tlTask* task, tlArgs* args) {
    tlHandle target = tlArgsTarget(args);
    if (tlBinIs(target)) return target;
    TARGET_BYTES(d, len);
    return tlBinFromCopy((const char*)d, len);
}

//. mutable: a new #MutableBytes with these bytes
tlHandle _bytes_mutable(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    return tlMutableBytesFrom(d, len);
}

//. toHex: the bytes as a #String of hex digits, two for each byte: `Bytes(1, 255).toHex == "01ff"`
tlHandle _bytes_toHex(tlTask* task, tlArgs* args) {
    static const char hexchars[] = "0123456789abcdef";
    TARGET_BYTES(d, len);
    char* buf = malloc_atomic(len * 2 + 1);
    for (int i = 0; i < len; i++) {
        buf[i * 2 + 0] = hexchars[d[i] >> 4];
        buf[i * 2 + 1] = hexchars[d[i] & 0x0F];
    }
    buf[len * 2] = 0;
    return tlStringFromTake(buf, len * 2);
}

//. toString: the bytes written as code, `Bytes(0x01, "text")`; to read them as text, use `String(b)`
tlHandle _bytes_toString(tlTask* task, tlArgs* args) {
    TARGET_BYTES(d, len);
    return tlBytesCode(d, len, INT32_MAX);
}

// _bytes_text(bytes): the bytes read as utf8 text, each invalid part as U+FFFD; String(bytes) uses it
static tlHandle _bytes_text(tlTask* task, tlArgs* args) {
    const uint8_t* d; int len;
    if (!tlBytesData(tlArgsGet(args, 0), &d, &len)) TL_THROW("expected Bytes");
    char* into = null;
    int written = 0; int chars = 0;
    process_utf8((const char*)d, len, true, &into, &written, &chars);
    tlString* str = tlStringFromTake(into, written);
    str->chars = chars;
    return str;
}

//. object Bytes: an immutable list of bytes, numbers from 0 to 255, compared by value
//. `Bytes(0x48, "i", [1, 2])` takes numbers, text (as utf8), lists and other bytes; `"€".bytes`
//. gives the bytes of a #String, and `String(b)` reads bytes as utf8 text; `b[1]` is the first byte,
//. `b[2:3]` a slice; `.mutable` gives a #MutableBytes. `Bin` is its old name, deprecated.
//. > Bytes(0xE2, 0x82, 0xAC) == "€".bytes
//. > String(Bytes(104, 105)) == "hi"

//. Bytes(*values): the bytes of all values: numbers from 0 to 255, Strings (as utf8), Bytes,
//. MutableBytes, Buffers and lists of those; nulls add nothing
static tlHandle _Bytes_new(tlTask* task, tlArgs* args) {
    tlBuffer* buf = tlBufferNew();
    const char* error = null;
    for (int i = 0; i < tlArgsSize(args); i++) {
        if (!tlBytesWrite(buf, tlArgsGet(args, i), &error)) TL_THROW("Bytes: %s", error);
    }
    if (tlBufferSize(buf) == 0) return tlBinEmpty();
    return tlBinFromCopy(tlBufferData(buf), tlBufferSize(buf));
}

//. Bytes.mutable(*values): a new #MutableBytes with the bytes of all values, as Bytes() takes them
static tlHandle _Bytes_mutable(tlTask* task, tlArgs* args) {
    tlBuffer* buf = tlBufferNew();
    const char* error = null;
    for (int i = 0; i < tlArgsSize(args); i++) {
        if (!tlBytesWrite(buf, tlArgsGet(args, i), &error)) TL_THROW("Bytes.mutable: %s", error);
    }
    return tlMutableBytesFrom((const uint8_t*)tlBufferData(buf), tlBufferSize(buf));
}

static const char* bintoString(tlHandle v, char* buf, int size) {
    tlBin* bin = tlBinAs(v);
    tlString* code = tlBytesCode((const uint8_t*)bin->data, bin->len, size - 8);
    snprintf(buf, size, "%s", tlStringData(code));
    return buf;
}
static unsigned int binHash(tlHandle v, tlHandle* unhashable) {
    return tlStringHash((tlString*)v);
}
static int binEquals(tlHandle left, tlHandle right) {
    return tlStringEquals((tlString*)left, (tlString*)right);
}
static tlHandle binCmp(tlHandle left, tlHandle right) {
    return tlCOMPARE(tlStringCmp((tlString*)left, (tlString*)right));
}

void bin_init() {
    tlClass* cls = tlCLASS("Bytes", tlNATIVE(_Bytes_new, "Bytes"),
        tlMETHODS(BYTES_SHARED_METHODS, null),
        tlMETHODS(
            "mutable", _Bytes_mutable,
            null
        ));
    tlKind _tlBinKind = {
        .name = "Bytes",
        .toString = bintoString,
        .hash = binHash,
        .equals = binEquals,
        .cmp = binCmp,
        .cls = cls,
    };
    INIT_KIND(tlBinKind);

    char buf[0];
    _tl_emptyBin = tlBinFromCopy(buf, 0);

    tl_register_global("Bytes", cls);
    tl_register_global("Bin", cls); // deprecated name
    tl_register_global("_bytes_text", tlNATIVE(_bytes_text, "_bytes_text"));
}
