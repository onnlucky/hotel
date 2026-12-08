// author: Onne Gorter, license: MIT (see license.txt)

// a mutable set of values: kept in the order they were added, compared by value like a Set (see
// hashed.h), recorded in the journal of a task before it changes (see journal.h)

#include "platform.h"
#include "mutableset.h"
#include "hashed.h"

#include "value.h"
#include "set.h"
#include "array.h"
#include "journal.h"

tlKind* tlMutableSetKind;

struct tlMutableSet {
    tlHead head;
    intptr_t size;   // count of elements
    intptr_t used;   // positions used in data, deleted ones (null) included
    intptr_t alloc;  // positions in data
    intptr_t len;    // slots in index, a power of 2, 0 if there is no index yet
    tlHandle* data;  // the elements in the order added, null where one was deleted
    uint32_t* index; // position + 1 of an element (or of a deleted one), 0 if empty
    intptr_t epoch;  // see journal.h
    intptr_t version; // counts the changes, see tlMutableVersion
};

tlMutableSet* tlMutableSetNew() {
    tlMutableSet* set = tlAlloc(tlMutableSetKind, sizeof(tlMutableSet));
    set->epoch = tlJournalEpochNow;
    return set;
}

intptr_t tlMutableSetVersion(tlMutableSet* set) {
    return set->version;
}

// whether task may change set, throws if not (see tlJournalRefuses)
static bool writable(tlTask* task, tlMutableSet* set) {
    if (!tlJournalRefuses(task, set->epoch)) return true;
    tlJournalRefuse(task);
    return false;
}

void tlMutableSetJournalExempt(tlMutableSet* set) {
    set->epoch = INTPTR_MAX;
}

int tlMutableSetSize(tlMutableSet* set) {
    return set->size;
}

// the state a journal keeps, to put back
typedef struct {
    intptr_t size, used, alloc, len;
    tlHandle* data;
    uint32_t* index;
} SetState;

static void mutablesetRestore(tlJournalEntry* entry) {
    tlMutableSet* set = tlMutableSetAs(entry->obj);
    SetState* state = entry->data;
    set->size = state->size;
    set->used = state->used;
    set->alloc = state->alloc;
    set->len = state->len;
    set->data = state->data;
    set->index = state->index;
    set->epoch = entry->epoch;
}

// called before set changes: if the task has a journal, keep the current state in it, and let
// set continue on a copy
void tlMutableSetRecord(tlTask* task, tlMutableSet* set) {
    set->version += 1;
    intptr_t epoch = set->epoch;
    tlJournal* journal = tlJournalFor(task, &set->epoch);
    if (!journal) return;
    SetState* state = malloc(sizeof(SetState));
    *state = (SetState){ set->size, set->used, set->alloc, set->len, set->data, set->index };
    if (set->alloc) {
        set->data = malloc(sizeof(tlHandle) * set->alloc);
        memcpy(set->data, state->data, sizeof(tlHandle) * set->used);
    }
    if (set->len) {
        set->index = malloc(sizeof(uint32_t) * set->len);
        memcpy(set->index, state->index, sizeof(uint32_t) * set->len);
    }
    tlJournalAdd(journal, mutablesetRestore, set, epoch, state, 0, 0);
}

// drop the deleted positions, and index the elements again in an index fit for alloc of them
static void rebuild(tlMutableSet* set, intptr_t alloc) {
    tlHandle* data = malloc(sizeof(tlHandle) * alloc);
    intptr_t n = 0;
    for (intptr_t i = 0; i < set->used; i++) {
        if (set->data[i]) data[n++] = set->data[i];
    }
    assert(n == set->size);
    intptr_t len = 8;
    while (len < alloc * 2) len *= 2;
    uint32_t* index = calloc(len, sizeof(uint32_t));
    for (intptr_t i = 0; i < n; i++) {
        uint32_t hash;
        hashed_hash(data[i], &hash, null);
        hashed_insert(len, index, hash, i);
    }
    set->data = data;
    set->used = n;
    set->alloc = alloc;
    set->index = index;
    set->len = len;
}

// make positions in data the same as the order of elements
static void compact(tlMutableSet* set) {
    if (set->used != set->size) rebuild(set, set->alloc);
}

static intptr_t find(tlMutableSet* set, tlHandle v, uint32_t hash) {
    if (!set->len) return -1;
    uint32_t mask = set->len - 1;
    for (uint32_t s = hash & mask;; s = (s + 1) & mask) {
        uint32_t e = set->index[s];
        if (!e) return -1;
        tlHandle x = set->data[e - 1];
        if (x && tlHandleEquals(x, v)) return e - 1;
    }
}

// the position of v, or -1
int tlMutableSetIndexof(tlMutableSet* set, tlHandle v) {
    uint32_t hash;
    if (!hashed_hash(v, &hash, null)) return -1;
    compact(set);
    return find(set, v, hash);
}

bool tlMutableSetHas(tlMutableSet* set, tlHandle v) {
    uint32_t hash;
    if (!hashed_hash(v, &hash, null)) return false;
    return find(set, v, hash) >= 0;
}

tlHandle tlMutableSetGet(tlMutableSet* set, int at) {
    if (at < 0 || at >= set->size) return null;
    compact(set);
    return set->data[at];
}

// add v at the end, unless already in set; returns 1 if added, 0 if not, -1 if v cannot be hashed
int tlMutableSetAdd(tlTask* task, tlMutableSet* set, tlHandle v, tlHandle* unhashable) {
    uint32_t hash;
    if (!hashed_hash(v, &hash, unhashable)) return -1;
    if (find(set, v, hash) >= 0) return 0;
    tlMutableSetRecord(task, set);
    if (set->used == set->alloc || (set->used + 1) * 2 > set->len) {
        intptr_t alloc = set->alloc;
        if (set->size + 1 > alloc / 2) alloc = alloc? alloc * 2 : 8;
        rebuild(set, alloc);
    }
    set->data[set->used] = v;
    hashed_insert(set->len, set->index, hash, set->used);
    set->used++;
    set->size++;
    return 1;
}

// returns true if v was in set
bool tlMutableSetDel(tlTask* task, tlMutableSet* set, tlHandle v) {
    uint32_t hash;
    if (!hashed_hash(v, &hash, null)) return false;
    intptr_t at = find(set, v, hash);
    if (at < 0) return false;
    tlMutableSetRecord(task, set);
    set->data[at] = null;
    set->size--;
    return true;
}

void tlMutableSetClear(tlTask* task, tlMutableSet* set) {
    tlMutableSetRecord(task, set);
    set->size = set->used = set->alloc = set->len = 0;
    set->data = null;
    set->index = null;
}

tlSet* tlMutableSetToSet(tlMutableSet* set) {
    compact(set);
    return tlSetFrom(set->data, set->size, null);
}

tlList* tlMutableSetToList(tlMutableSet* set) {
    compact(set);
    tlList* list = tlListNew(set->size);
    for (intptr_t i = 0; i < set->size; i++) tlListSet_(list, i, set->data[i]);
    return list;
}

static tlHandle throwUnhashable(tlTask* task, tlHandle unhashable) {
    TL_THROW("a %s cannot be in a Set, it is not fully constructed", tl_type_name(unhashable));
}

// add all values of a List, Array, Set or MutableSet; false if from is none of those
static bool addAll(tlTask* task, tlMutableSet* set, tlHandle from, tlHandle* unhashable) {
    if (tlListIs(from)) {
        for (int i = 0; i < tlListSize(from); i++) {
            if (tlMutableSetAdd(task, set, tlListGet(from, i), unhashable) < 0) return false;
        }
    } else if (tlArrayIs(from)) {
        for (int i = 0; i < tlArraySize(from); i++) {
            if (tlMutableSetAdd(task, set, tlArrayGet(from, i), unhashable) < 0) return false;
        }
    } else if (tlSetIs(from)) {
        for (int i = 0; i < tlSetSize(from); i++) {
            if (tlMutableSetAdd(task, set, tlSetGet(from, i), unhashable) < 0) return false;
        }
    } else if (tlMutableSetIs(from)) {
        tlMutableSet* other = from;
        compact(other);
        for (int i = 0; i < other->size; i++) {
            if (tlMutableSetAdd(task, set, other->data[i], unhashable) < 0) return false;
        }
    } else {
        return false;
    }
    return true;
}

#define ADD_ALL(set, from) do { \
    tlHandle unhashable = null; \
    if (!addAll(task, set, from, &unhashable)) { \
        if (unhashable) return throwUnhashable(task, unhashable); \
        TL_THROW("expected a List, Array, Set or MutableSet, not: %s", tl_repr(from)); \
    } } while (0)

// a Set or MutableSet of a List, Array, Set or MutableSet, to test elements of with has
static tlHandle asSet(tlTask* task, tlHandle v) {
    if (tlSetIs(v) || tlMutableSetIs(v)) return v;
    tlMutableSet* set = tlMutableSetNew();
    tlMutableSetJournalExempt(set);
    tlHandle unhashable = null;
    if (!addAll(task, set, v, &unhashable)) return null;
    return set;
}

static bool has(tlHandle set, tlHandle v) {
    if (tlSetIs(set)) return tlSetHas(set, v);
    return tlMutableSetHas(set, v);
}

//. Set.mutable(*values): a new #MutableSet of the values; `set.mutable` gives a new #MutableSet
//. with the elements of a set
//. > Set.mutable(1, 2).add(3).toSet == [|1, 2, 3|]
//. > [|1, 2|].mutable.add(3).toSet == [|1, 2, 3|]
tlHandle _Set_mutable(tlTask* task, tlArgs* args) {
    tlMutableSet* set = tlMutableSetNew();
    for (int i = 0; i < tlArgsSize(args); i++) {
        tlHandle unhashable = null;
        if (tlMutableSetAdd(task, set, tlArgsGet(args, i), &unhashable) < 0) {
            return throwUnhashable(task, unhashable);
        }
    }
    return set;
}

// set.mutable: a new MutableSet with the elements of this Set (documented with Set.mutable)
tlHandle _set_mutable(tlTask* task, tlArgs* args) {
    tlMutableSet* set = tlMutableSetNew();
    ADD_ALL(set, tlArgsTarget(args));
    return set;
}

//. object MutableSet: a mutable set of values, in the order they were added
//. made by `Set.mutable(1, 2)` or `Set(1, 2).mutable`; #toSet gives an immutable #Set of it
//. filter, sort, union, intersect and difference change it in place and return it; the
//. operators `|`, `&` and `-` give a new set, so `s |= other` works on a Set and a MutableSet

//. size: the count of elements
static tlHandle _mutableset_size(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return tlINT(set->size);
}

//. has(value): true if the value is an element of this set
static tlHandle _mutableset_has(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return tlBOOL(tlMutableSetHas(set, tlArgsGet(args, 0)));
}

//. find(value): the position of value in this set, or null
static tlHandle _mutableset_find(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    int at = tlMutableSetIndexof(set, tlArgsGet(args, 0));
    if (at < 0) return tlNull;
    return tlINT(at + 1);
}

//. get(at, default): the element at position at, in the order added; #default (or undefined)
//. if at is outside the set
static tlHandle _mutableset_get(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    tlHandle v = tlArgsGet(args, 0);
    if (!tlIntIs(v)) TL_THROW("expected a position, use has(value) to test an element");
    int at = at_offset(v, set->size);
    tlHandle res = at < 0? null : tlMutableSetGet(set, at);
    if (!res && tlArgsSize(args) > 1) return tlArgsGet(args, 1);
    return tlOR_UNDEF(res);
}

//. add(*values): add the values not in this set yet, at the end; returns this set
static tlHandle _mutableset_add(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    if (!writable(task, set)) return null;
    for (int i = 0; i < tlArgsSize(args); i++) {
        tlHandle unhashable = null;
        if (tlMutableSetAdd(task, set, tlArgsGet(args, i), &unhashable) < 0) {
            return throwUnhashable(task, unhashable);
        }
    }
    return set;
}

//. addAll(values): add the elements of a #List, #Array, #Set or #MutableSet; returns this set
static tlHandle _mutableset_addAll(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    if (!writable(task, set)) return null;
    ADD_ALL(set, tlArgsGet(args, 0));
    return set;
}

//. del(*values): remove the values; returns this set
static tlHandle _mutableset_del(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    if (!writable(task, set)) return null;
    for (int i = 0; i < tlArgsSize(args); i++) tlMutableSetDel(task, set, tlArgsGet(args, i));
    return set;
}

//. clear: remove all elements; returns this set
static tlHandle _mutableset_clear(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    if (!writable(task, set)) return null;
    tlMutableSetClear(task, set);
    return set;
}

// a new MutableSet of set with other: op '|' is union, '&' intersect and '-' difference
tlHandle tlMutableSetOperation(tlTask* task, int op, tlMutableSet* set, tlHandle from) {
    tlMutableSet* res = tlMutableSetNew();
    if (op == '|') {
        ADD_ALL(res, set);
        ADD_ALL(res, from);
        return tlMutableSetToSet(res);
    }
    tlHandle other = asSet(task, from);
    if (!other) TL_THROW("expected a List, Array, Set or MutableSet, not: %s", tl_repr(from));
    compact(set);
    for (intptr_t i = 0; i < set->size; i++) {
        if (has(other, set->data[i]) == (op == '&')) tlMutableSetAdd(task, res, set->data[i], null);
    }
    return tlMutableSetToSet(res);
}

// keep the elements of set that are (keep is true) or are not in other, in place
static tlHandle keepIn(tlTask* task, tlMutableSet* set, tlHandle from, bool keep) {
    if (!writable(task, set)) return null;
    tlHandle other = asSet(task, from);
    if (!other) TL_THROW("expected a List, Array, Set or MutableSet, not: %s", tl_repr(from));
    if (other == set) other = tlMutableSetToSet(set);
    compact(set);
    intptr_t used = set->used;
    for (intptr_t i = 0; i < used; i++) {
        tlHandle v = set->data[i];
        if (v && has(other, v) != keep) tlMutableSetDel(task, set, v);
    }
    return set;
}

//. union(other): a new #Set of the elements of this set and then those of other, like `set | other`;
//. this set does not change (see #unionInPlace). other can be a #List, #MutableList, #Set or
//. #MutableSet
//. > s = Set.mutable(1, 2); s.union([2, 3]) == [|1, 2, 3|] and s.size == 2
static tlHandle _mutableset_union(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return tlMutableSetOperation(task, '|', set, tlArgsGet(args, 0));
}

//. intersect(other): a new #Set of the elements also in other, like `set & other`; this set does
//. not change (see #intersectInPlace)
static tlHandle _mutableset_intersect(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return tlMutableSetOperation(task, '&', set, tlArgsGet(args, 0));
}

//. difference(other): a new #Set of the elements not in other, like `set - other`; this set does
//. not change (see #differenceInPlace)
static tlHandle _mutableset_difference(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return tlMutableSetOperation(task, '-', set, tlArgsGet(args, 0));
}

//. unionInPlace(other): add the elements of other not in this set yet, at the end; returns this set
//. > s = Set.mutable(1, 2); s.unionInPlace([2, 3]); s.toList == [1, 2, 3]
static tlHandle _mutableset_unionInPlace(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    if (!writable(task, set)) return null;
    ADD_ALL(set, tlArgsGet(args, 0));
    return set;
}

//. intersectInPlace(other): remove the elements that are not in other; returns this set
static tlHandle _mutableset_intersectInPlace(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return keepIn(task, set, tlArgsGet(args, 0), true);
}

//. differenceInPlace(other): remove the elements that are in other; returns this set
static tlHandle _mutableset_differenceInPlace(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return keepIn(task, set, tlArgsGet(args, 0), false);
}

//. slice(first, last): a new #Set of the elements from position first to last
static tlHandle _mutableset_slice(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    compact(set);
    int first = tl_int_or(tlArgsGet(args, 0), 1);
    int last = tl_int_or(tlArgsGet(args, 1), -1);
    int offset;
    int len = sub_offset(first, last, set->size, &offset);
    tlMutableSet* res = tlMutableSetNew();
    for (int i = 0; i < len; i++) tlMutableSetAdd(task, res, set->data[offset + i], null);
    return tlMutableSetToSet(res);
}

//. toSet: an immutable #Set of the elements
static tlHandle _mutableset_toSet(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return tlMutableSetToSet(set);
}

//. toList: an immutable #List of the elements, in order
static tlHandle _mutableset_toList(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    return tlMutableSetToList(set);
}

//. mutable: a new #MutableSet with the same elements
static tlHandle _mutableset_mutable(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMutableSet, set);
    tlMutableSet* res = tlMutableSetNew();
    ADD_ALL(res, set);
    return res;
}

static const char* mutablesettoString(tlHandle v, char* buf, int size) {
    snprintf(buf, size, "<MutableSet@%p %d>", v, (int)tlMutableSetAs(v)->size); return buf;
}

static tlKind _tlMutableSetKind = {
    .name = "MutableSet",
    .toString = mutablesettoString,
};

void mutableset_init() {
    tlClass* cls = tlCLASS("MutableSet", null,
    tlMETHODS(
        "size", _mutableset_size,
        "has", _mutableset_has,
        "find", _mutableset_find,
        "indexOf", _mutableset_find,
        "slice", _mutableset_slice,
        "get", _mutableset_get,
        "add", _mutableset_add,
        "addAll", _mutableset_addAll,
        "del", _mutableset_del,
        "clear", _mutableset_clear,
        "union", _mutableset_union,
        "intersect", _mutableset_intersect,
        "difference", _mutableset_difference,
        "unionInPlace", _mutableset_unionInPlace,
        "intersectInPlace", _mutableset_intersectInPlace,
        "differenceInPlace", _mutableset_differenceInPlace,
        "toSet", _mutableset_toSet,
        "toList", _mutableset_toList,
        "mutable", _mutableset_mutable,
        "random", null,
        "each", null,
        "map", null,
        "reduce", null,
        "filter", null,
        "filterInPlace", null,
        "sort", null,
        "sortInPlace", null,
        "min", null,
        "max", null,
        "sum", null,
        "mean", null,
        "median", null,
        "join", null,
        "first", null,
        "last", null,
        "any", null,
        "all", null,
        "count", null,
        "isEmpty", null,
        "toString", null,
        "subsetOf", null,
        "disjoint", null,
        null
    ), null);
    _tlMutableSetKind.cls = cls;
    INIT_KIND(tlMutableSetKind);
    tl_register_global("MutableSet", cls);
}
