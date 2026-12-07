// author: Onne Gorter, license: MIT (see license.txt)

// an immutable set of values: kept in the order they were added, compared by value (see hashed.h)

#include "platform.h"
#include "set.h"
#include "hashed.h"

#include "value.h"
#include "mutableset.h"

tlKind* tlSetKind;

tlHandle _Set_mutable(tlTask* task, tlArgs* args); // in mutableset.c
tlHandle _set_mutable(tlTask* task, tlArgs* args);
static tlSet* _tl_set_empty;

static uint32_t* setIndex(tlSet* set) {
    return (uint32_t*)&set->data[set->size];
}

tlSet* tlSetEmpty() {
    return _tl_set_empty;
}

int tlSetSize(tlSet* set) {
    return set->size;
}

tlHandle tlSetGet(tlSet* set, int at) {
    if (at < 0 || at >= set->size) return null;
    return set->data[at];
}

int tlSetIndexof(tlSet* set, tlHandle v) {
    return hashed_find(set->data, 1, set->size, set->len, setIndex(set), v);
}

bool tlSetHas(tlSet* set, tlHandle v) {
    return tlSetIndexof(set, v) >= 0;
}

// a set of the n elements, all different and hashable
static tlSet* setNew(const tlHandle* elements, int n) {
    if (n == 0 && _tl_set_empty) return _tl_set_empty;
    uint32_t len = hashed_len(n);
    tlSet* set = tlAlloc(tlSetKind, sizeof(tlSet) + sizeof(tlHandle) * n + sizeof(uint32_t) * len);
    set->size = n;
    set->len = len;
    memcpy(set->data, elements, sizeof(tlHandle) * n);
    if (len) {
        uint32_t* index = setIndex(set);
        for (int i = 0; i < n; i++) {
            uint32_t hash;
            hashed_hash(set->data[i], &hash, null);
            hashed_insert(len, index, hash, i);
        }
    }
    return set;
}

// a set of the n elements, the first of equal ones kept; null if one cannot be hashed, it is then
// set in unhashable
tlSet* tlSetFrom(const tlHandle* elements, int n, tlHandle* unhashable) {
    if (n == 0) return _tl_set_empty;
    int* keep = malloc(sizeof(int) * n);
    int count = hashed_unique(elements, 1, n, keep, null, unhashable);
    if (count < 0) return null;
    if (count == n) return setNew(elements, n);
    tlHandle* unique = malloc(sizeof(tlHandle) * count);
    for (int i = 0; i < count; i++) unique[i] = elements[keep[i]];
    return setNew(unique, count);
}

tlSet* tlSetFromList(tlList* list, tlHandle* unhashable) {
    int n = tlListSize(list);
    tlHandle* elements = malloc(sizeof(tlHandle) * (n + 1));
    for (int i = 0; i < n; i++) elements[i] = tlListGet(list, i);
    return tlSetFrom(elements, n, unhashable);
}

tlList* tlSetToList(tlSet* set) {
    tlList* list = tlListNew(set->size);
    for (int i = 0; i < set->size; i++) tlListSet_(list, i, set->data[i]);
    return list;
}

// a new set, with v added at the end, unless already in it
tlSet* tlSetAdd(tlSet* set, tlHandle v, tlHandle* unhashable) {
    uint32_t hash;
    if (!hashed_hash(v, &hash, unhashable)) return null;
    if (tlSetHas(set, v)) return set;
    tlHandle* elements = malloc(sizeof(tlHandle) * (set->size + 1));
    memcpy(elements, set->data, sizeof(tlHandle) * set->size);
    elements[set->size] = v;
    return setNew(elements, set->size + 1);
}

// a new set without v
tlSet* tlSetDel(tlSet* set, tlHandle v) {
    int at = tlSetIndexof(set, v);
    if (at < 0) return set;
    tlHandle* elements = malloc(sizeof(tlHandle) * set->size);
    int n = 0;
    for (int i = 0; i < set->size; i++) if (i != at) elements[n++] = set->data[i];
    return setNew(elements, n);
}

// all of s1, then those of s2 not in s1
tlSet* tlSetUnion(tlSet* s1, tlSet* s2) {
    if (s2->size == 0) return s1;
    if (s1->size == 0) return s2;
    tlHandle* elements = malloc(sizeof(tlHandle) * (s1->size + s2->size));
    memcpy(elements, s1->data, sizeof(tlHandle) * s1->size);
    int n = s1->size;
    for (int i = 0; i < s2->size; i++) {
        if (!tlSetHas(s1, s2->data[i])) elements[n++] = s2->data[i];
    }
    if (n == s1->size) return s1;
    return setNew(elements, n);
}

// those of s1 also in s2, in the order of s1
tlSet* tlSetIntersect(tlSet* s1, tlSet* s2) {
    tlHandle* elements = malloc(sizeof(tlHandle) * (s1->size + 1));
    int n = 0;
    for (int i = 0; i < s1->size; i++) {
        if (tlSetHas(s2, s1->data[i])) elements[n++] = s1->data[i];
    }
    if (n == s1->size) return s1;
    return setNew(elements, n);
}

// those of s1 not in s2
tlSet* tlSetDifference(tlSet* s1, tlSet* s2) {
    tlHandle* elements = malloc(sizeof(tlHandle) * (s1->size + 1));
    int n = 0;
    for (int i = 0; i < s1->size; i++) {
        if (!tlSetHas(s2, s1->data[i])) elements[n++] = s1->data[i];
    }
    if (n == s1->size) return s1;
    return setNew(elements, n);
}

// turn a Set, MutableSet, List or Array into a set, for union and friends
static tlSet* setArg(tlTask* task, tlHandle v) {
    if (tlSetIs(v)) return v;
    if (tlMutableSetIs(v)) return tlMutableSetToSet(v);
    if (tlArrayIs(v)) v = tlArrayToList(v);
    if (tlListIs(v)) {
        tlHandle unhashable = null;
        return tlSetFromList(v, &unhashable);
    }
    return null;
}

#define SET_ARG(name, v) \
    tlSet* name = setArg(task, v); \
    if (!name) TL_THROW("expected a Set, MutableSet or List of values that can be hashed")

// set op other for the operators: '|' union, '&' intersect, '-' difference; set is a Set or a
// MutableSet, the result is of the same kind
tlHandle tlSetOperation(tlTask* task, int op, tlHandle set, tlHandle other) {
    if (tlMutableSetIs(set)) return tlMutableSetOperation(task, op, set, other);
    SET_ARG(s2, other);
    if (op == '|') return tlSetUnion(set, s2);
    if (op == '&') return tlSetIntersect(set, s2);
    return tlSetDifference(set, s2);
}

static tlHandle setThrowUnhashable(tlTask* task, tlHandle unhashable) {
    TL_THROW("a %s cannot be in a Set, it is mutable", tl_kind(unhashable)->name);
}

//. object Set: an immutable set of values, in the order they were added
//. two values that are == are the same element: 1 and 1.0, or [1, 2] and another [1, 2]
//. `[|1, 2, 3|]` is a #Set literal, `[||]` the empty set; mutable values cannot be in a set
//. `a | b`, `a & b` and `a - b` are the #union, #intersect and #difference of two sets

//. Set(*values): a #Set of the values, the first of equal ones kept
//. > Set(1, 2, 1).size == 2
//. > Set(1, 2) == [|1, 2|]
static tlHandle _Set_from(tlTask* task, tlArgs* args) {
    int n = tlArgsSize(args);
    tlHandle* elements = malloc(sizeof(tlHandle) * (n + 1));
    for (int i = 0; i < n; i++) elements[i] = tlArgsGet(args, i);
    tlHandle unhashable = null;
    tlSet* set = tlSetFrom(elements, n, &unhashable);
    if (!set) return setThrowUnhashable(task, unhashable);
    return set;
}

//. size: the count of elements
static tlHandle _set_size(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    return tlINT(set->size);
}

//. has(value): true if the value is an element of this #Set
static tlHandle _set_has(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    return tlBOOL(tlSetHas(set, tlArgsGet(args, 0)));
}

//. find(value): the position of value in this #Set, or null
static tlHandle _set_find(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    int at = tlSetIndexof(set, tlArgsGet(args, 0));
    if (at < 0) return tlNull;
    return tlINT(at + 1);
}

//. get(at, default): the element at position at, in the order added; #default (or undefined)
//. if at is outside the set
static tlHandle _set_get(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    tlHandle v = tlArgsGet(args, 0);
    if (!tlIntIs(v)) TL_THROW("expected a position, use has(value) to test an element");
    int at = at_offset(v, set->size);
    tlHandle res = at < 0? null : tlSetGet(set, at);
    if (!res && tlArgsSize(args) > 1) return tlArgsGet(args, 1);
    return tlOR_UNDEF(res);
}

//. slice(first, last): a #Set of the elements from position first to last
static tlHandle _set_slice(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    int first = tl_int_or(tlArgsGet(args, 0), 1);
    int last = tl_int_or(tlArgsGet(args, 1), -1);
    int offset;
    int len = sub_offset(first, last, set->size, &offset);
    if (len <= 0) return _tl_set_empty;
    if (len == set->size) return set;
    return setNew(set->data + offset, len);
}

//. add(*values): a new #Set with the values added at the end, those not already in it
static tlHandle _set_add(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    for (int i = 0; i < tlArgsSize(args); i++) {
        tlHandle unhashable = null;
        set = tlSetAdd(set, tlArgsGet(args, i), &unhashable);
        if (!set) return setThrowUnhashable(task, unhashable);
    }
    return set;
}

//. del(*values): a new #Set without the values
static tlHandle _set_del(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    for (int i = 0; i < tlArgsSize(args); i++) set = tlSetDel(set, tlArgsGet(args, i));
    return set;
}

//. union(other): a #Set of all elements of this one, then those of other not in it
//. other can be a #List, #MutableList, #Set or #MutableSet; `set | other` does the same for sets
static tlHandle _set_union(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    SET_ARG(other, tlArgsGet(args, 0));
    return tlSetUnion(set, other);
}

//. intersect(other): a #Set of the elements of this one that are also in other
//. `set & other` does the same for sets
static tlHandle _set_intersect(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    SET_ARG(other, tlArgsGet(args, 0));
    return tlSetIntersect(set, other);
}

//. difference(other): a #Set of the elements of this one that are not in other
//. `set - other` does the same for sets
static tlHandle _set_difference(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    SET_ARG(other, tlArgsGet(args, 0));
    return tlSetDifference(set, other);
}

//. toList: a #List of the elements, in order
static tlHandle _set_toList(tlTask* task, tlArgs* args) {
    TL_TARGET(tlSet, set);
    return tlSetToList(set);
}

//. toSet: this #Set
static tlHandle _set_toSet(tlTask* task, tlArgs* args) {
    return tlArgsTarget(args);
}

static uint32_t setHash(tlHandle v, tlHandle* unhashable) {
    tlSet* set = tlSetAs(v);
    // the elements in any order give the same hash
    uint32_t hash = 0x5e7 + set->size;
    for (int i = 0; i < set->size; i++) {
        uint32_t h;
        hashed_hash(set->data[i], &h, null);
        hash += h * 0x9e3779b1;
    }
    return hash? hash : 1;
}

//. hash: the hash of this #Set, the same for sets with the same elements in another order
static tlHandle _set_hash(tlTask* task, tlArgs* args) {
    return tlINT(setHash(tlArgsTarget(args), null));
}

static bool setEquals(tlHandle left, tlHandle right) {
    if (left == right) return true;
    tlSet* l = tlSetAs(left);
    tlSet* r = tlSetAs(right);
    if (l->size != r->size) return false;
    for (int i = 0; i < l->size; i++) {
        if (!tlSetHas(r, l->data[i])) return false;
    }
    return true;
}

static tlHandle setCmp(tlHandle left, tlHandle right) {
    if (setEquals(left, right)) return tlEqual;
    tlSet* l = tlSetAs(left);
    tlSet* r = tlSetAs(right);
    if (l->size != r->size) return tlCOMPARE((intptr_t)l->size - (intptr_t)r->size);
    for (int i = 0; i < l->size; i++) {
        tlHandle cmp = tlHandleCompare(l->data[i], r->data[i]);
        if (cmp != tlEqual) return cmp;
    }
    // same elements as each other in another order, but not equal: cannot happen
    return tlCOMPARE((intptr_t)setHash(left, null) - (intptr_t)setHash(right, null));
}

static size_t setSize(tlHandle v) {
    tlSet* set = tlSetAs(v);
    return sizeof(tlSet) + sizeof(tlHandle) * set->size + sizeof(uint32_t) * set->len;
}

static const char* settoString(tlHandle v, char* buf, int size) {
    snprintf(buf, size, "<Set@%p %d>", v, tlSetAs(v)->size); return buf;
}

// a Set called as a function: the position of the value
static tlHandle runSet(tlTask* task, tlHandle fn, tlArgs* args) {
    int at = tlSetIndexof(tlSetAs(fn), tlArgsGet(args, 0));
    if (at < 0) return tlNull;
    return tlINT(at + 1);
}

static tlKind _tlSetKind = {
    .name = "Set",
    .size = setSize,
    .hash = setHash,
    .equals = setEquals,
    .cmp = setCmp,
    .run = runSet,
    .toString = settoString,
};

void set_init() {
    INIT_KIND(tlSetKind);
    _tl_set_empty = setNew(null, 0);
    tlSetKind->klass = tlClassObjectFrom(
        "hash", _set_hash,
        "size", _set_size,
        "has", _set_has,
        "find", _set_find,
        "indexOf", _set_find,
        "get", _set_get,
        "slice", _set_slice,
        "add", _set_add,
        "del", _set_del,
        "union", _set_union,
        "intersect", _set_intersect,
        "difference", _set_difference,
        "toList", _set_toList,
        "toSet", _set_toSet,
        "mutable", _set_mutable,
        "random", null,
        "each", null,
        "map", null,
        "reduce", null,
        "filter", null,
        "sort", null,
        "min", null,
        "max", null,
        "sum", null,
        "mean", null,
        "median", null,
        "join", null,
        "first", null,
        "last", null,
        "addAll", null,
        "any", null,
        "all", null,
        "count", null,
        "isEmpty", null,
        "toString", null,
        "subsetOf", null,
        "disjoint", null,
        null
    );
    tlObject* constructor = tlClassObjectFrom(
        "call", _Set_from,
        "mutable", _Set_mutable,
        "_methods", null,
        null
    );
    tlObjectSet_(constructor, s__methods, tlSetKind->klass);
    tl_register_global("Set", constructor);
}
