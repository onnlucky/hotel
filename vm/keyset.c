// author: Onne Gorter, license: MIT (see license.txt)

// a set of symbols, sorted by pointer: the keys of an Object; internal to the vm

#include "keyset.h"

#include "platform.h"
#include "value.h"

static tlKeySet* _tl_set_empty;

tlKeySet* tlKeySetEmpty() {
    assert(_tl_set_empty);
    return _tl_set_empty;
}

int tlKeySetSize(tlKeySet* set) {
    assert(tlKeySetIs(set));
    return set->size;
}

void tlKeySetAssert(tlKeySet* set) {
#ifdef HAVE_ASSERT
    assert(tlKeySetIs(set));
    int size = tlKeySetSize(set);
    intptr_t v1 = 0; intptr_t v2 = 0;
    for (int i = 0; i < size; i++) {
        v1 = (intptr_t)set->data[i];
        assert(v1 < v2 || !v2);
        if (v1) v2 = v1;
    }
#endif
}

tlKeySet* tlKeySetNew(int size) {
    tlKeySet* set = tlAlloc(tlKeySetKind, sizeof(tlKeySet) + sizeof(tlHandle) * size);
    set->size = size;
    return set;
}

tlKeySet* tlKeySetFromList(tlList* list) {
    tlKeySet* set = tlKeySetNew(tlListSize(list));
    for (int i = 0; i < tlListSize(list); i++) {
        tlSym e = tlSymAs(tlListGet(list, i));
        tlKeySetAdd_(set, e);
    }
    tlKeySetAssert(set);
    return set;
}

tlKeySet* tlKeySetFromArrayOrdered(tlArray* array) {
    tlKeySet* set = tlKeySetNew(tlArraySize(array));
    for (int i = 0; i < tlArraySize(array); i++) {
        set->data[i] = tlArrayGet(array, i);
    }
    tlKeySetAssert(set);
    return set;
}

tlHandle tlKeySetGet(tlKeySet* set, int at) {
    if (at < 0 || at >= tlKeySetSize(set)) return null;
    return set->data[at];
}

tlKeySet* tlKeySetCopy(tlKeySet* set, int size) {
    assert(tlKeySetIs(set));
    assert(size >= 0 || size == -1);
    trace("%d", size);

    int osize = tlKeySetSize(set);
    if (size == -1) size = osize;

    if (size == 0) return _tl_set_empty;

    tlKeySet* nset = tlKeySetNew(size);

    if (osize > size) osize = size;
    memcpy(nset->data, set->data, sizeof(tlHandle) * osize);
    tlKeySetAssert(nset);
    return nset;
}

int tlKeySetIndexof2(tlKeySet* set, tlHandle key) {
    //tlKeySetAssert(set);
    int size = tlKeySetSize(set);
    if (key == null || size == 0) return -1;

    int min = 0, max = size - 1;
    do {
        int mid = (min + max) / 2;
        if (set->data[mid] > key) min = mid + 1; else max = mid;
    } while (min < max);
    if (min != max) return -1;
    return min;
}

int tlKeySetIndexof(tlKeySet* set, tlHandle key) {
    if (tlStringIs(key)) key = tlSymFromString(key);
    int at = tlKeySetIndexof2(set, key);
    if (at < 0 || set->data[at] != key) return -1;
    return at;
}

tlKeySet* tlKeySetAdd(tlKeySet* set, tlHandle key, int* at) {
    trace();
    if (tlStringIs(key)) key = tlSymFromString(key);
    *at = tlKeySetIndexof(set, key);
    if (key == null || *at >= 0) return set;

    trace("adding key: %s", tl_str(key));
    int size = tlKeySetSize(set);
    tlKeySet* nset = tlKeySetNew(size + 1);

    int i = 0;
    for (; i < size && set->data[i] > key; i++) nset->data[i] = set->data[i];
    *at = i;
    nset->data[i] = key;
    for (; i < size; i++) nset->data[i + 1] = set->data[i];

    //set_assert(nset);
    return nset;
}

tlKeySet* tlKeySetDel(tlKeySet* set, tlSym key, int* at) {
    *at = tlKeySetIndexof(set, key);
    if (*at < 0) return set;

    int size = tlKeySetSize(set);
    tlKeySet* nset = tlKeySetNew(size - 1);

    int i = 0;
    for (; i < *at; i++) nset->data[i] = set->data[i];
    i++;
    for (; i < size; i++) nset->data[i - 1] = set->data[i];
    //set_assert(nset);
    return nset;
}

int tlKeySetAdd_(tlKeySet* set, tlHandle key) {
    int size = tlKeySetSize(set);
    if (tlStringIs(key)) key = tlSymFromString(key);
    int at = tlKeySetIndexof2(set, key);
    assert(at >= 0 && at < size);
    trace("adding key: %s", tl_str(key));
    if (set->data[at] == key) return at;
    assert(!set->data[size - 1]);
    for (int i = size - 2; i >= at; i--) set->data[i + 1] = set->data[i];
    set->data[at] = key;
    //set_assert(set);
    return at;
}

tlKeySet* tlKeySetIntersect(tlKeySet* set, tlKeySet* set2) {
    tlArray* res = tlArrayNew();
    int i = 0;
    int j = 0;
    while (true) {
        if (i >= set->size) return tlKeySetFromArrayOrdered(res);
        if (j >= set2->size) return tlKeySetFromArrayOrdered(res);
        tlHandle k = set->data[i];
        tlHandle l = set2->data[j];
        if (k == l) {
            tlArrayAdd(res, k);
            i++; j++;
        } else if (k < l) {
            j++;
        } else {
            i++;
        }
    }
}

bool tlKeySetIntersects(tlKeySet* set, tlKeySet* set2) {
    int i = 0;
    int j = 0;
    while (true) {
        if (i >= set->size) return false;
        if (j >= set2->size) return false;
        tlHandle k = set->data[i];
        tlHandle l = set2->data[j];
        if (k == l) {
            return true;
        } else if (k < l) {
            j++;
        } else {
            i++;
        }
    }
}

tlKeySet* tlKeySetUnion(tlKeySet* s1, tlKeySet* s2) {
    tlArray* res = tlArrayNew();
    int i = 0;
    int j = 0;
    while (true) {
        tlHandle k = i < s1->size? s1->data[i] : 0;
        tlHandle l = j < s2->size? s2->data[j] : 0;
        if (k == l) {
            if (k == 0) return tlKeySetFromArrayOrdered(res);
            tlArrayAdd(res, k);
            i++; j++;
        } else if (k > l) {
            tlArrayAdd(res, k);
            i++;
        } else {
            tlArrayAdd(res, l);
            j++;
        }
    }
}

static const char* keysettoString(tlHandle v, char* buf, int size) {
    snprintf(buf, size, "<KeySet@%p %d>", v, tlKeySetSize(tlKeySetAs(v))); return buf;
}

// the keys of an Object, internal to the vm: a hotel Set is in set.c
static tlKind _tlKeySetKind = {
    .name = "KeySet",
    .toString = keysettoString
};
tlKind* tlKeySetKind;

void keyset_init_first() {
    INIT_KIND(tlKeySetKind);
}

void keyset_init() {
    _tl_set_empty = tlKeySetNew(0);
}
