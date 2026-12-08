// author: Onne Gorter, license: MIT (see license.txt)

// an immutable map: maps keys to values, its entries in the order they were added, keys compared
// by value (see hashed.h); an Object is a different thing, with only names as keys

#include "platform.h"
#include "map.h"
#include "hashed.h"

#include "value.h"
#include "set.h"
#include "args.h"

tlKind* tlMapKind;
static tlMap* _tl_emptyMap;

tlSet* tlSetFrom(const tlHandle* elements, int n, tlHandle* unhashable);
tlHashMap* tlHashMapNew();
tlHandle tlHashMapSet(tlHashMap* map, tlHandle k, tlHandle v);

static uint32_t* mapIndex(tlMap* map) {
    return (uint32_t*)&map->data[map->size * 2];
}

tlMap* tlMapEmpty() { return _tl_emptyMap; }

int tlMapSize(tlMap* map) {
    return map->size;
}

static int mapIndexof(tlMap* map, tlHandle key) {
    return hashed_find(map->data, 2, map->size, map->len, mapIndex(map), key);
}

tlHandle tlMapGet(tlMap* map, tlHandle key) {
    assert(tlMapIs(map));
    int at = mapIndexof(map, key);
    if (at < 0) return null;
    return map->data[at * 2 + 1];
}

tlHandle tlMapKeyIter(tlMap* map, int i) {
    assert(i >= 0);
    if (i >= map->size) return null;
    return map->data[i * 2];
}

tlHandle tlMapValueIter(tlMap* map, int i) {
    assert(i >= 0);
    if (i >= map->size) return null;
    return map->data[i * 2 + 1];
}

// a map of the n entries in kv (key, value, ...), the keys all different and hashable
static tlMap* mapNew(const tlHandle* kv, int n) {
    if (n == 0 && _tl_emptyMap) return _tl_emptyMap;
    uint32_t len = hashed_len(n);
    tlMap* map = tlAlloc(tlMapKind, sizeof(tlMap) + sizeof(tlHandle) * n * 2 + sizeof(uint32_t) * len);
    map->size = n;
    map->len = len;
    memcpy(map->data, kv, sizeof(tlHandle) * n * 2);
    for (int i = 0; i < n; i++) {
        tlHandle v = map->data[i * 2 + 1];
        if (!v || tlUndefinedIs(v)) map->data[i * 2 + 1] = tlNull;
    }
    if (len) {
        uint32_t* index = mapIndex(map);
        for (int i = 0; i < n; i++) {
            uint32_t hash;
            hashed_hash(map->data[i * 2], &hash, null);
            hashed_insert(len, index, hash, i);
        }
    }
    return map;
}

// a map of the n entries in kv (key, value, ...); a key that is there more than once is at its
// first place, with its last value; null if a key cannot be hashed, it is then set in unhashable
tlMap* tlMapFrom(const tlHandle* kv, int n, tlHandle* unhashable) {
    if (n == 0) return _tl_emptyMap;
    int* keep = malloc(sizeof(int) * n);
    int* last = malloc(sizeof(int) * n);
    int count = hashed_unique(kv, 2, n, keep, last, unhashable);
    if (count < 0) return null;
    tlHandle* unique = malloc(sizeof(tlHandle) * count * 2);
    for (int i = 0; i < count; i++) {
        unique[i * 2] = kv[keep[i] * 2];
        unique[i * 2 + 1] = kv[last[i] * 2 + 1];
    }
    return mapNew(unique, count);
}

// a new map with key set to v: in its place if already there, else at the end
tlMap* tlMapSet(tlMap* map, tlHandle key, tlHandle v, tlHandle* unhashable) {
    uint32_t hash;
    if (!hashed_hash(key, &hash, unhashable)) return null;
    if (!v || tlUndefinedIs(v)) v = tlNull;
    int at = mapIndexof(map, key);
    if (at >= 0) {
        tlMap* nmap = tlClone(map);
        nmap->data[at * 2 + 1] = v;
        return nmap;
    }
    tlHandle* kv = malloc(sizeof(tlHandle) * (map->size + 1) * 2);
    memcpy(kv, map->data, sizeof(tlHandle) * map->size * 2);
    kv[map->size * 2] = key;
    kv[map->size * 2 + 1] = v;
    return mapNew(kv, map->size + 1);
}

// a new map without key
tlMap* tlMapDel(tlMap* map, tlHandle key) {
    int at = mapIndexof(map, key);
    if (at < 0) return map;
    tlHandle* kv = malloc(sizeof(tlHandle) * map->size * 2);
    int n = 0;
    for (int i = 0; i < map->size; i++) {
        if (i == at) continue;
        kv[n * 2] = map->data[i * 2];
        kv[n * 2 + 1] = map->data[i * 2 + 1];
        n++;
    }
    return mapNew(kv, n);
}

tlSet* tlMapKeys(tlMap* map) {
    tlHandle* keys = malloc(sizeof(tlHandle) * (map->size + 1));
    for (int i = 0; i < map->size; i++) keys[i] = map->data[i * 2];
    return tlSetFrom(keys, map->size, null);
}

tlList* tlMapValues(tlMap* map) {
    tlList* list = tlListNew(map->size);
    for (int i = 0; i < map->size; i++) tlListSet_(list, i, map->data[i * 2 + 1]);
    return list;
}

tlMap* tlMapFromObject(tlObject* o) {
    int n = tlObjectSize(o);
    tlHandle* kv = malloc(sizeof(tlHandle) * (n + 1) * 2);
    for (int i = 0; i < n; i++) {
        kv[i * 2] = tlObjectKeyIter(o, i);
        kv[i * 2 + 1] = tlObjectValueIter(o, i);
    }
    return mapNew(kv, n);
}

// an object of the map, null if a key is not a String
tlObject* tlObjectFromMap(tlMap* map) {
    tlList* pairs = tlListNew(map->size);
    for (int i = 0; i < map->size; i++) {
        tlHandle k = map->data[i * 2];
        if (!tlStringIs(k)) return null;
        tlListSet_(pairs, i, tlListFrom2(tlSymFromString(k), map->data[i * 2 + 1]));
    }
    return tlObjectFromPairs(pairs);
}

// a map of a list of [key, value] lists; null if one is not a pair, or a key cannot be hashed
tlMap* tlMapFromPairs(tlList* pairs) {
    int n = tlListSize(pairs);
    tlHandle* kv = malloc(sizeof(tlHandle) * (n + 1) * 2);
    for (int i = 0; i < n; i++) {
        tlList* pair = tlListCast(tlListGet(pairs, i));
        if (!pair || tlListSize(pair) != 2) return null;
        kv[i * 2] = tlListGet(pair, 0);
        kv[i * 2 + 1] = tlListGet(pair, 1);
    }
    return tlMapFrom(kv, n, null);
}

// the named arguments of args as a map, in the order they were given
tlMap* tlArgsMap(tlArgs* args) {
    tlList* names = tlArgsNames(args);
    if (!names) return _tl_emptyMap;
    int size = tlArgsRawSize(args);
    tlHandle* kv = malloc(sizeof(tlHandle) * (size + 1) * 2);
    int n = 0;
    for (int i = 0; i < size; i++) {
        tlHandle name = tlListGet(names, i);
        if (!tlSymIs(name)) continue;
        kv[n * 2] = name;
        kv[n * 2 + 1] = tlArgsGetRaw(args, i);
        n++;
    }
    return tlMapFrom(kv, n, null);
}

tlHandle _Map_mutable(tlTask* task, tlArgs* args); // in hashmap.c
tlHandle _map_mutable(tlTask* task, tlArgs* args);

static tlHandle mapThrowUnhashable(tlTask* task, tlHandle unhashable) {
    TL_THROW("a %s cannot be a key of a Map, it is not fully constructed", tl_type_name(unhashable));
}

//. object Map: an immutable map from keys to values, its entries in the order they were added
//. keys are compared by value: 1 and 1.0 are the same key, and so are [1, 2] and another [1, 2]
//. `[a=1, 2="two", "x y"=3]` is a #Map literal, `[=]` the empty map; `map.mutable` gives a
//. #MutableMap

//. Map(*maps, **entries): a #Map of the named arguments and the entries of each argument: a
//. #Map, #Object, #HashMap or [key, value] #List
//. > Map(a=1, b=2) == [a=1, b=2]
//. > Map([1, "one"], [a=1]) == [1="one", a=1]
static tlHandle _Map_call(tlTask* task, tlArgs* args) {
    tlArray* kv = tlArrayNew();
    for (int i = 0; i < tlArgsSize(args); i++) {
        tlHandle a = tlArgsGet(args, i);
        if (tlMapIs(a)) {
            tlMap* m = tlMapAs(a);
            for (int j = 0; j < m->size; j++) {
                tlArrayAdd(kv, m->data[j * 2]);
                tlArrayAdd(kv, m->data[j * 2 + 1]);
            }
        } else if (tlObjectIs(a)) {
            tlObject* o = tlObjectAs(a);
            for (int j = 0; j < tlObjectSize(o); j++) {
                tlArrayAdd(kv, tlObjectKeyIter(o, j));
                tlArrayAdd(kv, tlObjectValueIter(o, j));
            }
        } else if (tlHashMapIs(a)) {
            tlMap* m = tlHashMapToMap(a);
            for (int j = 0; j < m->size; j++) {
                tlArrayAdd(kv, m->data[j * 2]);
                tlArrayAdd(kv, m->data[j * 2 + 1]);
            }
        } else if (tlListIs(a) && tlListSize(a) == 2) {
            tlArrayAdd(kv, tlListGet(a, 0));
            tlArrayAdd(kv, tlListGet(a, 1));
        } else {
            TL_THROW("Map() expects Maps, Objects, HashMaps or [key, value] Lists, not: %s", tl_repr(a));
        }
    }
    tlMap* named = tlArgsMap(args);
    for (int j = 0; j < named->size; j++) {
        tlArrayAdd(kv, named->data[j * 2]);
        tlArrayAdd(kv, named->data[j * 2 + 1]);
    }
    int n = tlArraySize(kv) / 2;
    tlHandle* data = malloc(sizeof(tlHandle) * (n + 1) * 2);
    for (int i = 0; i < n * 2; i++) data[i] = tlArrayGet(kv, i);
    tlHandle unhashable = null;
    tlMap* map = tlMapFrom(data, n, &unhashable);
    if (!map) return mapThrowUnhashable(task, unhashable);
    return map;
}

static uint32_t mapHash(tlHandle v, tlHandle* unhashable) {
    tlMap* map = tlMapAs(v);
    // the entries in any order give the same hash
    uint32_t hash = 0x3a9 + map->size;
    for (int i = 0; i < map->size; i++) {
        uint32_t hk, hv;
        hashed_hash(map->data[i * 2], &hk, null);
        if (!hashed_hash(map->data[i * 2 + 1], &hv, unhashable)) return 0;
        hash += (hk * 31 + hv) * 0x9e3779b1;
    }
    return hash? hash : 1;
}

//. hash: the hash of this #Map, the same for maps with the same entries in another order
static tlHandle _map_hash(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    tlHandle unhashable = null;
    uint32_t hash = mapHash(map, &unhashable);
    if (unhashable) TL_THROW("cannot hash '%s'", tl_repr(unhashable));
    return tlINT(hash);
}

//. size: the count of entries
static tlHandle _map_size(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    return tlINT(map->size);
}

//. keys: a #Set of all keys, in order
static tlHandle _map_keys(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    return tlMapKeys(map);
}

//. values: a #List of all values, in order
static tlHandle _map_values(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    return tlMapValues(map);
}

//. get(key, default): the value for key, or #default (or undefined) if it is missing
static tlHandle _map_get(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    tlHandle key = tlArgsGet(args, 0);
    if (!key) TL_THROW("expected a key");
    tlHandle res = tlMapGet(map, key);
    if (!res && tlArgsSize(args) > 1) return tlArgsGet(args, 1);
    return tlOR_UNDEF(res);
}

//. has(key): true if this #Map has an entry for key
static tlHandle _map_has(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    return tlBOOL(tlMapGet(map, tlArgsGet(args, 0)) != null);
}

//. set(key, value): a new #Map with key mapping to value
static tlHandle _map_set(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    tlHandle key = tlArgsGet(args, 0);
    if (!key) TL_THROW("expected a key");
    tlHandle unhashable = null;
    tlMap* nmap = tlMapSet(map, key, tlArgsGet(args, 1), &unhashable);
    if (!nmap) return mapThrowUnhashable(task, unhashable);
    return nmap;
}

//. del(*keys): a new #Map without those keys
static tlHandle _map_del(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    for (int i = 0; i < tlArgsSize(args); i++) map = tlMapDel(map, tlArgsGet(args, i));
    return map;
}

//. toObject: an #Object with the same entries, all keys must be Strings
static tlHandle _map_toObject(tlTask* task, tlArgs* args) {
    TL_TARGET(tlMap, map);
    tlObject* o = tlObjectFromMap(map);
    if (!o) TL_THROW("only a Map with all String keys can be an Object");
    return o;
}

//. toMap: this #Map
static tlHandle _map_toMap(tlTask* task, tlArgs* args) {
    return tlArgsTarget(args);
}

// _map_from_pairs(pairs): a #Map of a #List or #MutableList of [key, value] lists
static tlHandle _map_from_pairs(tlTask* task, tlArgs* args) {
    tlHandle a = tlArgsGet(args, 0);
    if (tlArrayIs(a)) a = tlArrayToList(a);
    if (!tlListIs(a)) TL_THROW("expected a List of [key, value] Lists");
    tlMap* map = tlMapFromPairs(a);
    if (!map) TL_THROW("expected a List of [key, value] Lists, keys that can be hashed");
    return map;
}

const char* maptoString(tlHandle v, char* buf, int size) {
    snprintf(buf, size, "<Map@%p %d>", v, tlMapAs(v)->size); return buf;
}

static size_t mapSize(tlHandle v) {
    tlMap* map = tlMapAs(v);
    return sizeof(tlMap) + sizeof(tlHandle) * map->size * 2 + sizeof(uint32_t) * map->len;
}

static bool mapEquals(tlHandle left, tlHandle right) {
    if (left == right) return true;
    tlMap* l = tlMapAs(left);
    tlMap* r = tlMapAs(right);
    if (l->size != r->size) return false;
    for (int i = 0; i < l->size; i++) {
        tlHandle v = tlMapGet(r, l->data[i * 2]);
        if (!v || !tlHandleEquals(l->data[i * 2 + 1], v)) return false;
    }
    return true;
}

static tlHandle mapCmp(tlHandle left, tlHandle right) {
    if (mapEquals(left, right)) return tlEqual;
    tlMap* l = tlMapAs(left);
    tlMap* r = tlMapAs(right);
    if (l->size != r->size) return tlCOMPARE((intptr_t)l->size - (intptr_t)r->size);
    for (int i = 0; i < l->size * 2; i++) {
        tlHandle cmp = tlHandleCompare(l->data[i], r->data[i]);
        if (cmp != tlEqual) return cmp;
    }
    return tlCOMPARE((intptr_t)mapHash(left, null) - (intptr_t)mapHash(right, null));
}

//. Map.each([fn]): for every key,value pair in the map call the passed in block or #fn
//. [block] block to call using `block(key, value, at)`

//. Map.map([fn]): return a list with the results of calling the passed in block or #fn
//. [block] block to call using `block(key, value, at)`
void map_init() {
    tlClass* cls = tlCLASS("Map", tlNATIVE(_Map_call, tlSYM("Map")),
    tlMETHODS(
        "hash", _map_hash,
        "size", _map_size,
        "get", _map_get,
        "call", _map_get,
        "has", _map_has,
        "set", _map_set,
        "del", _map_del,
        "keys", _map_keys,
        "values", _map_values,
        "toObject", _map_toObject,
        "toMap", _map_toMap,
        "mutable", _map_mutable,
        "each", null,
        "map", null,
        "filter", null,
        "setAll", null,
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
        "first", null,
        "last", null,
        null
    ), tlMETHODS(
        "mutable", _Map_mutable,
        null
    ));
    tlKind _tlMapKind = {
        .name = "Map",
        .size = mapSize,
        .hash = mapHash,
        .equals = mapEquals,
        .cmp = mapCmp,
        .toString = maptoString,
        .cls = cls,
    };
    INIT_KIND(tlMapKind);

    tl_register_global("Map", cls);
    tl_register_global("_map_from_pairs", tlNativeNew(_map_from_pairs, tlSYM("_map_from_pairs")));
    _tl_emptyMap = mapNew(null, 0);
}
