// author: Onne Gorter, license: MIT (see license.txt)

// helpers for the immutable hashed collections, Set and Map
//
// Their elements are kept in the order they were added, in a data array (a Set has one handle per
// element, a Map two: key and value, the stride). Small ones are searched from the start; larger
// ones have an index after the data: a power of two slots, each the position of an element + 1,
// 0 when empty, probed linearly from the hash of an element.
//
// Elements compare by value: tlHandleEquals and tlHandleHash, so 1 and 1.0, or a String and the
// Sym with the same text, are the same element.

#ifndef _hashed_h_
#define _hashed_h_

#include "tl.h"

// up to this many elements, there is no index
#define HASHED_LINEAR 8

// the slots in the index for size elements, 0 if they need no index
static inline uint32_t hashed_len(uint32_t size) {
    if (size <= HASHED_LINEAR) return 0;
    uint32_t len = 16;
    while (len < size * 2) len *= 2;
    return len;
}

// the hash of a key; false if it cannot be hashed (a mutable value, or one holding one)
static inline bool hashed_hash(tlHandle key, uint32_t* hash, tlHandle* unhashable) {
    tlHandle bad = null;
    *hash = tlHandleHash(key, &bad);
    if (bad) {
        if (unhashable) *unhashable = bad;
        return false;
    }
    return true;
}

// the position of key among size elements in data, or -1
static inline int hashed_find(const tlHandle* data, int stride, uint32_t size, uint32_t len,
        const uint32_t* index, tlHandle key) {
    if (!len) {
        for (uint32_t i = 0; i < size; i++) {
            if (tlHandleEquals(data[i * stride], key)) return i;
        }
        return -1;
    }
    uint32_t hash;
    if (!hashed_hash(key, &hash, null)) return -1;
    uint32_t mask = len - 1;
    for (uint32_t s = hash & mask;; s = (s + 1) & mask) {
        uint32_t e = index[s];
        if (!e) return -1;
        if (tlHandleEquals(data[(e - 1) * stride], key)) return e - 1;
    }
}

// put the element at position at, with hash, in the index
static inline void hashed_insert(uint32_t len, uint32_t* index, uint32_t hash, uint32_t at) {
    uint32_t mask = len - 1;
    uint32_t s = hash & mask;
    while (index[s]) s = (s + 1) & mask;
    index[s] = at + 1;
}

// keep the first of each run of equal keys among n keys (key i at keys[i * stride]); writes the
// positions to keep, in order, to keep and returns how many; returns -1 if a key cannot be hashed
// last is set to, for each kept key, the position of the last key equal to it (a Map takes the
// value of that one)
static inline int hashed_unique(const tlHandle* keys, int stride, int n, int* keep, int* last,
        tlHandle* unhashable) {
    uint32_t len = hashed_len(n);
    uint32_t* index = len? calloc(len, sizeof(uint32_t)) : null;
    int count = 0;
    for (int i = 0; i < n; i++) {
        tlHandle key = keys[i * stride];
        uint32_t hash;
        if (!hashed_hash(key, &hash, unhashable)) return -1;
        int found = -1;
        if (!len) {
            for (int j = 0; j < count; j++) {
                if (tlHandleEquals(keys[keep[j] * stride], key)) { found = j; break; }
            }
        } else {
            uint32_t mask = len - 1;
            uint32_t s = hash & mask;
            for (;; s = (s + 1) & mask) {
                uint32_t e = index[s];
                if (!e) break;
                if (tlHandleEquals(keys[keep[e - 1] * stride], key)) { found = e - 1; break; }
            }
            if (found < 0) index[s] = count + 1;
        }
        if (found >= 0) {
            if (last) last[found] = i;
            continue;
        }
        if (last) last[count] = i;
        keep[count++] = i;
    }
    return count;
}

#endif
