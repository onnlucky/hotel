// author: Onne Gorter, license: MIT (see license.txt)

// a mutable map, based on a very concurrent hash map

// TODO this map is still purely tlSym based, it should not be ...

#include "platform.h"
#include "hashmap.h"

#include "value.h"
#include "object.h"
#include "map.h"
#include "set.h"
#include "keyset.h"
#include "frame.h"
#include "task.h"
#include "journal.h"
#include "args.h"

#include "../llib/lhashmap.h"

tlKind* tlHashMapKind;

struct tlHashMap {
    tlHead head;
    LHashMap* map;
    tlHandle deflt;   // returned by get for a missing key: HashMap.new(default=0)
    tlHandle factory; // or called with the key, the result is stored: HashMap.new: Array.new
    intptr_t epoch;   // see journal.h
    intptr_t version; // counts the changes, see tlMutableVersion
};

static tlSym s_default;

static int map_equals(void* left, void* right) {
    return tlHandleEquals(left, right);
}
static unsigned int map_hash(void* key) {
    trace("map_hash: %s", tl_str(key));
    return tlHandleHash(key, null);
}

static void map_free(void* key) { }

tlHashMap* tlHashMapNew() {
    tlHashMap* map = tlAlloc(tlHashMapKind, sizeof(tlHashMap));
    map->map = lhashmap_new(map_equals, map_hash, map_free);
    map->epoch = tlJournalEpochNow;
    return map;
}

void tlHashMapJournalExempt(tlHashMap* map) {
    map->epoch = INTPTR_MAX;
}

static void hashmapRestore(tlJournalEntry* entry) {
    tlHashMap* map = tlHashMapAs(entry->obj);
    map->map = entry->data;
    map->epoch = entry->epoch;
}

// called before a native changes map: if the task has a journal, keep the current entries in
// it, and let map continue on a copy; returns false (and throws) when the task may not change it
bool tlHashMapRecord(tlTask* task, tlHashMap* map) {
    if (tlJournalRefuses(task, map->epoch)) { tlJournalRefuse(task); return false; }
    map->version += 1;
    intptr_t epoch = map->epoch;
    tlJournal* journal = tlJournalFor(task, &map->epoch);
    if (!journal) return true;
    LHashMap* copy = lhashmap_new(map_equals, map_hash, map_free);
    LHashMapIter* iter = lhashmapiter_new(map->map);
    while (true) {
        tlHandle key;
        tlHandle value;
        lhashmapiter_get(iter, &key, &value);
        if (!key) break;
        if (value) lhashmap_putif(copy, key, value, LHASHMAP_IGNORE);
        lhashmapiter_next(iter);
    }
    tlJournalAdd(journal, hashmapRestore, map, epoch, map->map, 0, 0);
    map->map = copy;
    return true;
}

intptr_t tlHashMapVersion(tlHashMap* map) {
    return map->version;
}
int tlHashMapSize(tlHashMap* map) {
    return lhashmap_size(map->map);
}
tlHashMap* tlHashMapClear(tlHashMap* map) {
    map->map = lhashmap_new(map_equals, map_hash, map_free);
    return map;
}
tlHandle tlHashMapGet(tlHashMap* map, tlHandle k) {
    return lhashmap_get(map->map, k);
}
tlHandle tlHashMapSet(tlHashMap* map, tlHandle k, tlHandle v) {
    tlHandle h = lhashmap_putif(map->map, k, v, LHASHMAP_IGNORE);
    if (!h) h = tlNull;
    return h;
}
tlMap* tlHashMapToMap(tlHashMap* map) {
    tlArray* kv = tlArrayNew();
    LHashMapIter* iter = lhashmapiter_new(map->map);
    while (true) {
        tlHandle k;
        tlHandle v;
        lhashmapiter_get(iter, &k, &v);
        if (!k) break;
        if (v) {
            tlArrayAdd(kv, k);
            tlArrayAdd(kv, v);
        }
        lhashmapiter_next(iter);
    }
    int n = tlArraySize(kv) / 2;
    tlHandle* data = malloc(sizeof(tlHandle) * (n + 1) * 2);
    for (int i = 0; i < n * 2; i++) data[i] = tlArrayGet(kv, i);
    return tlMapFrom(data, n, null);
}
// an object of the entries of map, null if a key is not a String
tlObject* tlHashMapToObject(tlHashMap* map) {
    return tlObjectFromMap(tlHashMapToMap(map));
}

static tlHandle addAllToMap(tlHashMap* hash, tlTask* task, tlArgs* args) {
    for (int i = 0; i < 1000; i++) {
        tlHandle h = tlArgsGet(args, i);
        if (!h) break;
        if (tlObjectIs(h)) {
            tlObject* map = tlObjectAs(h);
            for (int i = 0; i < tlObjectSize(map); i++) {
                tlHashMapSet(hash, map->keys->data[i], map->data[i]);
            }
            continue;
        }
        if (tlMapIs(h)) {
            tlMap* map = tlMapAs(h);
            for (int i = 0; i < tlMapSize(map); i++) {
                tlHashMapSet(hash, tlMapKeyIter(map, i), tlMapValueIter(map, i));
            }
            continue;
        }
        if (tlHashMapIs(h)) {
            LHashMapIter* iter = lhashmapiter_new(tlHashMapAs(h)->map);
            while (true) {
                tlHandle key;
                tlHandle value;
                lhashmapiter_get(iter, &key, &value);
                if (!key) break;
                tlHashMapSet(hash, key, value);
                lhashmapiter_next(iter);
            }
            continue;
        }
        if (tlListIs(h) && tlListSize(h) == 2) {
            tlHandle key = tlListGet(h, 0);
            if (!tlHandleHashable(key)) TL_THROW("a %s cannot be a key, it is not fully constructed", tl_type_name(key));
            tlHashMapSet(hash, key, tlListGet(h, 1));
            continue;
        }
        TL_THROW("expected an Object, Map, MutableMap or [key, value] List, not: %s", tl_repr(h));
    }
    return hash;
}

// a new map with the default or block of args
static tlHandle newWithDefault(tlTask* task, tlArgs* args, tlHashMap** res) {
    tlHashMap* hash = tlHashMapNew();
    tlHandle deflt = tlArgsGetNamed(args, s_default);
    if (deflt && !tlUndefinedIs(deflt)) hash->deflt = deflt;
    // the default is not stored, so a mutable one would be one value shared by all missing keys:
    // `m[k].add(x)` would change it, and not the map
    const char* make = tlArrayIs(deflt)? "List.mutable" : tlMutableSetIs(deflt)? "Set.mutable"
            : tlHashMapIs(deflt)? "Map.mutable" : tlBufferIs(deflt)? "Buffer.new" : null;
    if (make) {
        TL_THROW("default= cannot be a %s, all missing keys would share it; use a block: Map.mutable: k -> %s",
                tl_kind(deflt)->name, make);
    }
    tlHandle block = tlArgsBlock(args);
    if (block) {
        if (hash->deflt) TL_THROW("expected a default or a block, not both");
        hash->factory = block;
    }
    *res = hash;
    return hash;
}

//. Map.mutable(*maps, default=value, **entries): a new #MutableMap; `map.mutable` gives a new
//. #MutableMap with the entries of a map, like `[1=true, "a"=false].mutable`
//. filled with the entries of the #Maps, #Objects, #MutableMaps and [key, value] #Lists given,
//. then the named arguments, except default
//. [default] returned by #get (so also `map[key]`) for a missing key; it is not stored, so it
//. cannot be mutable (a #MutableList, #MutableSet, #MutableMap or #Buffer): use a #block for those
//. [block] called as `block(key)` for a missing key, the result is stored and returned
//. > counts = Map.mutable(default=0); counts["a"] += 1; counts["a"] == 1
//. > groups = Map.mutable: List.mutable; groups["a"].add(1); groups["a"].size == 1
tlHandle _Map_mutable(tlTask* task, tlArgs* args) {
    tlHashMap* hash;
    if (!newWithDefault(task, args, &hash)) return null;
    if (!addAllToMap(hash, task, args)) return null;
    tlList* names = tlArgsNames(args);
    if (names) {
        for (int i = 0; i < tlArgsRawSize(args); i++) {
            tlHandle name = tlListGet(names, i);
            if (!tlSymIs(name) || name == s_default || name == s_block) continue;
            tlHashMapSet(hash, name, tlArgsGetRaw(args, i));
        }
    }
    return hash;
}

// map.mutable: a new MutableMap with the entries of this Map (documented with Map.mutable)
tlHandle _map_mutable(tlTask* task, tlArgs* args) {
    tlHashMap* hash = tlHashMapNew();
    tlMap* map = tlMapAs(tlArgsTarget(args));
    for (int i = 0; i < tlMapSize(map); i++) {
        tlHashMapSet(hash, tlMapKeyIter(map, i), tlMapValueIter(map, i));
    }
    return hash;
}

//. object MutableMap: a mutable map from keys to values, made by `Map.mutable(default=0)` or
//. `[a=1].mutable`; #toMap gives an immutable #Map of it; `HashMap` is its old name, deprecated
//. filter changes it in place and returns it; its keys are in hash order, so sort gives a
//. new #Map

//. MutableMap.new(*maps, default=value): deprecated, use #Map.mutable; as `HashMap.new(default=0)`
static tlHandle _HashMap_new(tlTask* task, tlArgs* args) {
    tlHashMap* hash;
    if (!newWithDefault(task, args, &hash)) return null;
    return addAllToMap(hash, task, args);
}

//. mutable: a new #MutableMap with the same entries, and the same default or block
static tlHandle _hashmap_mutable(tlTask* task, tlArgs* args) {
    TL_TARGET(tlHashMap, map);
    tlHashMap* hash = tlHashMapNew();
    hash->deflt = map->deflt;
    hash->factory = map->factory;
    LHashMapIter* iter = lhashmapiter_new(map->map);
    while (true) {
        tlHandle key;
        tlHandle value;
        lhashmapiter_get(iter, &key, &value);
        if (!key) break;
        if (value) tlHashMapSet(hash, key, value);
        lhashmapiter_next(iter);
    }
    return hash;
}

//. setAll: set many keys at once, takes in a any amount of #Objects #Maps or #HashMaps
static tlHandle _hashmap_setAll(tlTask* task, tlArgs* args) {
    TL_TARGET(tlHashMap, hash);
    if (!tlHashMapRecord(task, hash)) return null;
    return addAllToMap(hash, task, args);
}

//. size: return a count of how many mappings this hashmap has
static tlHandle _hashmap_size(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    return tlINT(tlHashMapSize(map));
}

//. clear: clear all entries from this hashmap
static tlHandle _hashmap_clear(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    if (!tlHashMapRecord(task, map)) return null;
    return tlHashMapClear(map);
}

typedef struct tlHashMapDefaultFrame {
    tlFrame frame;
    tlHashMap* map;
    tlHandle key;
} tlHashMapDefaultFrame;

// the factory block returned a value for a missing key, store it
static tlHandle resumeHashMapDefault(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    if (!value) return null;
    tlHashMapDefaultFrame* frame = (tlHashMapDefaultFrame*)_frame;
    tlTaskPopFrame(task, _frame);
    value = tlFirst(value);
    if (!value || tlUndefinedIs(value)) value = tlNull;
    if (!tlHashMapRecord(task, frame->map)) return null;
    tlHashMapSet(frame->map, frame->key, value);
    return value;
}

//. get(key, default): get a value from the map
//. for a missing key returns #default if given, else the default of the map (see
//. #HashMap.new), else undefined
//. > HashMap.new.get("a", 0) == 0
static tlHandle _hashmap_get(tlTask* task, tlArgs* args) {
    TL_TARGET(tlHashMap, map);
    tlHandle key = tlArgsGet(args, 0);
    if (!key) TL_THROW("expected a key");
    if (!tlHandleHashable(key)) TL_THROW("a %s cannot be a key, it is not fully constructed", tl_type_name(key));

    tlHandle val = tlHashMapGet(map, key);
    trace("%s == %s", tl_str(key), tl_str(val));
    if (val) return val;
    if (tlArgsSize(args) > 1) return tlArgsGet(args, 1);
    if (map->deflt) return map->deflt;
    if (!map->factory) return tlUndef();

    tlHashMapDefaultFrame* frame = tlFrameAlloc(resumeHashMapDefault, sizeof(tlHashMapDefaultFrame));
    frame->map = map;
    frame->key = key;
    tlTaskPushFrame(task, (tlFrame*)frame);
    tlHandle res = tlEval(task, tlCallFrom(map->factory, key, null));
    if (!res) return null;
    return resumeHashMapDefault(task, (tlFrame*)frame, res, null);
}

//. set(key, value): set a key in the map to a certain value
//. if the key already exists, its mapping is simply overwritten
//. the key must be hashable
//. the value may not be undefined
static tlHandle _hashmap_set(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    tlHandle key = tlArgsGet(args, 0);
    if (!key) TL_THROW("expected a key");
    if (!tlHandleHashable(key)) TL_THROW("a %s cannot be a key, it is not fully constructed", tl_type_name(key));
    tlHandle val = tlArgsGet(args, 1);

    trace("%s = %s", tl_str(key), tl_str(val));
    if (!tlHashMapRecord(task, map)) return null;
    tlHashMapSet(map, key, val);
    return val?val:tlNull;
}

//. has(key): check if a key exist in the map
//. will return true even if the value is null or false
static tlHandle _hashmap_has(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    tlHandle key = tlArgsGet(args, 0);
    if (!key) TL_THROW("expected a key");
    if (!tlHandleHashable(key)) TL_THROW("a %s cannot be a key, it is not fully constructed", tl_type_name(key));

    tlHandle val = lhashmap_get(map->map, key);
    trace("%s == %s", tl_str(key), tl_str(val));
    if (!val) return tlFalse;
    return tlTrue;
}

//. del(key): delete (remote) a key from this map
static tlHandle _hashmap_del(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    tlHandle key = tlArgsGet(args, 0);
    if (!key) TL_THROW("expected a key");
    if (!tlHandleHashable(key)) TL_THROW("a %s cannot be a key, it is not fully constructed", tl_type_name(key));

    if (!tlHashMapRecord(task, map)) return null;
    tlHandle val = lhashmap_putif(map->map, key, null, LHASHMAP_IGNORE);
    trace("%s == %s", tl_str(key), tl_str(val));
    return tlOR_UNDEF(val);
}

//. keys: a #Set of all keys
static tlHandle _hashmap_keys(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    tlArray* array = tlArrayNew();
    LHashMapIter* iter = lhashmapiter_new(map->map);
    while (true) {
        tlHandle key;
        tlHandle value;
        lhashmapiter_get(iter, &key, &value);
        if (!key) break;
        if (value) tlArrayAdd(array, key);
        lhashmapiter_next(iter);
    }
    int n = tlArraySize(array);
    tlHandle* keys = malloc(sizeof(tlHandle) * (n + 1));
    for (int i = 0; i < n; i++) keys[i] = tlArrayGet(array, i);
    return tlSetFrom(keys, n, null);
}

//. values: a #List of all values, in the order of #keys
static tlHandle _hashmap_values(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    tlArray* array = tlArrayNew();
    LHashMapIter* iter = lhashmapiter_new(map->map);
    while (true) {
        tlHandle key;
        tlHandle value;
        lhashmapiter_get(iter, &key, &value);
        if (!key) break;
        if (value) tlArrayAdd(array, value);
        lhashmapiter_next(iter);
    }
    return tlArrayToList(array);
}

typedef struct tlHashMapEachFrame {
    tlFrame frame;
    LHashMapIter* iter;
    tlHandle* block;
    int at;
} tlHashMapEachFrame;

static tlHandle resumeHashMapEach(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    if (error == s_continue) {
        tlTaskClearError(task, tlNull);
        tlTaskPushFrame(task, _frame);
        return null;
    }
    if (error == s_break) return tlTaskClearError(task, tlNull);
    if (!value) return null;

    tlHashMapEachFrame* frame = (tlHashMapEachFrame*)_frame;
    tlHandle key;
    tlHandle val;

again:;
    lhashmapiter_get(frame->iter, &key, &val);
    lhashmapiter_next(frame->iter);
    frame->at += 1;
    trace("hashmap each: %s %s", tl_str(key), tl_str(val));
    if (!key) {
        tlTaskPopFrame(task, _frame);
        return tlNull;
    }
    tlHandle res = tlEval(task, tlCallFrom(frame->block, key, val, tlINT(frame->at), null));
    if (!res) return null;
    goto again;

    fatal("not reached");
    return tlNull;
}

static tlHandle _hashmap_each(tlTask* task, tlArgs* args) {
    tlHashMap* map = tlHashMapAs(tlArgsTarget(args));
    tlHandle* block = tlArgsBlock(args);
    if (!block) block = tlArgsGet(args, 0);
    if (!block) TL_THROW("each requires block or function");

    tlHashMapEachFrame* frame = tlFrameAlloc(resumeHashMapEach, sizeof(tlHashMapEachFrame));
    frame->block = block;
    frame->iter = lhashmapiter_new(map->map);
    tlTaskPushFrame(task, (tlFrame*)frame);
    return resumeHashMapEach(task, (tlHandle)frame, tlNull, null);
}

static tlHandle _hashmap_toMap(tlTask* task, tlArgs* args) {
    return tlHashMapToMap(tlHashMapAs(tlArgsTarget(args)));
}
static tlHandle _hashmap_toObject(tlTask* task, tlArgs* args) {
    tlObject* o = tlHashMapToObject(tlHashMapAs(tlArgsTarget(args)));
    if (!o) TL_THROW("only a HashMap with all String keys can be an Object");
    return o;
}

void hashmap_init() {
    s_default = tlSYM("default");
    tlClass* cls = tlCLASS("MutableMap", null,
    tlMETHODS(
        "mutable", _hashmap_mutable,
        "size", _hashmap_size,
        "clear", _hashmap_clear,
        "get", _hashmap_get,
        "call", _hashmap_get,
        "set", _hashmap_set,
        "setAll", _hashmap_setAll,
        "has", _hashmap_has,
        "del", _hashmap_del,
        "keys", _hashmap_keys,
        "values", _hashmap_values,
        "toMap", _hashmap_toMap,
        "toObject", _hashmap_toObject,
        "each", _hashmap_each,
        "map", null,
        "filter", null,
        "filterInPlace", null,
        "any", null,
        "all", null,
        "count", null,
        "isEmpty", null,
        "toString", null,
        "find", null,
        "reduce", null,
        "min", null,
        "max", null,
        "sort", null,
        "toList", null,
        null
    ), tlMETHODS(
        "new", _HashMap_new,
        null
    ));
    tlKind _tlHashMapKind = {
        .name = "MutableMap",
        .cls = cls,
    };
    INIT_KIND(tlHashMapKind);

    tl_register_global("MutableMap", cls);
    tl_register_global("HashMap", cls); // deprecated name
}

