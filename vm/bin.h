#ifndef _bin_h_
#define _bin_h_

#include "tl.h"

struct tlBin {
    tlHead head;
    bool interned; // same as string; TODO remove, but for binEquals
    unsigned int hash;
    unsigned int len;
    unsigned int chars; // same as string; TODO remobe, but for binEquals
    const char* data;
};

tlBin* tlBinCat(tlBin* b1, tlBin* b2);
tlBin* tlBinFromTake(const char* s, int len);
tlString* tlBytesCode(const uint8_t* d, int len, int max);

tlHandle _bytes_size(tlTask* task, tlArgs* args);
tlHandle _bytes_get(tlTask* task, tlArgs* args);
tlHandle _bytes_slice(tlTask* task, tlArgs* args);
tlHandle _bytes_find(tlTask* task, tlArgs* args);
tlHandle _bytes_startsWith(tlTask* task, tlArgs* args);
tlHandle _bytes_endsWith(tlTask* task, tlArgs* args);
tlHandle _bytes_reverse(tlTask* task, tlArgs* args);
tlHandle _bytes_toList(tlTask* task, tlArgs* args);
tlHandle _bytes_toBytes(tlTask* task, tlArgs* args);
tlHandle _bytes_mutable(tlTask* task, tlArgs* args);
tlHandle _bytes_toHex(tlTask* task, tlArgs* args);
tlHandle _bytes_toString(tlTask* task, tlArgs* args);

// the methods Bytes and MutableBytes share, for tlMETHODS; the ones set to null are in init.tl
#define BYTES_SHARED_METHODS \
    "size", _bytes_size, \
    "get", _bytes_get, \
    "call", _bytes_get, \
    "slice", _bytes_slice, \
    "find", _bytes_find, \
    "startsWith", _bytes_startsWith, \
    "endsWith", _bytes_endsWith, \
    "reverse", _bytes_reverse, \
    "toList", _bytes_toList, \
    "toBytes", _bytes_toBytes, \
    "mutable", _bytes_mutable, \
    "toHex", _bytes_toHex, \
    "toString", _bytes_toString, \
    "each", null, \
    "map", null, \
    "reduce", null, \
    "random", null, \
    "any", null, \
    "all", null, \
    "count", null, \
    "isEmpty", null, \
    "indexOf", null

void bin_init();

#endif
