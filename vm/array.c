// author: Onne Gorter, license: MIT (see license.txt)

// a mutable list implementation
// manually inserting things at > size, will fill array with null's (not undefined values!)

#include "platform.h"
#include "array.h"

#include "value.h"
#include "journal.h"
#include "set.h"

tlKind* tlArrayKind;

struct tlArray {
    tlLock lock;
    intptr_t size;
    intptr_t alloc;
    tlHandle* data;
    intptr_t epoch; // see journal.h
    intptr_t version; // counts the changes, see tlMutableVersion
};

tlArray* tlArrayNew() {
    tlArray* array = tlAlloc(tlArrayKind, sizeof(tlArray));
    array->epoch = tlJournalEpochNow;
    return array;
}

intptr_t tlArrayVersion(tlArray* array) {
    return array->version;
}

void tlArrayJournalExempt(tlArray* array) {
    array->epoch = INTPTR_MAX;
}

static void arrayRestore(tlJournalEntry* entry) {
    tlArray* array = tlArrayAs(entry->obj);
    array->data = entry->data;
    array->size = entry->a;
    array->alloc = entry->b;
    array->epoch = entry->epoch;
}

// called before a native changes array: if the task has a journal, keep the current contents
// in it, and let array continue on a copy; returns false (and throws) when the task may not change it
static bool arrayRecord(tlTask* task, tlArray* array) {
    if (tlJournalRefuses(task, array->epoch)) { tlJournalRefuse(task); return false; }
    array->version += 1;
    intptr_t epoch = array->epoch;
    tlJournal* journal = tlJournalFor(task, &array->epoch);
    if (!journal) return true;
    tlHandle* copy = null;
    if (array->alloc) {
        copy = malloc(array->alloc * sizeof(tlHandle));
        assert(copy);
        memcpy(copy, array->data, array->size * sizeof(tlHandle));
    }
    tlJournalAdd(journal, arrayRestore, array, epoch, array->data, array->size, array->alloc);
    array->data = copy;
    return true;
}

int tlArraySize(tlArray* array) {
    return array->size;
}

tlArray* tlArraySub(tlArray* array, int offset, int len) {
    if (len == 0) return tlArrayNew();

    assert(len > 0);
    assert(offset < tlArraySize(array));
    assert(offset + len <= tlArraySize(array));

    tlArray* narray = tlArrayNew();
    for (int i = 0; i < len; i++) tlArrayAdd(narray, array->data[offset + i]);
    return narray;
}

tlArray* tlArrayClear(tlArray* array) {
    array->size = 0;
    return array;
}

tlArray* tlArrayAdd(tlArray* array, tlHandle v) {
    trace("add: %s.add %s -- %zd -- %zd", tl_str(array), tl_str(v), array->size, array->alloc);
    if (array->size == array->alloc) {
        if (!array->alloc) array->alloc = 8; else array->alloc *= 2;
        array->data = realloc(array->data, array->alloc * sizeof(tlHandle));
        assert(array->data);
    }
    array->data[array->size++] = v;
    return array;
}
tlHandle tlArrayPop(tlArray* array) {
    if (array->size == 0) return null;
    array->size--;
    tlHandle v = array->data[array->size];
    array->data[array->size] = 0;
    return (v)?v : tlNull;
}
tlHandle tlArrayRemove(tlArray* array, int i) {
    assert(i >= 0);
    if (i >= array->size) return null;
    tlHandle v = array->data[i];

    trace("remove: %d", i);
    memmove(array->data + i, array->data + i + 1, (array->size - i) * sizeof(tlHandle));
    array->size -= 1;

    return v;
}
tlArray* tlArrayInsert(tlArray* array, int i, tlHandle v) {
    assert(i >= 0);
    assert(i < 1000000); // TODO for now :)
    if (i == array->size) return tlArrayAdd(array, v);

    int nsize;
    if (i > array->size) {
        nsize = i + 1;
    } else {
        nsize = array->size + 1;
    }
    trace("insert: %d -- %zd nsize: %d -- %s", i, array->size, nsize, tl_str(v));
    if (nsize > array->alloc) {
        if (!array->alloc) array->alloc = 8; else array->alloc *= 2;
        while (nsize > array->alloc) array->alloc *= 2;
        array->data = realloc(array->data, array->alloc * sizeof(tlHandle));
        assert(array->data);
    }

    if (nsize - array->size > 0) {
        trace("clearing: %zd - %zd", array->size, nsize - array->size);
        memset(array->data + array->size, 0, (nsize - array->size) * sizeof(tlHandle));
    }
    if (array->size - i > 0) {
        trace("moving: %d - %zd", i + 1, array->size - i);
        memmove(array->data + i + 1, array->data + i, (array->size - i) * sizeof(tlHandle));
    }
    array->data[i] = v;
    array->size = nsize;

    return array;
}
tlHandle tlArrayGet(tlArray* array, int i) {
    if (i < 0) return null;
    if (i >= array->size) return null;
    tlHandle v = array->data[i];
    return (v)?v : tlNull;
}
tlArray* tlArraySet(tlArray* array, int i, tlHandle v) {
    assert(i >= 0);
    if (i == array->size) return tlArrayAdd(array, v);
    if (i > array->size) return tlArrayInsert(array, i, v);
    array->data[i] = v;
    return array;
}

tlList* tlArrayToList(tlArray* array) {
    tlList* list = tlListNew(array->size);
    for (int i = 0; i < array->size; i++) {
        tlHandle v = tlArrayGet(array, i);
        if (!v) v = tlNull;
        tlListSet_(list, i, v);
    }
    return list;
}

//. object MutableList: a mutable list, made by `List.mutable(1, 2)` or `[1, 2].mutable`
//. #toList gives an immutable #List of it; `Array` is its old name, deprecated
//. filter, sort, reverse and randomize change it in place and return it; map, slice and
//. flatten give a new list

// TODO actually ... using tlArrayIs and then iterating it like this is not thread safe ... should holds its lock
//. MutableList.new(*ls): deprecated, use `List.mutable(*values)`; a new #MutableList with the
//. elements of all lists given, as `Array.new([1, 2], [3])`
tlHandle _Array_new(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayNew();
    for (int i = 0; i < 1000; i++) {
        tlHandle h = tlArgsGet(args, i);
        if (!h) return array;

        if (tlListIs(h)) {
            tlList* list = tlListAs(h);
            for (int i = 0; i < tlListSize(list); i++) {
                tlArrayAdd(array, tlListGet(list, i));
            }
            continue;
        }
        if (tlArrayIs(h)) {
            tlArray* from = tlArrayAs(h);
            for (int i = 0; i < tlArraySize(from); i++) {
                tlArrayAdd(array, tlArrayGet(from, i));
            }
            continue;
        }
        TL_THROW("expect list or array");
    }
    return array;
}

//. size: return the count of the elements in this array
tlHandle _array_size(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    return tlINT(tlArraySize(array));
}

//. clear: remove all elements from this array
tlHandle _array_clear(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    return tlArrayClear(array);
}

//. toList: turn this array into an immutable #List
static tlHandle _array_toList(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    return tlArrayToList(array);
}

//. toSet: a #Set of the elements, the first of equal ones kept
static tlHandle _array_toSet(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    tlHandle unhashable = null;
    tlSet* set = tlSetFromList(tlArrayToList(array), &unhashable);
    if (!set) TL_THROW("a %s cannot be in a Set, it is not fully constructed", tl_type_name(unhashable));
    return set;
}

//. has(element): true if element is in this list; #contains is the same
static tlHandle _array_has(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    tlHandle needle = tlArgsGet(args, 0);
    for (int i = 0; i < tlArraySize(array); i++) {
        if (tlHandleEquals(needle, tlArrayGet(array, i))) return tlTrue;
    }
    return tlFalse;
}

//. first: the first element, undefined if empty
static tlHandle _array_first(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    return tlOR_UNDEF(tlArrayGet(array, 0));
}

//. last: the last element, undefined if empty
static tlHandle _array_last(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    return tlOR_UNDEF(tlArrayGet(array, tlArraySize(array) - 1));
}

//. mutable: a new #MutableList with the same elements
static tlHandle _array_mutable(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    tlArray* res = tlArrayNew();
    for (int i = 0; i < tlArraySize(array); i++) tlArrayAdd(res, tlArrayGet(array, i));
    return res;
}

//. get(at, default): return the element at index at, will return #default (or
//. #undefined) if at is outside of the size of the array
static tlHandle _array_get(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    int at = at_offset(tlArgsGet(args, 0), tlArraySize(array));
    tlHandle res = tlArrayGet(array, at);
    if (!res && tlArgsSize(args) > 1) return tlArgsGet(args, 1);
    return tlOR_UNDEF(res);
}

//. set(at, value): set the element at index at to a certain value
//. if the array is currently too small, it will grow to include at, all new
//. elements will be set to #null
static tlHandle _array_set(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    int at = at_offset_raw(tlArgsGet(args, 0));
    if (at < 0) at = at_offset(tlArgsGet(args, 0), tlArraySize(array));
    if (at < 0) TL_THROW("index must be >= 1");
    return tlArraySet(array, at, tlArgsGet(args, 1));
}

//. add(*values): add the values at the end of this list; returns the list, and as a second
//. result the index of the last value added
//. > xs = List.mutable(1); xs.add(2).add(3).toList == [1, 2, 3]
//. > xs = List.mutable("a"); _, at = xs.add("b"); at == 2
static tlHandle _array_add(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    for (int i = 0; i < tlArgsSize(args); i++) tlArrayAdd(array, tlArgsGet(args, i));
    return tlResultFrom(array, tlINT(array->size), null);
}

//. cat(*ls): add all contents of all lists or arrays to this array
static tlHandle _array_cat(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    for (int i = 0; i < tlArgsSize(args); i++) {
        tlHandle v = tlArgsGet(args, i);
        if (tlListIs(v)) {
            tlList* other = tlListAs(v);
            for (int j = 0; j < tlListSize(other); j++) tlArrayAdd(array, tlListGet(other, j));
        } else if (tlArrayIs(v)) {
            tlArray* other = tlArrayAs(v);
            for (int j = 0; j < tlArraySize(other); j++) tlArrayAdd(array, tlArrayGet(other, j));
        } else {
            TL_THROW("expected an Array or List");
        }
    }
    return array;
}

//. pop: remove the last value of the array and return that
static tlHandle _array_pop(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    return tlOR_UNDEF(tlArrayPop(array));
}

//. reverse: a new #List of the elements in reverse order; the list itself does not change (see
//. #reverseInPlace)
//. > xs = List.mutable(1, 2, 3); xs.reverse == [3, 2, 1] and xs.toList == [1, 2, 3]
static tlHandle _array_reverse(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    int size = tlArraySize(array);
    tlList* res = tlListNew(size);
    for (int i = 0; i < size; i++) tlListSet_(res, i, array->data[size - i - 1]);
    return res;
}

//. reverseInPlace: reverse the order of the elements in place; returns this list
static tlHandle _array_reverseInPlace(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    int size = tlArraySize(array);
    for (int i = 0; i < size / 2; i++) {
        tlHandle tmp = array->data[i];
        array->data[i] = array->data[size - i - 1];
        array->data[size - i - 1] = tmp;
    }
    return array;
}

//. insert(at, value): insert a value at a certain position, the element there and after will move by one spot
static tlHandle _array_insert(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    int at = at_offset_raw(tlArgsGet(args, 0));
    if (at < 0) at = at_offset(tlArgsGet(args, 0), tlArraySize(array));
    if (at < 0) TL_THROW("index must be >= 1");
    return tlArrayInsert(array, at, tlArgsGet(args, 1));
}

//. remove(at): remove a value at a certain position, all elements after will move back by one spot
static tlHandle _array_remove(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    // `xs.remove[1]` calls remove without a position, then indexes what it returns
    if (!tlArgsGet(args, 0)) TL_THROW("remove(at) needs a position");
    if (!arrayRecord(task, array)) return null;
    int at = at_offset(tlArgsGet(args, 0), tlArraySize(array));
    if (at < 0) TL_THROW("index must be >= 1");
    return tlOR_UNDEF(tlArrayRemove(array, at));
}

//. splice(from, to, *ls): cut out a range in this array, replacing it by all elements in lists given
//. when no lists are given, the elements are simply removed
static tlHandle _array_splice(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));
    if (!arrayRecord(task, array)) return null;
    int from = at_offset_min(tlArgsGet(args, 0), tlArraySize(array));
    if (from < 0) TL_THROW("require an index from");
    int to = at_offset_max(tlArgsGet(args, 1), tlArraySize(array));
    if (to < 0) TL_THROW("require an index to");

    // swap if needed
    if (from > to) { int tmp = to; to = from; from = tmp; }

    for (int i = 0; i < to - from; i++) {
        tlArrayRemove(array, from);
    }

    int at = from - 1;
    for (int i = 2; i < tlArgsSize(args); i++) {
        tlHandle v = tlArgsGet(args, i);
        if (tlListIs(v)) {
            tlList* other = tlListAs(v);
            for (int j = 0; j < tlListSize(other); j++) {
                tlArrayInsert(array, ++at, tlListGet(other, j));
            }
        } else if (tlArrayIs(v)) {
            tlArray* other = tlArrayAs(v);
            for (int j = 0; j < tlArraySize(other); j++) {
                tlArrayInsert(array, ++at, tlArrayGet(other, j));
            }
        } else {
            TL_THROW("expected an Array or List");
        }
    }
    return array;
}

//. slice(left, right): a new #List of the elements from position left to right; also `xs[2:4]`
static tlHandle _array_slice(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));

    int first = tl_int_or(tlArgsGet(args, 0), 0);
    int last = tl_int_or(tlArgsGet(args, 1), -1);

    int offset;
    int len = sub_offset(first, last, tlArraySize(array), &offset);
    tlList* res = tlListNew(len);
    for (int i = 0; i < len; i++) tlListSet_(res, i, array->data[offset + i]);
    return res;
}

// TODO by lack of better name; akin to int.toChar ...
// TODO taken from list.c ... duplicate code ... oeps
//. toChar: return a string, formed from a array of numbers
//. if the array contains numbers that are not valid characters, it throws an exception
static tlHandle _array_toChar(tlTask* task, tlArgs* args) {
    tlArray* array = tlArrayAs(tlArgsTarget(args));

    int size = tlArraySize(array);
    char* buf = malloc_atomic(size + 1);
    assert(buf);
    for (int i = 0; i < size; i++) {
        int ch = tl_int_or(tlArrayGet(array, i), -1);
        if (ch < 0) ch = 32;
        if (ch > 255) ch = 32;
        if (ch < 0) { free(buf); TL_THROW("not a array of characters"); }
        if (ch > 255) { free(buf); TL_THROW("utf8 not yet supported"); }
        buf[i] = ch;
    }
    buf[size] = 0;
    return tlStringFromTake(buf, size);
}

void array_init() {
    tlClass* cls = tlCLASS("MutableList", null,
    tlMETHODS(
        "toList", _array_toList,
        "toSet", _array_toSet,
        "mutable", _array_mutable,
        "has", _array_has,
        "contains", _array_has,
        "first", _array_first,
        "last", _array_last,
        "size", _array_size,
        "clear", _array_clear,
        "get", _array_get,
        "call", _array_get,
        "set", _array_set,
        "add", _array_add,
        "cat", _array_cat,
        "pop", _array_pop,
        "remove", _array_remove,
        "insert", _array_insert,
        "slice", _array_slice,
        "splice", _array_splice,
        "reverse", _array_reverse,
        "reverseInPlace", _array_reverseInPlace,
        "toChar", _array_toChar,
        "addAll", null,
        "prepend", null,
        "random", null,
        "each", null,
        "map", null,
        "find", null,
        "filter", null,
        "filterInPlace", null,
        "reduce", null,
        "min", null,
        "max", null,
        "sum", null,
        "mean", null,
        "median", null,
        "sort", null,
        "sortInPlace", null,
        "randomize", null,
        "randomizeInPlace", null,
        "flatten", null,
        "join", null,
        "any", null,
        "all", null,
        "count", null,
        "isEmpty", null,
        "toString", null,
        "indexOf", null,
        null
    ), tlMETHODS(
        "new", _Array_new,
        null
    ));
    tlKind _tlArrayKind = {
        .name = "MutableList",
        .locked = true,
        .cls = cls,
    };
    INIT_KIND(tlArrayKind);
    tl_register_global("MutableList", cls);
    tl_register_global("Array", cls); // deprecated name
}

