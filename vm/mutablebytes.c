// author: Onne Gorter, license: MIT (see license.txt)

// MutableBytes: bytes that can change, compared by identity, like a MutableList of bytes

#include "platform.h"
#include "mutablebytes.h"

#include "value.h"
#include "bin.h"
#include "buffer.h"
#include "journal.h"

tlKind* tlMutableBytesKind;

struct tlMutableBytes {
    tlLock lock;
    intptr_t size;
    intptr_t alloc;
    uint8_t* data;
    intptr_t epoch; // see journal.h
    intptr_t version; // counts the changes, see tlMutableVersion
};

static tlMutableBytes* mbNew() {
    tlMutableBytes* mb = tlAlloc(tlMutableBytesKind, sizeof(tlMutableBytes));
    mb->epoch = tlJournalEpochNow;
    return mb;
}

const uint8_t* tlMutableBytesData(tlMutableBytes* mb) { return mb->data; }
int tlMutableBytesSize(tlMutableBytes* mb) { return (int)mb->size; }
intptr_t tlMutableBytesVersion(tlMutableBytes* mb) { return mb->version; }
void tlMutableBytesJournalExempt(tlMutableBytes* mb) { mb->epoch = INTPTR_MAX; }

static void mbReserve(tlMutableBytes* mb, intptr_t size) {
    if (size <= mb->alloc) return;
    intptr_t alloc = mb->alloc? mb->alloc : 16;
    while (alloc < size) alloc *= 2;
    uint8_t* data = malloc_atomic(alloc);
    if (mb->size) memcpy(data, mb->data, mb->size);
    mb->data = data;
    mb->alloc = alloc;
}

static void mbInsert(tlMutableBytes* mb, intptr_t at, const uint8_t* d, intptr_t len) {
    assert(at >= 0 && at <= mb->size);
    if (len <= 0) return;
    mbReserve(mb, mb->size + len);
    memmove(mb->data + at + len, mb->data + at, mb->size - at);
    memcpy(mb->data + at, d, len);
    mb->size += len;
}

static void mbRemove(tlMutableBytes* mb, intptr_t at, intptr_t len) {
    assert(at >= 0 && len >= 0 && at + len <= mb->size);
    memmove(mb->data + at, mb->data + at + len, mb->size - at - len);
    mb->size -= len;
}

tlMutableBytes* tlMutableBytesFrom(const uint8_t* d, int len) {
    tlMutableBytes* mb = mbNew();
    mbInsert(mb, 0, d, len);
    return mb;
}

static void mbRestore(tlJournalEntry* entry) {
    tlMutableBytes* mb = tlMutableBytesAs(entry->obj);
    mb->data = entry->data;
    mb->size = entry->a;
    mb->alloc = entry->b;
    mb->epoch = entry->epoch;
    mb->version += 1;
}

// called before changing mb: if the task has a journal, keep the current bytes in it, and let mb
// continue on a copy; returns false (and throws) when the task may not change it
static bool mbRecord(tlTask* task, tlMutableBytes* mb) {
    if (tlJournalRefuses(task, mb->epoch)) { tlJournalRefuse(task); return false; }
    mb->version += 1;
    intptr_t epoch = mb->epoch;
    tlJournal* journal = tlJournalFor(task, &mb->epoch);
    if (!journal) return true;
    uint8_t* copy = null;
    if (mb->alloc) {
        copy = malloc_atomic(mb->alloc);
        memcpy(copy, mb->data, mb->size);
    }
    tlJournalAdd(journal, mbRestore, mb, epoch, mb->data, mb->size, mb->alloc);
    mb->data = copy;
    return true;
}

// the bytes of the arguments from #from on, as Bytes() takes them; null after throwing
static tlBuffer* bytesOfArgs(tlTask* task, tlArgs* args, int from, const char* name) {
    tlBuffer* buf = tlBufferNew();
    const char* error = null;
    for (int i = from; i < tlArgsSize(args); i++) {
        if (!tlBytesWrite(buf, tlArgsGet(args, i), &error)) {
            TL_THROW_NORETURN("%s: %s", name, error);
            return null;
        }
    }
    return buf;
}

#define TARGET tlMutableBytes* mb = tlMutableBytesAs(tlArgsTarget(args))

//. object MutableBytes: bytes that can change, made by `Bytes.mutable(1, 2)` or `bytes.mutable`;
//. compared by identity, like a #MutableList; `b[1] = 0xFF` sets a byte, #add adds bytes at the end
//. methods it shares with #Bytes give #Bytes (`slice`, `reverse`); `toBytes` gives all of them

//. set(at, byte): set the byte at position #at (a number from 0 to 255); past the end it grows
//. with zeros; also `b[at] = byte`; returns the bytes
static tlHandle _mb_set(tlTask* task, tlArgs* args) {
    TARGET;
    int at = at_offset_raw(tlArgsGet(args, 0));
    if (at < 0) at = at_offset(tlArgsGet(args, 0), (int)mb->size);
    if (at < 0) TL_THROW("set: no position %s in %d bytes", tl_preview(tlArgsGet(args, 0)), (int)mb->size);
    int byte = tlByteOf(tlArgsGet(args, 1));
    if (byte < 0) TL_THROW("set: a byte is a whole number from 0 to 255, not %s", tl_preview(tlArgsGet(args, 1)));
    if (!mbRecord(task, mb)) return null;
    if (at >= mb->size) {
        mbReserve(mb, at + 1);
        memset(mb->data + mb->size, 0, at + 1 - mb->size);
        mb->size = at + 1;
    }
    mb->data[at] = byte;
    return mb;
}

//. add(*values): add the bytes of the values at the end (numbers from 0 to 255, Strings as utf8,
//. Bytes, lists of those); returns the bytes
//. > Bytes.mutable().add(104, "i").toBytes == Bytes("hi")
static tlHandle _mb_add(tlTask* task, tlArgs* args) {
    TARGET;
    tlBuffer* buf = bytesOfArgs(task, args, 0, "add");
    if (!buf) return null;
    if (!mbRecord(task, mb)) return null;
    mbInsert(mb, mb->size, (const uint8_t*)tlBufferData(buf), tlBufferSize(buf));
    return mb;
}

//. insert(at, *values): insert the bytes of the values before position #at; past the end adds them
//. at the end; returns the bytes
static tlHandle _mb_insert(tlTask* task, tlArgs* args) {
    TARGET;
    int at = at_offset_raw(tlArgsGet(args, 0));
    if (at < 0) at = at_offset(tlArgsGet(args, 0), (int)mb->size);
    if (at < 0) TL_THROW("insert: no position %s in %d bytes", tl_preview(tlArgsGet(args, 0)), (int)mb->size);
    if (at > mb->size) at = (int)mb->size;
    tlBuffer* buf = bytesOfArgs(task, args, 1, "insert");
    if (!buf) return null;
    if (!mbRecord(task, mb)) return null;
    mbInsert(mb, at, (const uint8_t*)tlBufferData(buf), tlBufferSize(buf));
    return mb;
}

//. remove(at): remove the byte at position #at and return it; undefined if there is none
static tlHandle _mb_remove(tlTask* task, tlArgs* args) {
    TARGET;
    if (!tlArgsGet(args, 0)) TL_THROW("remove(at) needs a position");
    int at = at_offset(tlArgsGet(args, 0), (int)mb->size);
    if (at < 0) return tlUndef();
    if (!mbRecord(task, mb)) return null;
    int byte = mb->data[at];
    mbRemove(mb, at, 1);
    return tlINT(byte);
}

//. splice(from, to, *values): replace the bytes from position #from to #to (inclusive) by the bytes
//. of the values, or remove them when there are none; returns the bytes
//. > b = Bytes.mutable("hello"); b.splice(2, 4, "ipp"); String(b) == "hippo"
static tlHandle _mb_splice(tlTask* task, tlArgs* args) {
    TARGET;
    int from = at_offset_min(tlArgsGet(args, 0), (int)mb->size);
    if (from < 0) TL_THROW("splice: expected a position from");
    int to = at_offset_max(tlArgsGet(args, 1), (int)mb->size);
    if (to < 0) TL_THROW("splice: expected a position to");
    if (from > to) { int tmp = to; to = from; from = tmp; }
    tlBuffer* buf = bytesOfArgs(task, args, 2, "splice");
    if (!buf) return null;
    if (!mbRecord(task, mb)) return null;
    mbRemove(mb, from, to - from);
    mbInsert(mb, from, (const uint8_t*)tlBufferData(buf), tlBufferSize(buf));
    return mb;
}

//. pop: remove the last byte and return it; undefined when empty
static tlHandle _mb_pop(tlTask* task, tlArgs* args) {
    TARGET;
    if (mb->size == 0) return tlUndef();
    if (!mbRecord(task, mb)) return null;
    mb->size -= 1;
    return tlINT(mb->data[mb->size]);
}

//. clear: remove all bytes; returns the bytes
static tlHandle _mb_clear(tlTask* task, tlArgs* args) {
    TARGET;
    if (!mbRecord(task, mb)) return null;
    mb->size = 0;
    return mb;
}

//. reverseInPlace: reverse the order of the bytes; returns the bytes
static tlHandle _mb_reverseInPlace(tlTask* task, tlArgs* args) {
    TARGET;
    if (!mbRecord(task, mb)) return null;
    for (intptr_t i = 0; i < mb->size / 2; i++) {
        uint8_t tmp = mb->data[i];
        mb->data[i] = mb->data[mb->size - 1 - i];
        mb->data[mb->size - 1 - i] = tmp;
    }
    return mb;
}

static const char* mbtoString(tlHandle v, char* buf, int size) {
    tlMutableBytes* mb = tlMutableBytesAs(v);
    tlString* code = tlBytesCode(mb->data, (int)mb->size, size - 8);
    snprintf(buf, size, "%s", tlStringData(code));
    return buf;
}

void mutablebytes_init() {
    tlClass* cls = tlCLASS("MutableBytes", null,
        tlMETHODS(
            BYTES_SHARED_METHODS,
            "set", _mb_set,
            "add", _mb_add,
            "insert", _mb_insert,
            "remove", _mb_remove,
            "splice", _mb_splice,
            "pop", _mb_pop,
            "clear", _mb_clear,
            "reverseInPlace", _mb_reverseInPlace,
            null
        ), null);
    tlKind _tlMutableBytesKind = {
        .name = "MutableBytes",
        .locked = true,
        .toString = mbtoString,
        .cls = cls,
    };
    INIT_KIND(tlMutableBytesKind);
    tl_register_global("MutableBytes", cls);
}
