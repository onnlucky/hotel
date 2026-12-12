// author: Onne Gorter, license: MIT (see license.txt)

// a object implementation

#include "platform.h"
#include "object.h"

#include "value.h"
#include "keyset.h"
#include "array.h"
#include "hashmap.h"
#include "mutableset.h"
#include "mutablebytes.h"
#include "bin.h"
#include "graphics.h"
#include "journal.h"
#include "args.h"
#include "string.h"
#include "list.h"
#include "bcode.h"
#include "eval.h"
#include "task.h"
#include "frame.h"
#include "native.h"

tlKind* tlClassKind;

static tlClass* _tl_class;

tlClass* tlCLASS(const char* name, tlNative* ctor, tlObject* methods, tlObject* statics) {
    tlClass* cls = tlAlloc(tlClassKind, sizeof(tlClass));
    cls->name = tlSYM(name);
    cls->constructor = ctor;
    cls->methods = methods? methods : tlObjectEmpty();
    cls->statics = statics? statics : tlObjectEmpty();
    return cls;
}

tlClass* tlClassFor(tlHandle value) {
    if (!value) return null;
    return tl_kind(value)->cls;
}

static tlHandle _Class_name(tlTask* task, tlArgs* args) {
    tlClass* cls = tlClassAs(tlArgsTarget(args));
    return cls->name;
}
static tlHandle _Class_class(tlTask* task, tlArgs* args) {
    assert(tlClassIs(tlArgsTarget(args)));
    return _tl_class;
}

const char* classtoString(tlHandle v, char* buf, int size) {
    snprintf(buf, size, "<Class@%p %s>", v, tl_str(tlClassAs(v)->name)); return buf;
}

tlKind _tlClassKind = {
    .name = "Class",
    // .hash = classHash,
    // .equals = classEquals,
    // .cmp = classCmp,
    .toString = classtoString,
};

void class_init() {
    _tl_class = tlCLASS("Class",
    null,
    tlMETHODS(
        "name", _Class_name,
        "class", _Class_class,
        null
    ),
    tlMETHODS(
        null, null
    ));
    tlClassKind->cls = _tl_class;
    tl_register_global("Class", _tl_class);
}

tlHandle classResolveStatic(tlClass* cls, tlSym name) {
    if (name == s_class) return _tl_class;
    return tlObjectGet(cls->statics, name);
}

// resolve a name to a method, walking up the super hierarchy as needed; mixins go before methods
tlHandle classResolve(tlClass* cls, tlSym name) {
    assert(cls);
    assert(tl_kind(cls));
    if (name == s_class) return cls;

    tlClass* super = cls;
    while (super) {
        if (super->mixins) {
            for (int i = 0, l = tlListSize(super->mixins); i < l; i++) {
                tlHandle m = tlListGet(super->mixins, i);
                if (tlClassIs(m)) {
                    tlHandle v = classResolve(m, name);
                    if (v) return v;
                } else if (tlObjectIs(m)) {
                    tlHandle v = tlObjectGet(m, name);
                    if (v) return v;
                } else {
                    assert(false);
                }
            }
        }
        tlHandle v = tlObjectGet(super->methods, name);
        if (v) return v;
        super = super->super;
    }
    return null;
}

tlKind* tlObjectKind;

static tlObject* _tl_emptyObject;

tlObject* tlObjectEmpty() {
    assert(_tl_emptyObject);
    assert(tlObjectIs(_tl_emptyObject));
    //return _tl_emptyObject;
    // TODO remove this, but we sometimes transform an fresh object into a Map
    return tlObjectNew(tlKeySetEmpty());
}

tlObject* tlObjectNew(tlKeySet* keys) {
    assert(keys);
    tlObject* object = tlAlloc(tlObjectKind, sizeof(tlObject) + sizeof(tlHandle) * tlKeySetSize(keys));
    object->keys = keys;
    assert(tlObjectSize(object) == tlKeySetSize(keys));
    return object;
}
tlObject* tlObjectToObject_(tlObject* object) {
    assert((object->head.kind & 0x7) == 0);
    object->head.kind = (intptr_t)tlObjectKind; return object;
}

uint32_t tlObjectHash(tlObject* object, tlHandle* unhashable) {
    // if (object->hash) return object->hash;
    uint32_t hash = 212601863; // 11.hash + 1
    uint32_t size = object->keys->size;
    for (uint32_t i = 0; i < size; i++) {
        uint32_t k = tlHandleHash(tlKeySetGet(object->keys, i), unhashable);
        uint32_t v = tlHandleHash(object->data[i], unhashable);
        if (!k || !v) return 0;
        // rotate shift the hash then mix in the key, rotate, then value
        hash = hash << 1 | hash >> 31;
        hash ^= k;
        hash = hash << 1 | hash >> 31;
        hash ^= v;
    }
    // and mix in the list size after a murmur
    hash ^= murmurhash2a(&size, sizeof(size));
    return hash | !hash;
}

int tlObjectSize(const tlObject* object) {
    return object->keys->size;
}
tlKeySet* tlObjectKeys(const tlObject* object) {
    return object->keys;
}
tlList* tlObjectValues(const tlObject* object) {
    tlList* list = tlListNew(tlObjectSize(object));
    for (int i = 0; i < object->keys->size; i++) {
        assert(object->data[i]);
        tlListSet_(list, i, object->data[i]);
    }
    return list;
}
void tlObjectDump(tlObject* object) {
    print("---- MAP DUMP @ %p ----", object);
    for (int i = 0; i < tlObjectSize(object); i++) {
        print("%d %s: %s", i, tl_str(object->keys->data[i]), tl_str(object->data[i]));
    }
    print("----");
}

tlHandle tlObjectGet(tlObject* object, tlHandle key) {
    assert(tlObjectIs(object));
    if (tlStringIs(key)) key = tlSymFromString(key);
    int at = tlKeySetIndexof(object->keys, key);
    if (at < 0) return null;
    assert(at < tlObjectSize(object));
    trace("keys get: %s = %s", tl_str(key), tl_str(object->data[at]));
    return object->data[at];
}

tlObject* tlObjectSet(tlObject* object, tlHandle key, tlHandle v) {
    assert(tlObjectIs(object));
    if (tlStringIs(key)) key = tlSymFromString(key);
    trace("set object: %s = %s", tl_str(key), tl_str(v));

    int at = 0;
    at = tlKeySetIndexof(object->keys, key);
    if (at >= 0) {
        tlObject* nobject = tlClone(object);
        nobject->data[at] = v;
        return nobject;
    }

    int size = tlKeySetSize(object->keys) + 1;
    tlKeySet* keys = tlKeySetCopy(object->keys, size);
    at = tlKeySetAdd_(keys, key);

    tlObject* nobject = tlObjectNew(keys);
    int i;
    for (i = 0; i < at; i++) {
        nobject->data[i] = object->data[i];
    }
    nobject->data[at] = v; i++;
    for (; i < size; i++) {
        nobject->data[i] = object->data[i - 1];
    }
    set_kind(nobject, tl_kind(object));
    return nobject;
}

tlObject* tlObjectDel(tlObject* object, tlSym key) {
    int at = -1;
    assert(tlKeySetIs(object->keys));
    tlKeySet* nkeys = tlKeySetDel(object->keys, key, &at);
    if (at < 0) return object;

    int size = tlObjectSize(object);

    tlObject* nobject = tlObjectNew(nkeys);
    int i = 0;
    for (; i < at; i++) nobject->data[i] = object->data[i];
    i++;
    for (; i < size; i++) nobject->data[i - 1] = object->data[i];
    assert(tlKeySetIs(object->keys));
    return nobject;
}

// merge two objects recursively, o2 takes precedence
tlObject* tlObjectMerge(tlObject* o1, tlObject* o2) {
    assert(tlObjectIs(o1));
    assert(tlObjectIs(o2));

    tlKeySet* nkeys = tlKeySetUnion(o1->keys, o2->keys);
    assert(tlKeySetIs(nkeys));
    int size = tlKeySetSize(nkeys);
    tlObject* object = tlObjectNew(nkeys);
    for (int i = 0; i < size; i++) {
        tlSym k = tlKeySetGet(nkeys, i);
        tlHandle v1 = tlObjectGet(o1, k);
        tlHandle v2 = tlObjectGet(o2, k);
        if (tlObjectIs(v1) && tlObjectIs(v2)) {
            v2 = tlObjectMerge(v1, v2);
        }
        object->data[i] = v2? v2 : v1;
    }
    assert(tlObjectIs(object));
    return object;
}

tlHandle tlObjectGetSym(const tlObject* object, tlHandle key) {
    if (tlStringIs(key)) key = tlSymFromString(key);
    int at = tlKeySetIndexof(object->keys, key);
    if (at < 0) return null;
    assert(at < tlObjectSize(object));
    trace("keys get: %s = %s", tl_str(key), tl_str(object->data[at]));
    return object->data[at];
}
void tlObjectSet_(tlObject* object, tlHandle key, tlHandle v) {
    assert(tlObjectIs(object));
    if (tlStringIs(key)) key = tlSymFromString(key);
    int at = tlKeySetIndexof(object->keys, key);
    //print("%s", tl_repr(object));
    //print("keys set_: %d at:%s = %s", at, tl_str(key), tl_str(v));
    assert(at >= 0 && at < tlObjectSize(object));
    //assert(object->data[at] == tlNull || !object->data[at]);
    object->data[at] = v;
}

tlHandle tlObjectValueIter(const tlObject* object, int i) {
    assert(i >= 0);
    if (i >= tlObjectSize(object)) return null;
    return object->data[i];
}
tlHandle tlObjectKeyIter(const tlObject* object, int i) {
    assert(i >= 0);
    if (i >= tlObjectSize(object)) return null;
    return object->keys->data[i];
}
bool tlObjectKeyValueIter(const tlObject* object, int i, tlHandle* keyp, tlHandle* valuep) {
    assert(i >= 0);
    if (i >= tlObjectSize(object)) return false;
    *keyp = object->keys->data[i];
    *valuep = object->data[i];
    return true;
}

void tlObjectValueIterSet_(tlObject* object, int i, tlHandle v) {
    assert(i >= 0 && i < tlObjectSize(object));
    object->data[i] = v;
}

tlObject* tlObjectFromPairs(tlList* pairs) {
    int size = tlListSize(pairs);
    trace("%d", size);

    tlKeySet* keys = tlKeySetNew(size);
    for (int i = 0; i < size; i++) {
        tlList* pair = tlListAs(tlListGet(pairs, i));
        tlSym name = tlSymAs(tlListGet(pair, 0));
        tlKeySetAdd_(keys, name);
    }
    int realsize = size;
    for (int i = 0; i < size; i++) {
        if (tlKeySetGet(keys, size - 1 - i)) break;
        realsize--;
    }
    if (realsize != size) keys->size = realsize;

    tlObject* o = tlObjectNew(keys);
    for (int i = 0; i < size; i++) {
        tlList* pair = tlListAs(tlListGet(pairs, i));
        tlSym name = tlSymAs(tlListGet(pair, 0));
        tlHandle v = tlListGet(pair, 1);
        tlObjectSet_(o, name, v);
    }
    return o;
}

tlObject* tlObjectFrom(const char* n1, tlHandle v1, ...) {
    va_list ap;
    int size = 1;
    assert(n1);
    assert(v1);

    va_start(ap, v1);
    while (true) {
        const char* n = va_arg(ap, const char*); if (!n) break;
        tlHandle v = va_arg(ap, tlHandle);
        assert(v);
        UNUSED(v);
        size++;
    }
    va_end(ap);

    tlKeySet* keys = tlKeySetNew(size);
    tlKeySetAdd_(keys, tlSYM(n1));
    va_start(ap, v1);
    while (true) {
        const char* n = va_arg(ap, const char*); if (!n) break;
        va_arg(ap, tlHandle);
        tlKeySetAdd_(keys, tlSYM(n));
    }
    va_end(ap);

    tlObject* object = tlObjectNew(keys);
    tlObjectSet_(object, tlSYM(n1), v1);
    va_start(ap, v1);
    while (true) {
        const char* n = va_arg(ap, const char*); if (!n) break;
        tlHandle v = va_arg(ap, tlHandle); assert(v);
        tlObjectSet_(object, tlSYM(n), v);
    }
    va_end(ap);

    return tlObjectToObject_(object);
}

tlObject* tlClassObjectFrom(const char* n1, tlNativeCb fn1, ...) {
    if (!n1) {
        assert(!fn1);
        return tlObjectEmpty();
    }
    va_list ap;
    int size = 1;

    va_start(ap, fn1);
    while (true) {
        const char* n = va_arg(ap, const char*); if (!n) break;
        va_arg(ap, tlNativeCb);
        size++;
    }
    va_end(ap);

    tlKeySet* keys = tlKeySetNew(size);
    tlKeySetAdd_(keys, tlSYM(n1));
    va_start(ap, fn1);
    while (true) {
        const char* n = va_arg(ap, const char*); if (!n) break;
        va_arg(ap, tlNativeCb);
        tlKeySetAdd_(keys, tlSYM(n));
    }
    va_end(ap);

    tlObject* object = tlObjectNew(keys);
    if (fn1) tlObjectSet_(object, tlSYM(n1), tlNATIVE(fn1, n1));
    va_start(ap, fn1);
    while (true) {
        const char* n = va_arg(ap, const char*); if (!n) break;
        tlNativeCb fn = va_arg(ap, tlNativeCb);
        if (fn) tlObjectSet_(object, tlSYM(n), tlNATIVE(fn, n));
    }
    va_end(ap);

    return tlObjectToObject_(object);
}

// called when map literals contain lookups or expressions to evaluate
static tlHandle _Object_clone(tlTask* task, tlArgs* args) {
    tlObject* o = tlObjectCast(tlArgsGet(args, 0));
    if (!o) TL_THROW("Expected an Object");
    int size = tlObjectSize(o);
    o = tlClone(o);
    int argc = 1;
    for (int i = 0; i < size; i++) {
        if (!o->data[i] || tlUndefinedIs(o->data[i])) {
            o->data[i] = tlArgsGet(args, argc++);
        }
    }
    assert(argc == tlArgsSize(args));
    return o;
}

//. object Object: contains some utility methods to deal with value objects

tlObject* tlObjectFromMap(tlMap* map);
tlObject* tlHashMapToObject(tlHashMap*);

//. call(in): turn #in into an object
static tlHandle _Object_from(tlTask* task, tlArgs* args) {
    tlHandle a1 = tlArgsGet(args, 0);
    if (tlHashMapIs(a1)) {
        tlObject* o = tlHashMapToObject(a1);
        if (!o) TL_THROW("only a HashMap with all String keys can be an Object");
        return o;
    }
    if (tlMapIs(a1)) {
        tlObject* o = tlObjectFromMap(a1);
        if (!o) TL_THROW("only a Map with all String keys can be an Object");
        return o;
    }
    if (tlObjectIs(a1)) return a1;
    TL_THROW("expect a Map, Object, or HashMap");
}

// {class=SomeThing},{foo=bar,class=brr} -> {class=SomeThing,foo=bar}
static tlHandle _Object_inherit(tlTask* task, tlArgs* args) {
    tlObject* o = tlObjectCast(tlArgsGet(args, 0));
    if (!o) TL_THROW("Expected an Object");
    tlHandle oclass = tlObjectGetSym(o, s_class);
    for (int i = 1; i < tlArgsSize(args); i++) {
        if (!tlObjectIs(tlArgsGet(args, i))) TL_THROW("Expected an Object");
        tlObject* add = tlArgsGet(args, i);
        for (int i = 0; i < add->keys->size; i++) {
            o = tlObjectSet(o, add->keys->data[i], add->data[i]);
        }
    }
    if (oclass) o = tlObjectSet(o, s_class, oclass);
    return o;
}

//. hash(object): return the hash of the object
static tlHandle _Object_hash(tlTask* task, tlArgs* args) {
    tlObject* object = tlObjectCast(tlArgsGet(args, 0));
    if (!object) TL_THROW("Expected an Object");
    tlHandle unhashable = null;
    uint32_t hash = tlObjectHash(object, &unhashable);
    if (!hash) TL_THROW("cannot hash '%s'", tl_repr(unhashable));
    return tlINT(hash);
}

//. size(object): return the size of the object (the count of key/value pairs)
static tlHandle _Object_size(tlTask* task, tlArgs* args) {
    tlObject* object = tlObjectCast(tlArgsGet(args, 0));
    if (!object) TL_THROW("Expected an Object");
    return tlINT(tlObjectSize(object));
}

//. keys(object): return a #Set of its keys
static tlHandle _Object_keys(tlTask* task, tlArgs* args) {
    tlObject* object = tlObjectCast(tlArgsGet(args, 0));
    if (!object) TL_THROW("Expected an Object");
    tlKeySet* keys = tlObjectKeys(object);
    return tlSetFrom(keys->data, tlKeySetSize(keys), null);
}

//. values(object): return a list of its values
static tlHandle _Object_values(tlTask* task, tlArgs* args) {
    tlObject* object = tlObjectCast(tlArgsGet(args, 0));
    if (!object) TL_THROW("Expected an Object");
    return tlObjectValues(object);
}

//. toMap(object): turn an object into a #Map
static tlHandle _Object_toMap(tlTask* task, tlArgs* args) {
    tlObject* object = tlObjectCast(tlArgsGet(args, 0));
    if (!object) TL_THROW("Expected an Object");
    return tlMapFromObject(object);
}

// TODO add many keys
//. has(object, key): returns true if an object contains a key
static tlHandle _Object_has(tlTask* task, tlArgs* args) {
    trace("");
    if (!tlObjectIs(tlArgsGet(args, 0))) TL_THROW("Expected an Object");
    tlObject* object = tlArgsGet(args, 0);
    tlString* key = tlStringCast(tlArgsGet(args, 1));
    if (!key) TL_THROW("Expected a String");
    tlHandle res = tlObjectGetSym(object, tlSymFromString(key));
    return tlBOOL(res != null);
}

//. get(object, key): returns the value set under the key, undefined if it doesn't have such a mapping
static tlHandle _Object_get(tlTask* task, tlArgs* args) {
    trace("");
    if (!tlObjectIs(tlArgsGet(args, 0))) TL_THROW("Expected an Object");
    tlObject* object = tlArgsGet(args, 0);
    tlString* key = tlStringCast(tlArgsGet(args, 1));
    if (!key) TL_THROW("Expected a String");
    tlHandle res = tlObjectGetSym(object, tlSymFromString(key));
    return tlOR_UNDEF(res);
}

// TODO optimize, no need for the intermediate values ...
//. set(object, ((key, value)|object)*): set keys to values, returns a new #Object
//. can also pass in one or more #Objects, they will all be merged into a final #Object
//. > Object.set({x=10,y=10},{x=42},{x=100}) #> {x=100,y=10}
static tlHandle _Object_set(tlTask* task, tlArgs* args) {
    if (!tlObjectIs(tlArgsGet(args, 0))) TL_THROW("Expected an Object");
    tlObject* object = tlObjectAs(tlArgsGet(args, 0));

    int size = tlArgsSize(args);
    for (int i = 1; i < size; i++) {
        tlHandle a = tlArgsGet(args, i);
        assert(a);
        tlObject* from = tlObjectCast(a);
        if (from) {
            for (int j = 0; j < 1000; j++) {
                tlHandle key = tlObjectKeyIter(from, j);
                if (!key) break;
                tlHandle val = tlObjectValueIter(from, j);
                assert(val);
                object = tlObjectSet(object, key, val);
            }
            continue;
        }

        tlString* key = tlStringCast(a);
        if (!key) TL_THROW("Expected an Object or key/value pair, not '%s'", tl_repr(a));
        i += 1;
        tlHandle val = tlArgsGet(args, i);
        if (!val) TL_THROW("Expected a value for key '%s'", tl_str(key));
        object = tlObjectToObject_(tlObjectSet(object, tlSymFromString(key), val));
    }
    return object;
}

//. del(*keys): delete all keys passed in and return a new object
static tlHandle _Object_del(tlTask* task, tlArgs* args) {
    if (!tlObjectIs(tlArgsGet(args, 0))) TL_THROW("Expected an Object");
    tlObject* object = tlObjectAs(tlArgsGet(args, 0));

    int size = tlArgsSize(args);
    for (int i = 1; i < size; i++) {
        tlHandle a = tlArgsGet(args, i);
        tlString* key = tlStringCast(a);
        if (!key) {
            if (!tl_bool(a)) continue;
            TL_THROW("Expected a String key or falsy value, not '%s'", tl_repr(a));
        }
        object = tlObjectDel(object, key);
    }
    return object;
}

//. merge(*objects): merge all the objects recursively
//. > Object.merge({a={x=10}},{a={y=20}})
//. >> {a={x=10,y=20}}
static tlHandle _Object_merge(tlTask* task, tlArgs* args) {
    tlObject* object = tlObjectCast(tlArgsGet(args, 0));
    if (!object) TL_THROW("Expected an Object");

    int size = tlArgsSize(args);
    for (int i = 1; i < size; i++) {
        tlHandle a = tlArgsGet(args, i);
        tlObject* other = tlObjectCast(a);
        if (!other) {
            if (!tl_bool(a)) continue;
            TL_THROW("Expected a Object, not '%s'", tl_repr(a));
        }
        object = tlObjectMerge(object, other);
    }
    return object;
}

static size_t objectSize(tlHandle v) {
    return sizeof(tlObject) + sizeof(tlHandle) * tlObjectAs(v)->keys->size;
}
const char* objecttoString(tlHandle v, char* buf, int size) {
    snprintf(buf, size, "<Object@%p %d>", v, tlObjectSize(tlObjectAs(v))); return buf;
}

tlHandle objectResolve(tlObject* object, tlSym msg) {
    tlHandle field = null;
    tlObject* cls;

    // search for field
    cls = object;
    while (cls && tlObjectIs(cls)) {
        trace("CLASS: %s %s", tl_str(cls), tl_str(msg));
        field = tlObjectGet(cls, msg);
        if (field) goto send;
        cls = tlObjectGet(cls, s_class);
    }

    // search for getter
    cls = object;
    while (cls && tlObjectIs(cls)) {
        trace("CLASS: %s %s", tl_str(cls), tl_str(s__get));
        field = tlObjectGet(cls, s__get);
        if (field) goto send;
        cls = tlObjectGet(cls, s_class);
    }

send:;
    trace("MAP RESOLVE %p: %s -> %s", object, tl_str(msg), tl_str(field));
    return field;
}

// TODO remove? object resolve is always used ...
static tlHandle objectSend(tlTask* task, tlArgs* args, bool safe) {
    tlObject* object = tlObjectAs(tlArgsTarget(args));
    tlSym msg = tlArgsMethod(args);
    tlHandle field = null;
    tlObject* cls;

    // search for field
    cls = object;
    while (cls) {
        trace("CLASS: %s %s", tl_str(cls), tl_str(msg));
        field = tlObjectGet(cls, msg);
        if (field) goto send;
        cls = tlObjectGet(cls, s_class);
    }

    // search for getter
    cls = object;
    while (cls) {
        trace("CLASS: %s %s", tl_str(cls), tl_str(s__get));
        field = tlObjectGet(cls, s__get);
        if (field) goto send;
        cls = tlObjectGet(cls, s_class);
    }

send:;
    trace("VALUE SEND %p: %s -> %s", object, tl_str(msg), tl_str(field));
    if (!field) {
        if (safe) return tlNull;
        TL_THROW("%s.%s is undefined", tl_str(object), tl_str(msg));
    }
    if (!tlCallableIs(field)) return field;
    return tlEvalArgsFn(task, args, field);
}

static tlHandle objectRun(tlTask* task, tlHandle fn, tlArgs* args) {
    assert(tlTaskIs(task));
    tlObject* object = tlObjectAs(fn);
    tlHandle field = tlObjectGetSym(object, s_call);
    if (field) {
        trace("%s", tl_str(field));
        // TODO this is awkward, tlCallableIs does not know about complex user objects
        if (!tlCallableIs(field)) return field;
        return tlEvalArgsTarget(task, args, fn, field);
    }
    TL_THROW("%s is not a function, it cannot be called", tl_preview(fn));
}

static uint32_t objectHash(tlHandle v, tlHandle* unhashable) {
    tlObject* object = tlObjectAs(v);
    return tlObjectHash(object, unhashable);
}
static bool objectEquals(tlHandle _left, tlHandle _right) {
    if (_left == _right) return true;

    tlObject* left = tlObjectAs(_left);
    tlObject* right = tlObjectAs(_right);
    if (left->keys->size != right->keys->size) return false;

    for (int i = 0; i < left->keys->size; i++) {
        if (!tlHandleEquals(tlKeySetGet(left->keys, i), tlKeySetGet(right->keys, i))) return false;
        if (!tlHandleEquals(left->data[i], right->data[i])) return false;
    }
    return true;
}
static tlHandle objectCmp(tlHandle _left, tlHandle _right) {
    if (_left == _right) return tlEqual;

    tlObject* left = tlObjectAs(_left);
    tlObject* right = tlObjectAs(_right);
    int size = MIN(left->keys->size, right->keys->size);
    for (int i = 0; i < size; i++) {
        tlHandle cmp = tlHandleCompare(tlKeySetGet(left->keys, i), tlKeySetGet(right->keys, i));
        if (cmp != tlEqual) return cmp;
        cmp = tlHandleCompare(left->data[i], right->data[i]);
        if (cmp != tlEqual) return cmp;
    }
    return tlCOMPARE(left->keys->size - right->keys->size);
}

tlHandle _bless(tlTask* task, tlArgs* args) {
    tlObject* methods = tlObjectCast(tlArgsGet(args, 0));
    if (!methods) TL_THROW("expected an object as arg[1]");
    tlHandle klass = tlArgsGet(args, 1);
    if (!klass) TL_THROW("expected a object as arg[2]");
    trace("methods: %s", tl_repr(methods));
    trace("class: %s", tl_repr(klass));
    tlObjectSet_(methods, s_class, klass);
    tlObjectSet_(klass, s_methods, methods);
    return klass;
}

static tlKind _tlObjectKind = {
    .name = "Object",
    .size = objectSize,
    .hash = objectHash,
    .equals = objectEquals,
    .cmp = objectCmp,
    .toString = objecttoString,
    .send = objectSend,
    .run = objectRun,
};

tlKind* tlUserClassKind;
tlKind* tlUserObjectKind;
tlKind* tlMutableUserObjectKind;

tlUserClass* tlUserClassFor(tlUserObject* oop) {
    assert(oop);
    return oop->cls;
}

static bool keysetHas(tlKeySet* set, tlHandle key) {
    return set && tlKeySetIndexof(set, key) >= 0;
}

// a value class has fields and none of them is var; its objects compare by value, so a class that
// extends it may not add var fields (that would make them compare by identity)
static bool isValueClass(tlUserClass* cls) {
    return tlKeySetSize(cls->varfields) == 0 && tlKeySetSize(cls->fields) > tlKeySetSize(cls->hidden);
}

static bool isa(tlUserClass* base, tlUserClass* cls) {
    if (base == cls) return true;
    if (!cls) return false;
    for (int i = 0; i < tlListSize(cls->extends); i++) {
        if (isa(base, tlUserClassCast(tlListGet(cls->extends, i)))) return true;
    }
    return false;
}

static tlList* orderAdd(tlList* order, tlKeySet** seen, tlHandle name) {
    if (keysetHas(*seen, name)) return order;
    *seen = tlKeySetUnion(*seen, tlKeySetFromList(tlListFrom1(name)));
    return tlListAppend(order, name);
}

// build a class from compiler generated pieces, a constructor, the fields, the methods, the extended
// objects, etc.: _class(name, mutable, constructor, extends, fields, methods, classfields, varfields,
// hidden); varfields and hidden are lists of field names, older compiled code leaves them out
static tlHandle _UserClass_call(tlTask* task, tlArgs* args) {
    tlSym name = tlSymCast_(tlArgsGet(args, 0));
    bool mutable = tl_bool(tlArgsGet(args, 1));
    tlHandle constructor = tlArgsGet(args, 2);
    tlList* extends = tlListCast(tlArgsGet(args, 3));
    tlList* ownfields = tlListCast(tlArgsGet(args, 4));
    tlObject* methods = tlObjectCast(tlArgsGet(args, 5));
    tlObject* classfields = tlObjectCast(tlArgsGet(args, 6));
    tlList* ownvars = tlListCast(tlArgsGet(args, 7));
    tlList* ownhidden = tlListCast(tlArgsGet(args, 8));
    assert(constructor);
    assert(extends);
    assert(ownfields);
    assert(methods);
    assert(classfields);
    if (!ownvars) ownvars = mutable? ownfields : tlListEmpty();
    if (!ownhidden) ownhidden = tlListEmpty();

    // the class has all fields of the classes it extends, those first
    tlKeySet* fields = tlKeySetEmpty();
    tlKeySet* varfields = tlKeySetEmpty();
    tlKeySet* hidden = tlKeySetEmpty();
    tlList* order = tlListEmpty();
    for (int i = 0; i < tlListSize(extends); i++) {
        tlUserClass* base = tlUserClassCast(tlListGet(extends, i));
        if (!base) TL_THROW("%s cannot extend '%s', it is not a class", tl_str(name), tl_str(tlListGet(extends, i)));
        varfields = tlKeySetUnion(varfields, base->varfields);
        hidden = tlKeySetUnion(hidden, base->hidden);
        for (int j = 0; j < tlListSize(base->order); j++) {
            order = orderAdd(order, &fields, tlListGet(base->order, j));
        }
    }
    for (int i = 0; i < tlListSize(ownfields); i++) {
        order = orderAdd(order, &fields, tlSymAs(tlListGet(ownfields, i)));
    }
    if (tlListSize(ownvars)) varfields = tlKeySetUnion(varfields, tlKeySetFromList(ownvars));
    if (tlListSize(ownhidden)) hidden = tlKeySetUnion(hidden, tlKeySetFromList(ownhidden));
    trace("CLASS: %s fields=%s vars=%s", tl_str(name), tl_repr(fields), tl_repr(varfields));

    if (tlKeySetSize(varfields) > 0) {
        for (int i = 0; i < tlListSize(extends); i++) {
            tlUserClass* base = tlUserClassAs(tlListGet(extends, i));
            if (!isValueClass(base)) continue;
            tlHandle var = null;
            for (int j = 0; j < tlListSize(order) && !var; j++) {
                if (keysetHas(varfields, tlListGet(order, j))) var = tlListGet(order, j);
            }
            TL_THROW("%s is a value class, %s cannot extend it with var field '%s'",
                    tl_str(base->name), tl_str(name), tl_str(var));
        }
    }

    tlUserClass* cls = tlAlloc(tlUserClassKind, sizeof(tlUserClass));
    cls->name = name;
    cls->mutable = tlKeySetSize(varfields) > 0;
    cls->constructor = constructor;
    cls->extends = extends;
    cls->fields = fields;
    cls->varfields = varfields;
    cls->hidden = hidden;
    cls->order = order;
    cls->methods = methods;
    cls->classfields = classfields;

    return cls;
}

// seal an object: its fields that were not set become null
static void userobjectSeal(tlUserObject* oop) {
    int size = tlKeySetSize(oop->cls->fields);
    for (int i = 0; i < size; i++) {
        if (!oop->fields[i]) oop->fields[i] = tlNull;
    }
    oop->sealed = true;
}

// seal an object once all its fields that are not var are set
static void userobjectTrySeal(tlUserObject* oop) {
    tlUserClass* cls = oop->cls;
    int size = tlKeySetSize(cls->fields);
    for (int i = 0; i < size; i++) {
        if (!oop->fields[i] && !keysetHas(cls->varfields, tlKeySetGet(cls->fields, i))) return;
    }
    userobjectSeal(oop);
}

// a new object of cls, its fields not set yet, for its constructor to build
static tlUserObject* userobjectNew(tlUserClass* cls) {
    assert(cls->fields);
    int fields = tlKeySetSize(cls->fields);
    tlKind* kind = cls->mutable? tlMutableUserObjectKind : tlUserObjectKind;
    tlUserObject* target = tlAlloc(kind, sizeof(tlUserObject) + sizeof(tlHandle) * fields);
    target->cls = cls;
    target->building = tlListEmpty();
    userobjectTrySeal(target);
    return target;
}

// create a new object, by invoking the constructor
static tlHandle _userclass_call(tlTask* task, tlArgs* args) {
    TL_TARGET(tlUserClass, cls);
    tlUserObject* target = userobjectNew(cls);

    // constructors are invoke using args(class, ..., this=target)
    return tlInvoke(task, tlArgsFromPrepend1(args, cls->constructor, cls->name, target, cls));
}

//. _constructor_args(args): the args a constructor got (its `args`: the class first, this the
//. object it builds), with a new object of that class as this, for the live editor to run the
//. constructor again (the object it built is sealed); other args as they are
static tlHandle _constructor_args(tlTask* task, tlArgs* args) {
    tlArgs* from = tlArgsCast(tlArgsGet(args, 0));
    if (!from) TL_THROW("expect args as args[1]");
    tlUserClass* cls = tlUserClassCast(tlArgsGet(from, 0));
    if (!cls || !(from->spec & 2) || !tlUserObjectCast(from->data[0])) return from;
    tlArgs* call = tlClone(from);
    call->data[0] = userobjectNew(cls);
    return call;
}

// called when a class extends a base class, in the constructor; a base class whose constructor
// already ran for this object (a diamond: two bases extend the same class) does not run again
static tlHandle _UserClass_extend(tlTask* task, tlArgs* args) {
    tlUserClass* cls = tlUserClassCast(tlArgsGet(args, 0));
    tlUserObject* target = tlUserObjectCast(tlArgsGet(args, 1));
    int super = tl_int_or(tlArgsGet(args, 2), -1);
    assert(cls);
    assert(tlListIs(cls->extends));
    assert(target);
    assert(super >= 0);
    tlUserClass* extend = tlUserClassAs(tlListGet(cls->extends, super));
    assert(extend);

    if (target->building) {
        for (int i = 0; i < tlListSize(target->building); i++) {
            if (tlListGet(target->building, i) == extend) return target;
        }
        target->building = tlListAppend(target->building, extend);
    }

    // constructors are invoke using args(class, ..., this=target), notice this.cls != class, but this.extends(class)
    tlList* names = tlArgsNames(args);
    tlArgs* args2 = tlArgsNewNames(tlArgsRawSize(args) - 2, !!names, true);
    tlArgsSetFn_(args2, extend->constructor);
    tlArgsSetMethod_(args2, extend->name);
    tlArgsSetTarget_(args2, target);
    if (names) tlArgsSetNames_(args2, names, tlArgsNamedSize(args));
    tlArgsSet_(args2, 0, extend);
    for (int i = 3; i < tlArgsRawSize(args); i++) {
        tlArgsSet_(args2, i - 2, tlArgsGetRaw(args, i));
    }
    return tlInvoke(task, args2);
}

// called when a constructor assigns a field: `this.x = v`; a field that is not var can be set once,
// and only before the object is sealed
static tlHandle _UserClass_setField(tlTask* task, tlArgs* args) {
    tlUserObject* oop = tlUserObjectCast(tlArgsGet(args, 0));
    if (!oop) TL_THROW("can only set fields of an object in its constructor, not of '%s'", tl_str(tlArgsGet(args, 0)));
    assert(oop->cls);
    assert(tlKeySetIs(oop->cls->fields));
    tlSym name = tlSymAs_(tlArgsGet(args, 1));
    tlHandle v = tlOR_NULL(tlArgsGet(args, 2));

    tlUserClass* cls = oop->cls;
    trace("setField: %s.%s = %s", tl_str(oop), tl_str(name), tl_str(v));
    int field = tlKeySetIndexof(cls->fields, name);
    if (field < 0) TL_THROW("not a field: '%s'", tl_str(name));
    assert(field < tlKeySetSize(cls->fields));
    bool var = keysetHas(cls->varfields, name);
    if (!var && (oop->sealed || oop->fields[field])) {
        TL_THROW("%s.%s is already set", tl_str(cls->name), tl_str(name));
    }
    oop->fields[field] = v;
    if (!oop->sealed && !var) userobjectTrySeal(oop);
    return v;
}

// called at the end of a constructor: _seal(this, class) seals this, unless the constructor is that
// of a base class
static tlHandle _UserClass_seal(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    tlUserObject* oop = tlUserObjectCast(v);
    if (!oop || oop->cls != tlUserClassCast(tlArgsGet(args, 1))) return tlOR_NULL(v);
    if (!oop->sealed) userobjectSeal(oop);
    oop->building = null;
    return oop;
}

static tlHandle tlUserClassMethodResolve(tlUserClass* cls, tlSym name);

static tlHandle tlUserClassListMethodResolve(tlList* extends, tlSym name) {
    int size = tlListSize(extends);
    for (int i = 0; i < size; i++) {
        tlUserClass* cls = tlUserClassCast(tlListGet(extends, i));
        if (!cls) continue;
        tlHandle method = tlUserClassMethodResolve(cls, name);
        if (method) return method;
    }
    return null;
}

static tlHandle tlUserClassMethodResolve(tlUserClass* cls, tlSym name) {
    tlHandle method = tlObjectGet(cls->methods, name);
    if (method) return method;
    return tlUserClassListMethodResolve(cls->extends, name);
}

static tlHandle _UserClass_super(tlTask* task, tlArgs* args) {
    tlUserObject* oop = tlUserObjectCast(tlArgsGet(args, 0));
    if (!oop) TL_THROW("not an class based object");
    tlSym name = tlSymAs_(tlArgsGet(args, 1));
    if (!name) TL_THROW("require a name");

    tlList* extends = oop->cls->extends;
    tlHandle method = tlUserClassListMethodResolve(extends, name);
    if (method) return method;

    // every class commutes its extends, so we only have to check the first level
    int size = tlListSize(extends);
    for (int i = 0; i < size; i++) {
        tlUserClass* cls = tlUserClassCast(tlListGet(extends, i));
        if (!cls) continue;

        if (tlKeySetIndexof(cls->fields, name) >= 0) {
            int field = tlKeySetIndexof(oop->cls->fields, name);
            assert(field >= 0);
            if (!oop->fields[field]) TL_THROW("%s.%s is not set yet", tl_str(oop->cls->name), tl_str(name));
            return tlBLazyDataNew(oop->fields[field]);
        }
    }
    TL_THROW("'%s' is not a property of super('%s')", tl_str(name), tl_str(oop));
}

static tlHandle _UserClass_isa(tlTask* task, tlArgs* args) {
    tlUserClass* cls = tlUserClassCast(tlArgsGet(args, 0));
    if (!cls) TL_THROW("isa expects a class as first argument");
    tlUserObject* oop = tlUserObjectCast(tlArgsGet(args, 1));
    return tlBOOL(oop && isa(cls, oop->cls));
}

static tlHandle _isUserClass(tlTask* task, tlArgs* args) {
    return tlBOOL(tlUserClassIs(tlArgsGet(args, 0)));
}

static tlHandle g_userobject_set;
static tlHandle _userobject__set(tlTask* task, tlArgs* args) {
    TL_TARGET(tlUserObject, oop);
    tlUserClass* cls = oop->cls;
    tlSym name = tlSymCast(tlArgsGet(args, 0));
    tlHandle v = tlOR_NULL(tlArgsGet(args, 1));

    int field = tlKeySetIndexof(cls->fields, name);
    if (field < 0) TL_THROW("not a field: '%s'", tl_str(name));
    assert(field < tlKeySetSize(cls->fields));
    if (!keysetHas(cls->varfields, name)) {
        TL_THROW("cannot set %s.%s, it is not a var field", tl_str(cls->name), tl_str(name));
    }
    if (tlJournalReadOnly(task)) return tlJournalRefuse(task);
    oop->fields[field] = v;
    return v;
}

// what reading a field that is not set yet resolves to: throws
static tlHandle g_userobject_unset;
static tlHandle _userobject_unset(tlTask* task, tlArgs* args) {
    tlUserObject* oop = tlUserObjectCast(tlArgsTarget(args));
    tlHandle name = tlArgsMethod(args);
    TL_THROW("%s.%s is not set yet", oop? tl_str(oop->cls->name) : "?", name? tl_str(name) : "?");
}

static tlHandle _userclass_name(tlTask* task, tlArgs* args) {
    TL_TARGET(tlUserClass, cls);
    return cls->name;
}

// the hash of a value object, from its fields; one that is not fully constructed cannot be hashed
uint32_t tlUserObjectHash(tlUserObject* object, tlHandle* unhashable) {
    // if (object->hash) return object->hash;
    uint32_t hash = 4280703812; // 12.hash + 1
    uint32_t size = tlKeySetSize(object->cls->fields);
    for (uint32_t i = 0; i < size; i++) {
        tlHandle key = tlKeySetGet(object->cls->fields, i);
        if (keysetHas(object->cls->hidden, key)) continue;
        if (!object->fields[i]) {
            if (unhashable) *unhashable = object;
            return 0;
        }
        uint32_t k = tlHandleHash(key, unhashable);
        uint32_t v = tlHandleHash(object->fields[i], unhashable);
        if (!k || !v) return 0;
        // rotate shift the hash then mix in the key, rotate, then value
        hash = hash << 1 | hash >> 31;
        hash ^= k;
        hash = hash << 1 | hash >> 31;
        hash ^= v;
    }
    // and mix in the list size after a murmur
    hash ^= murmurhash2a(&size, sizeof(size));
    return hash | !hash;
}

tlHandle userclassResolveStatic(tlUserClass* cls, tlSym name) {
    if (name == s_class) return _tl_class;
    return tlObjectGet(cls->classfields, name);
}

// resolve a name to a method, walking up the super hierarchy as needed; methods before fields
tlHandle userobjectResolve(tlUserObject* oop, tlSym name) {
    tlHandle method = tlUserClassMethodResolve(oop->cls, name);
    if (method) return method;

    int field = tlKeySetIndexof(oop->cls->fields, name);
    if (field < 0) {
        if (name != s__set) return null;
        return g_userobject_set;
    }
    assert(field >= 0 && field < tlKeySetSize(oop->cls->fields));
    if (!oop->fields[field]) return g_userobject_unset;
    return oop->fields[field];
}

// a mutable class or object shows with a *, like mutable collections in the live editor
const char* userclasstoString(tlHandle v, char* buf, int size) {
    tlUserClass* cls = tlUserClassAs(v);
    snprintf(buf, size, "<Class@%p %s%s>", v, cls->mutable? "*" : "", tl_str(cls->name)); return buf;
}

const char* userobjecttoString(tlHandle v, char* buf, int size) {
    tlUserClass* cls = tlUserObjectAs(v)->cls;
    snprintf(buf, size, "<%s%s@%p>", cls->mutable? "*" : "", tl_str(cls->name), v); return buf;
}

static uint32_t userobjectHash(tlHandle v, tlHandle* unhashable) {
    tlUserObject* object = tlUserObjectAs(v);
    return tlUserObjectHash(object, unhashable);
}
static bool userobjectEquals(tlHandle _left, tlHandle _right) {
    if (_left == _right) return true;

    tlUserObject* left = tlUserObjectAs(_left);
    tlUserObject* right = tlUserObjectAs(_right);
    if (left->cls != right->cls) return false;

    tlUserClass* cls = left->cls;
    int size = tlKeySetSize(cls->fields);
    for (int i = 0; i < size; i++) {
        if (keysetHas(cls->hidden, tlKeySetGet(cls->fields, i))) continue;
        if (!left->fields[i] || !right->fields[i]) return false;
        if (!tlHandleEquals(left->fields[i], right->fields[i])) return false;
    }
    return true;
}
static tlHandle userobjectCmp(tlHandle _left, tlHandle _right) {
    if (_left == _right) return tlEqual;

    tlUserObject* left = tlUserObjectAs(_left);
    tlUserObject* right = tlUserObjectAs(_right);

    // TODO this is runtime dependent, doesn't have to be
    if (left->cls < right->cls) return tlSmaller;
    if (left->cls > right->cls) return tlLarger;

    assert(left->cls == right->cls);

    // compare the fields in the order they were declared: Point(1, 9) < Point(2, 0)
    tlUserClass* cls = left->cls;
    for (int j = 0; j < tlListSize(cls->order); j++) {
        tlHandle name = tlListGet(cls->order, j);
        if (keysetHas(cls->hidden, name)) continue;
        int i = tlKeySetIndexof(cls->fields, name);
        if (!left->fields[i] || !right->fields[i]) return null;
        tlHandle cmp = tlHandleCompare(left->fields[i], right->fields[i]);
        if (cmp != tlEqual) return cmp;
    }
    assert(userobjectEquals(left, right));
    return tlEqual;
}

// ---- introspection, used by the repl for completion ----

static void names_add_object(tlHashMap* res, tlObject* object, tlHandle kind) {
    if (!object) return;
    for (int i = 0;; i++) {
        tlHandle key = tlObjectKeyIter(object, i);
        if (!key) break;
        if (!tlHashMapGet(res, key)) tlHashMapSet(res, key, kind);
    }
}

static void names_add_set(tlHashMap* res, tlKeySet* set, tlHandle kind) {
    if (!set) return;
    for (int i = 0, l = tlKeySetSize(set); i < l; i++) {
        tlHandle key = tlKeySetGet(set, i);
        if (key && !tlHashMapGet(res, key)) tlHashMapSet(res, key, kind);
    }
}

static void names_add_class(tlHashMap* res, tlClass* cls, tlHandle kind, int depth) {
    while (cls && depth < 32) {
        if (cls->mixins) {
            for (int i = 0, l = tlListSize(cls->mixins); i < l; i++) {
                tlHandle m = tlListGet(cls->mixins, i);
                if (tlClassIs(m)) names_add_class(res, tlClassAs(m), kind, depth + 1);
                else if (tlObjectIs(m)) names_add_object(res, tlObjectAs(m), kind);
            }
        }
        names_add_object(res, cls->methods, kind);
        cls = cls->super;
        depth++;
    }
}

static void names_add_userclass(tlHashMap* res, tlUserClass* cls, bool statics, int depth) {
    if (!cls || depth > 32) return;
    names_add_object(res, cls->methods, tlSTR("method"));
    names_add_set(res, cls->fields, tlSTR("field"));
    if (statics) names_add_object(res, cls->classfields, tlSTR("static"));
    for (int i = 0, l = cls->extends? tlListSize(cls->extends) : 0; i < l; i++) {
        names_add_userclass(res, tlUserClassCast(tlListGet(cls->extends, i)), statics, depth + 1);
    }
}

static void members_add_userclass(tlHashMap* res, tlUserClass* cls, int depth) {
    if (!cls || depth > 32) return;
    names_add_object(res, cls->methods, tlSTR("method"));
    for (int i = 0; i < tlListSize(cls->order); i++) {
        tlHandle name = tlListGet(cls->order, i);
        if (tlHashMapGet(res, name)) continue;
        const char* kind = keysetHas(cls->hidden, name)? "class" : keysetHas(cls->varfields, name)? "var" : "field";
        tlHashMapSet(res, name, tlSTR(kind));
    }
    for (int i = 0, l = cls->extends? tlListSize(cls->extends) : 0; i < l; i++) {
        members_add_userclass(res, tlUserClassCast(tlListGet(cls->extends, i)), depth + 1);
    }
}

// _class_members(class): a #HashMap of name -> "field", "var", "method" or "class" (an inner class)
// of what a class and the classes it extends declare; the compiler uses it for a class it did not
// compile itself, in a frame it links to (the live editor)
static tlHandle _class_members(tlTask* task, tlArgs* args) {
    tlHashMap* res = tlHashMapNew();
    members_add_userclass(res, tlUserClassCast(tlArgsGet(args, 0)), 0);
    return res;
}

tlHashMap* tl_names_of(tlHandle v);

// _names_of(value): return a #HashMap of name -> kind ("field", "method", "static")
// listing what can follow `value.`, without calling anything; used for repl completion
static tlHandle _names_of(tlTask* task, tlArgs* args) {
    return tl_names_of(tlArgsGet(args, 0));
}

// what can follow `v.`: a #HashMap name -> "field", "method" or "static"
tlHashMap* tl_names_of(tlHandle v) {
    tlHashMap* res = tlHashMapNew();
    if (!v) return res;

    if (tlObjectIs(v)) {
        tlObject* object = tlObjectAs(v);
        names_add_object(res, object, tlSTR("field"));
        tlObject* methods = tlObjectCast(tlObjectGet(object, s_class));
        if (methods) names_add_object(res, methods, tlSTR("method"));
        return res;
    }
    if (tlUserObjectIs(v)) {
        names_add_userclass(res, tlUserObjectAs(v)->cls, false, 0);
        return res;
    }
    if (tlUserClassIs(v)) {
        names_add_userclass(res, tlUserClassAs(v), true, 0);
        return res;
    }
    if (tlClassIs(v)) {
        tlClass* cls = tlClassAs(v);
        names_add_object(res, cls->statics, tlSTR("static"));
        // also list instance methods, so `String.split` can be discovered and documented
        names_add_class(res, cls, tlSTR("method"), 0);
        return res;
    }
    tlKind* kind = tl_kind(v);
    if (kind && kind->klass) {
        names_add_object(res, kind->klass, tlSTR("method"));
        tlObject* methods = tlObjectCast(tlObjectGet(kind->klass, s_class));
        if (methods) names_add_object(res, methods, tlSTR("method"));
    }
    if (kind && kind->cls) names_add_class(res, kind->cls, tlSTR("method"), 0);
    return res;
}

// _fields_of(value): return the fields of a user object as a #List of [name, value] pairs,
// reading them directly, so no methods or getters are called; used by the live editor inspector
static tlHandle _fields_of(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!v || !tlUserObjectIs(v)) return tlListEmpty();
    tlUserObject* oop = tlUserObjectAs(v);
    tlUserClass* cls = oop->cls;
    tlList* res = tlListEmpty();
    for (int i = 0; i < tlListSize(cls->order); i++) {
        tlHandle name = tlListGet(cls->order, i);
        if (keysetHas(cls->hidden, name)) continue;
        tlHandle value = oop->fields[tlKeySetIndexof(cls->fields, name)];
        res = tlListAppend(res, tlListFrom2(tlStringFromSym(name), value? value : tlUndef()));
    }
    return res;
}

const char* tl_type_name(tlHandle v) {
    if (tlUserObjectIs(v)) return tl_str(tlUserObjectAs(v)->cls->name);
    tlKind* kind = tl_kind(v);
    return kind && kind->name? kind->name : "value";
}

// _type_name(value): return the name of the type of value as a #String, like "String", "List" or a user class name
static tlHandle _type_name(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (!v) return tlNull;
    if (tlUserObjectIs(v)) return tlStringFromSym(tlUserObjectAs(v)->cls->name);
    if (tlUserClassIs(v)) return tlStringFromSym(tlUserClassAs(v)->name);
    if (tlClassIs(v)) return tlStringFromSym(tlClassAs(v)->name);
    tlKind* kind = tl_kind(v);
    if (!kind || !kind->name) return tlNull;
    return tlSTR(kind->name);
}

// _is_user_object(value): whether value is made by a class of the script (`Point(1, 2)`)
static tlHandle _is_user_object(tlTask* task, tlArgs* args) {
    return tlBOOL(tlUserObjectIs(tlArgsGet(args, 0)));
}

//. isMutableObject(value): whether value is an object of a class with var fields, which compares
//. by identity; objects of a class without var fields are values, they compare by their fields
//. > isMutableObject({ -> var this.n = 0 }()) == true
static tlHandle _isMutableObject(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (tlUserClassIs(v)) return tlBOOL(tlUserClassAs(v)->mutable);
    return tlBOOL(tlUserObjectIs(v) && tlUserObjectAs(v)->cls->mutable);
}

// every run gets the next number of this counter when it starts (see _trace_seq)
static intptr_t traceSeq = 0;

// a trap on a run (see _trace_trap): the path to it, a #List of [body, n] from the top, and the run
// it caught; tl_trace_trapped is what the task throws when it is caught, which the catch handlers
// of that task (tl_trace_trapped_task) let pass (see handleBFrameThrow)
static tlList* traceTrap = null;
static tlArray* traceTrapped = null;
tlHandle tl_trace_trapped = null;
tlTask* tl_trace_trapped_task = null;

//. _trace_trap(path): stop at a run as it starts: when _trace_enter starts the run at path, a
//. #List of [body, n] from a run at the top (n counted in the runs being traced now) to the run
//. itself, the task throws, unwinding past all its catch handlers (a task waiting for it can catch
//. it, `task.value`). Its errorStack then has the frame of
//. that call, and the state is what it was when the call started; _trace_trapped() gives the run.
//. _trace_trap(null) takes the trap away. The live editor replays a statement up to a run with it.
static tlHandle _trace_trap(tlTask* task, tlArgs* args) {
    traceTrap = tlListCast(tlArgsGet(args, 0));
    traceTrapped = null;
    return tlNull;
}

//. _trace_trapped(): the run the trap of _trace_trap caught, or null; once
static tlHandle _trace_trapped(tlTask* task, tlArgs* args) {
    tlArray* run = traceTrapped;
    traceTrapped = null;
    return tlOR_NULL(run);
}

// if run is the one at the path of the trap: its body and n, and those of the runs it is in
static bool trapMatches(tlList* path, tlArray* run) {
    for (int i = tlListSize(path) - 1; i >= 0; i--) {
        tlList* step = tlListCast(tlListGet(path, i));
        if (!step || tlListSize(step) < 2 || !run || tlArraySize(run) < 6) return false;
        if (tlArrayGet(run, 4) != tlListGet(step, 0)) return false;
        if (tlArrayGet(run, 2) != tlListGet(step, 1)) return false;
        run = tlArrayCast(tlArrayGet(run, 3));
    }
    return run == null;
}

//. _trace_seq(): the number the last traced run got when it started (see _trace_enter); a run
//. with a higher number started after now
static tlHandle _trace_seq(tlTask* task, tlArgs* args) {
    return tlINT(traceSeq);
}

// how many times a MutableList, MutableMap, MutableSet or Image changed so far, how many operations a
// Graphics has (it only grows, so this tells how it was then), -1 for other values
static intptr_t mutableVersion(tlHandle v) {
    if (tlArrayIs(v)) return tlArrayVersion(tlArrayAs(v));
    if (tlHashMapIs(v)) return tlHashMapVersion(tlHashMapAs(v));
    if (tlMutableSetIs(v)) return tlMutableSetVersion(tlMutableSetAs(v));
    if (tlMutableBytesIs(v)) return tlMutableBytesVersion(tlMutableBytesAs(v));
    if (tlGraphicsIs(v)) return tlGraphicsSize(tlGraphicsAs(v));
    if (tlImageIs(v)) return tlImageVersion(tlImageAs(v));
    return -1;
}

// _mutable_version(value): a number that changes whenever value (a MutableList, MutableMap,
// MutableSet, Image or Graphics) changes, null for other values; for a Graphics the number of its
// operations, see Graphics.toJSON; the live editor tells if a traced value changed since
static tlHandle _mutable_version(tlTask* task, tlArgs* args) {
    intptr_t version = mutableVersion(tlArgsGet(args, 0));
    return version < 0? tlNull : tlINT(version);
}

// _same(a, b): whether a and b are the very same value, not just equal
// _settable(target): target, or an error when `target[key] = v` cannot change it (a List, Map or
// value object); the compiler wraps the target of `x[k] = v` and `x[k] op= v` in it
static tlHandle _settable(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    const char* kind = tlListIs(v)? "List" : tlMapIs(v)? "Map" : tlSetIs(v)? "Set" : tlStringIs(v)? "String"
                     : tlBinIs(v)? "Bytes" : null;
    if (kind) {
        const char* how = tlListIs(v)? "; make it with .mutable or List.mutable()"
                        : tlMapIs(v)? "; make it with .mutable or Map.mutable()"
                        : tlBinIs(v)? "; make it with .mutable or Bytes.mutable()" : "";
        TL_THROW("cannot set an element of %s: a %s cannot change%s", tl_preview(v), kind, how);
    }
    if (tlObjectIs(v)) {
        TL_THROW("cannot set a key of %s: it cannot change; use Object.set(o, {x=v}), or a Map.mutable", tl_preview(v));
    }
    return v;
}

static tlHandle _same(tlTask* task, tlArgs* args) {
    return tlBOOL(tlArgsGet(args, 0) == tlArgsGet(args, 1));
}

static void traceKeep(tlArray* run);

// how many runs of the body a body is in are kept because the body ran in them (see traceRanIn)
#define RAN_IN_RUNS 3

// body starts its first run in run parent: keep parent (and the runs it is in, see traceKeep) when
// it is one of the first RAN_IN_RUNS runs body ran in, counted in the runs of the outermost run
// parent is in (slot 8: a #HashMap body -> how many runs it ran in), so per statement
static void traceRanIn(tlArray* parent, tlHandle body) {
    tlArray* top = parent;
    while (true) {
        tlArray* up = tlArrayCast(tlArrayGet(top, 3));
        if (!up || tlArraySize(up) < 6) break;
        top = up;
    }
    tlArray* runs = tlArrayCast(tlArrayGet(top, 5));
    if (!runs || tlArraySize(runs) < 8) return;
    while (tlArraySize(runs) < 9) tlArrayAdd(runs, tlNull);
    tlHashMap* ranIn = tlHashMapCast(tlArrayGet(runs, 8));
    if (!ranIn) {
        ranIn = tlHashMapNew();
        tlArraySet(runs, 8, ranIn);
    }
    tlHandle had = tlHashMapGet(ranIn, body);
    int n = had? tl_int(had) : 0;
    if (n >= RAN_IN_RUNS) return;
    tlHashMapSet(ranIn, body, tlINT(n + 1));
    traceKeep(parent);
}

// _trace_enter(parent, body): the live editor calls this when the body of a traced function or
// block starts. Returns the run that starts: an #Array [values, children, n, parent, body, runs,
// seq, versions, errors], seq the number of this run among all runs, in the order they started (see
// _trace_seq), versions null or a #HashMap point -> #_mutable_version of a mutable value recorded,
// errors null or a #HashMap offset -> [error, origin] of the errors that unwound the run (see
// tlTraceUnwind),
// values a #HashMap of point -> value (see _trace_value), children a #HashMap of body -> runs of
// the bodies inside it (or null), n its number in runs, parent the run it is in (null at the top),
// runs where it is counted. parent is the run of the enclosing body, or the state: an #Array
// [null, children] with children null when nothing is traced. runs is an #Array [count, first,
// second, third, third last, second last, last, kept], kept null or a #HashMap n -> run of other
// runs the live editor keeps (those that printed, threw, or that a body inside them ran in, see
// traceRanIn), and the runs of an outermost body can have a 9th element (see traceRanIn). Natives, as they run for every call of every
// traced body.
static tlHandle _trace_enter(tlTask* task, tlArgs* args) {
    tlArray* parent = tlArrayCast(tlArgsGet(args, 0));
    tlHandle body = tlArgsGet(args, 1);
    if (!parent || !body || tlArraySize(parent) < 2) return tlNull;
    tlHashMap* children = tlHashMapCast(tlArrayGet(parent, 1));
    if (!children) {
        if (!tlHashMapIs(tlArrayGet(parent, 0))) return tlNull; // the state, not tracing
        children = tlHashMapNew();
        tlArraySet(parent, 1, children);
    }

    tlArray* runs = tlArrayCast(tlHashMapGet(children, body));
    if (!runs) {
        runs = tlArrayNew();
        tlArrayAdd(runs, tlINT(0));
        for (int i = 0; i < 7; i++) tlArrayAdd(runs, tlNull);
        tlHashMapSet(children, body, runs);
    }
    int count = tl_int(tlArrayGet(runs, 0)) + 1;
    tlArraySet(runs, 0, tlINT(count));
    // its first run in the run it is in: the run it is in is kept when it is one of the first
    // RAN_IN_RUNS runs the body ran in, so the live editor can show where a body that seldom runs ran
    if (count == 1 && tlHashMapIs(tlArrayGet(parent, 0))) traceRanIn(parent, body);

    // a new run every time: one that drops out of the last two can still be running (recursion)
    tlArray* run = tlArrayNew();
    tlArrayAdd(run, tlHashMapNew());
    tlArrayAdd(run, tlNull);
    tlArrayAdd(run, tlINT(count));
    tlArrayAdd(run, tlHashMapIs(tlArrayGet(parent, 0))? parent : tlNull);
    tlArrayAdd(run, body);
    tlArrayAdd(run, runs);
    tlArrayAdd(run, tlINT(++traceSeq));
    tlArrayAdd(run, tlNull);
    tlArrayAdd(run, tlNull);
    if (count <= 3) tlArraySet(runs, count, run);
    tlArraySet(runs, 4, tlArrayGet(runs, 5));
    tlArraySet(runs, 5, tlArrayGet(runs, 6));
    tlArraySet(runs, 6, run);
    if (traceTrap && trapMatches(traceTrap, run)) {
        traceTrap = null;
        traceTrapped = run;
        tl_trace_trapped_task = task;
        return tlTaskError(task, tl_trace_trapped);
    }
    return run;
}

// how many runs of a body (and of each run of the body it is in) are kept besides the first three
// and the last three, because they printed or threw (the live editor's PRINT_RUNS)
#define KEEP_RUNS 200

// keep run, and the runs it is in, in the kept runs of their bodies (see _trace_enter), so the
// live editor can show them: as its keepRuns does for a run that printed
static void traceKeep(tlArray* run) {
    while (run && tlArraySize(run) >= 6) {
        tlArray* runs = tlArrayCast(tlArrayGet(run, 5));
        tlHandle n = tlArrayGet(run, 2);
        if (!runs || tlArraySize(runs) < 8) return;
        tlHashMap* kept = tlHashMapCast(tlArrayGet(runs, 7));
        if (!kept) {
            kept = tlHashMapNew();
            tlArraySet(runs, 7, kept);
        }
        if (!tlHashMapGet(kept, n)) {
            if (tlHashMapSize(kept) >= KEEP_RUNS) return;
            tlHashMapSet(kept, n, run);
        }
        run = tlArrayCast(tlArrayGet(run, 3));
    }
}

static tlSym s_dot_t = null;

// an error unwinds a code frame (bcode.c): when the frame is of a traced function or block (its
// local `.t` is a run, see _trace_enter), the run records the error, at the offset of the call the
// frame was at, in its errors: [error, origin], origin true for the first traced run the error
// unwinds (where it was thrown, as far as the script goes), false for the runs it passes on through
// (a call that threw, as the run it called did). The run is kept (see traceKeep). A lazy frame (a
// lazy argument, `try(f(x))`) records in the run of the body it is in. Not break, continue, or a
// trap of _trace_trap; the first error at an offset stays
void tlTraceUnwind(tlTask* task, tlFrame* frame, tlHandle error) {
    if (!s_dot_t || error == s_break || error == s_continue || error == tl_trace_trapped) return;
    tlArray* run = tlArrayCast(tlCodeFrameLocal(frame, s_dot_t));
    if (!run || tlArraySize(run) < 9) return;
    int offset = tlCodeFrameOffsetAt(frame, tlCodeFramePc(frame));
    if (offset < 0) return;
    tlHashMap* errors = tlHashMapCast(tlArrayGet(run, 8));
    if (!errors) {
        errors = tlHashMapNew();
        tlArraySet(run, 8, errors);
    }
    bool origin = !task->errorTraced;
    task->errorTraced = true;
    if (tlHashMapGet(errors, tlINT(offset))) return;
    tlHashMapSet(errors, tlINT(offset), tlListFrom2(error, tlBOOL(origin)));
    traceKeep(run);
}

// keep version for point in the versions of run (see _trace_enter)
static void traceVersion(tlArray* run, tlHandle point, tlHandle version) {
    if (tlArraySize(run) < 8) return;
    tlHashMap* versions = tlHashMapCast(tlArrayGet(run, 7));
    if (!versions) {
        versions = tlHashMapNew();
        tlArraySet(run, 7, versions);
    }
    tlHashMapSet(versions, point, version);
}

// record value v for point in run (from _trace_enter): an undefined value as -point -> true, a
// #HashMap does not keep undefined; several values (a #Result) as a #List of them, with -point ->
// how many there are. The version of a mutable value goes in the versions of run, for several
// values a #List of them (null for the values that are not mutable)
static void traceRecord(tlArray* run, tlHandle point, tlHandle v) {
    tlHashMap* values = run && tlArraySize(run) > 0? tlHashMapCast(tlArrayGet(run, 0)) : null;
    if (!values || !point || !tlIntIs(point)) return;
    if (v && tlResultIs(v) && tlResultSize(v) != 1) {
        int size = tlResultSize(v);
        tlList* list = tlListNew(size);
        tlList* versions = null;
        for (int i = 0; i < size; i++) {
            tlHandle e = tlOR_UNDEF(tlResultGet(v, i));
            tlListSet_(list, i, e);
            intptr_t version = mutableVersion(e);
            if (version < 0) continue;
            if (!versions) {
                versions = tlListNew(size);
                for (int j = 0; j < size; j++) tlListSet_(versions, j, tlNull);
            }
            tlListSet_(versions, i, tlINT(version));
        }
        tlHashMapSet(values, point, list);
        tlHashMapSet(values, tlINT(-tl_int(point)), tlINT(size));
        if (versions) traceVersion(run, point, versions);
        return;
    }
    v = tlFirst(v);
    if (!v || tlUndefinedIs(v)) {
        tlHashMapSet(values, tlINT(-tl_int(point)), tlTrue);
    } else {
        tlHashMapSet(values, point, v);
        intptr_t version = mutableVersion(v);
        if (version >= 0) traceVersion(run, point, tlINT(version));
    }
}

// _trace_value(run, point, value): record value for point in run (see traceRecord), and return it
static tlHandle _trace_value(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 2);
    traceRecord(tlArrayCast(tlArgsGet(args, 0)), tlArgsGet(args, 1), v);
    return tlOR_UNDEF(v);
}

// _trace_all(run, point, value): as _trace_value, but value is lazy: it records and returns all
// values it has (`f()` returning `1, 2`), for the value a body ends in, which it returns. When
// evaluating value does not finish right away (it waits, or the stack unwinds), a frame records it
// once it does
typedef struct TraceAllFrame {
    tlFrame frame;
    tlArray* run;
    tlHandle point;
} TraceAllFrame;

static tlHandle resumeTraceAll(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    if (!value) return null;
    TraceAllFrame* frame = (TraceAllFrame*)_frame;
    traceRecord(frame->run, frame->point, value);
    tlTaskPopFrame(task, _frame);
    return value;
}

static tlHandle _trace_all(tlTask* task, tlArgs* args) {
    tlArray* run = tlArrayCast(tlArgsGet(args, 0));
    tlHandle point = tlArgsGet(args, 1);
    tlHandle lazy = tlArgsGet(args, 2);
    if (!run) return tlCallBlock(task, lazy);
    TraceAllFrame* frame = tlFrameAlloc(resumeTraceAll, sizeof(TraceAllFrame));
    frame->run = run;
    frame->point = point;
    tlTaskPushFrame(task, (tlFrame*)frame);
    tlHandle res = tlCallBlock(task, lazy);
    if (!res) return null;
    tlTaskPopFrame(task, (tlFrame*)frame);
    traceRecord(run, point, res);
    return res;
}

void class_init_first() {
    INIT_KIND(tlClassKind);
    INIT_KIND(tlObjectKind);
}

void object_init() {
    s_methods = tlSYM("methods");
    tlObject* constructor = tlClassObjectFrom(
        "call", _Object_from,
        "hash", _Object_hash,
        "size", _Object_size,
        "has", _Object_has,
        "get", _Object_get,
        "set", _Object_set,
        "del", _Object_del,
        "keys", _Object_keys,
        "values", _Object_values,
        "toMap", _Object_toMap,
        "merge", _Object_merge,
        "inherit", _Object_inherit,
        "each", null,
        "map", null,
        "filter", null,
        null
    );
    tl_register_global("Object", constructor);
    _tl_emptyObject = tlObjectNew(tlKeySetEmpty());
    assert(tlKeySetIs(tlKeySetEmpty()));
    assert(tlObjectIs(tlObjectEmpty()));


    tlClass* cls = tlCLASS("UserClass", tlNATIVE(_UserClass_call, "UserClass"),
    tlMETHODS(
        "name", _userclass_name,
        "call", _userclass_call,
        null
    ), null);
    tlKind _tlUserClassKind = {
        .name = "UserClass",
        .cls = cls,
        .toString = userclasstoString,
    };
    INIT_KIND(tlUserClassKind);
    tl_register_global("UserClass", cls);

    tlKind _tlUserObjectKind = {
        .name = "UserObject",
        .toString = userobjecttoString,
        .hash = userobjectHash,
        .equals = userobjectEquals,
        .cmp = userobjectCmp,
    };
    INIT_KIND(tlUserObjectKind);
    tlKind _tlMutableUserObjectKind = {
        .locked = true,
        .name = "MutableUserObject",
        .toString = userobjecttoString,
    };
    INIT_KIND(tlMutableUserObjectKind);

    assert(s__set);
    g_userobject_set = tlNativeNew(_userobject__set, s__set);
    g_userobject_unset = tlNativeNew(_userobject_unset, tlSYM("_unset"));
    tl_register_global("_seal", tlNativeNew(_UserClass_seal, tlSYM("_seal")));
    tl_register_global("_class_members", tlNativeNew(_class_members, tlSYM("_class_members")));
    tl_register_global("isMutableObject", tlNativeNew(_isMutableObject, tlSYM("isMutableObject")));
    tl_register_global("_class", tlNativeNew(_UserClass_call, tlSYM("_class")));
    tl_register_global("_setfield", tlNativeNew(_UserClass_setField, tlSYM("_setfield")));
    tl_register_global("_extend", tlNativeNew(_UserClass_extend, tlSYM("_extend")));
    tl_register_global("_super", tlNativeNew(_UserClass_super, tlSYM("_super")));
    tl_register_global("_isa", tlNativeNew(_UserClass_isa, tlSYM("_isa")));
    tl_register_global("isUserClass", tlNativeNew(_isUserClass, tlSYM("isUserClass")));
    tl_register_global("_names_of", tlNativeNew(_names_of, tlSYM("_names_of")));
    tl_register_global("_type_name", tlNativeNew(_type_name, tlSYM("_type_name")));
    tl_register_global("_fields_of", tlNativeNew(_fields_of, tlSYM("_fields_of")));
    tl_register_global("_trace_enter", tlNativeNew(_trace_enter, tlSYM("_trace_enter")));
    tl_register_global("_trace_value", tlNativeNew(_trace_value, tlSYM("_trace_value")));
    tl_register_global("_trace_seq", tlNativeNew(_trace_seq, tlSYM("_trace_seq")));
    tl_register_global("_mutable_version", tlNativeNew(_mutable_version, tlSYM("_mutable_version")));
    tl_register_global("_same", tlNativeNew(_same, tlSYM("_same")));
    tl_register_global("_settable", tlNativeNew(_settable, tlSYM("_settable")));
    tl_register_global("_is_user_object", tlNativeNew(_is_user_object, tlSYM("_is_user_object")));
    tl_register_global("_constructor_args", tlNativeNew(_constructor_args, tlSYM("_constructor_args")));
    tl_register_global("_trace_trap", tlNativeNew(_trace_trap, tlSYM("_trace_trap")));
    tl_register_global("_trace_trapped", tlNativeNew(_trace_trapped, tlSYM("_trace_trapped")));
    tl_trace_trapped = tlSYM("trapped at a run (see _trace_trap)");
    s_dot_t = tlSYM(".t");
    tl_register_global("_trace_all", tlNativeNewLazy(_trace_all, tlSYM("_trace_all"), 0x4)); // value
}


// ---- previews: a value written short, as hotel code, for error messages ----

#define PREVIEW_MAX 40
typedef struct Preview { char buf[PREVIEW_MAX * 4 + 16]; int len; bool full; } Preview;

tlString* tlBCodeName(tlBCode* code); // in bcode.c

static void pv_write(Preview* p, const char* s, int n) {
    for (int i = 0; i < n; i++) {
        if (p->len >= PREVIEW_MAX) { p->full = true; return; }
        p->buf[p->len++] = s[i];
    }
}
static void pv_str(Preview* p, const char* s) { pv_write(p, s, (int)strlen(s)); }

static void pv_value(Preview* p, tlHandle v, int depth);
static const char* name_text(tlHandle name);

static void pv_string(Preview* p, tlString* str) {
    const char* s = tlStringData(str);
    int n = tlStringSize(str);
    pv_str(p, "\"");
    for (int i = 0; i < n && !p->full; i++) {
        char c = s[i];
        if (c == '\n') pv_str(p, "\\n");
        else if (c == '\t') pv_str(p, "\\t");
        else if (c == '"') pv_str(p, "\\\"");
        else if (c == '\\') pv_str(p, "\\\\");
        else pv_write(p, &c, 1);
    }
    pv_str(p, "\"");
}

static void pv_list(Preview* p, const char* open, const char* close, tlList* list, int depth) {
    pv_str(p, open);
    for (int i = 0; i < tlListSize(list) && !p->full; i++) {
        if (i) pv_str(p, ", ");
        pv_value(p, tlListGet(list, i), depth + 1);
    }
    pv_str(p, close);
}

static void pv_key(Preview* p, tlHandle k, int depth) {
    if (tlSymIs_(k)) k = tlStringFromSym(tlSymAs_(k));
    if (tlStringIs(k)) {
        // a name as it is, anything else quoted
        const char* s = tlStringData(k);
        bool name = tlStringSize(k) > 0 && !(s[0] >= '0' && s[0] <= '9');
        for (int i = 0; name && i < tlStringSize(k); i++) {
            char c = s[i];
            name = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c == '$';
        }
        if (name) pv_str(p, s); else pv_string(p, tlStringAs(k));
        return;
    }
    pv_value(p, k, depth + 1);
}

static void pv_map(Preview* p, tlMap* map, int depth) {
    if (tlMapSize(map) == 0) { pv_str(p, "[=]"); return; }
    pv_str(p, "[");
    for (int i = 0; i < tlMapSize(map) && !p->full; i++) {
        if (i) pv_str(p, ", ");
        pv_key(p, tlMapKeyIter(map, i), depth);
        pv_str(p, "=");
        pv_value(p, tlMapValueIter(map, i), depth + 1);
    }
    pv_str(p, "]");
}

static void pv_value(Preview* p, tlHandle v, int depth) {
    if (p->full) return;
    if (depth > 3) { pv_str(p, "..."); return; }
    if (!v || v == tlUnknown || tlUndefinedIs(v)) { pv_str(p, "undefined"); return; }
    if (tlStringIs(v)) { pv_string(p, tlStringAs(v)); return; }
    if (tlSymIs_(v)) { pv_string(p, tlStringFromSym(tlSymAs_(v))); return; }
    if (tlListIs(v)) { pv_list(p, "[", "]", tlListAs(v), depth); return; }
    if (tlArrayIs(v)) { pv_list(p, "*[", "]", tlArrayToList(tlArrayAs(v)), depth); return; }
    if (tlSetIs(v)) {
        tlSet* set = tlSetAs(v);
        if (tlSetSize(set) == 0) { pv_str(p, "[||]"); return; }
        pv_str(p, "[|");
        for (int i = 0; i < tlSetSize(set) && !p->full; i++) {
            if (i) pv_str(p, ", ");
            pv_value(p, tlSetGet(set, i), depth + 1);
        }
        pv_str(p, "|]");
        return;
    }
    if (tlMutableSetIs(v)) {
        tlList* list = tlMutableSetToList(tlMutableSetAs(v));
        if (tlListSize(list) == 0) { pv_str(p, "*[||]"); return; }
        pv_list(p, "*[|", "|]", list, depth);
        return;
    }
    if (tlMapIs(v)) { pv_map(p, tlMapAs(v), depth); return; }
    if (tlHashMapIs(v)) { pv_str(p, "*"); pv_map(p, tlHashMapToMap(tlHashMapAs(v)), depth); return; }
    {
        const uint8_t* d; int n;
        if (tlBytesData(v, &d, &n)) {
            if (tlMutableBytesIs(v)) pv_str(p, "*");
            tlString* code = tlBytesCode(d, n, PREVIEW_MAX);
            pv_write(p, tlStringData(code), tlStringSize(code));
            return;
        }
    }
    if (tlUserObjectIs(v)) {
        tlUserObject* oop = tlUserObjectAs(v);
        tlUserClass* cls = oop->cls;
        if (cls->mutable) pv_str(p, "*");
        pv_str(p, tlSymData(cls->name));
        pv_str(p, "(");
        bool first = true;
        for (int i = 0; i < tlListSize(cls->order) && !p->full; i++) {
            tlHandle name = tlListGet(cls->order, i);
            if (keysetHas(cls->hidden, name)) continue;
            if (!first) pv_str(p, ", ");
            first = false;
            pv_key(p, name, depth);
            pv_str(p, "=");
            pv_value(p, oop->fields[tlKeySetIndexof(cls->fields, name)], depth + 1);
        }
        pv_str(p, ")");
        return;
    }
    if (tlUserClassIs(v)) { pv_str(p, "class "); pv_str(p, tlSymData(tlUserClassAs(v)->name)); return; }
    if (tlObjectIs(v)) {
        // fields sorted by name, as toString writes them
        tlObject* o = tlObjectAs(v);
        int n = tlObjectSize(o);
        int* order = malloc_atomic(sizeof(int) * (n + 1));
        int count = 0;
        for (int i = 0; i < n; i++) {
            tlHandle k = tlObjectKeyIter(o, i);
            if (k == s_class || !name_text(k)) continue;
            int at = count++;
            while (at > 0 && strcmp(name_text(tlObjectKeyIter(o, order[at - 1])), name_text(k)) > 0) {
                order[at] = order[at - 1];
                at--;
            }
            order[at] = i;
        }
        pv_str(p, "{");
        for (int i = 0; i < count && !p->full; i++) {
            if (i) pv_str(p, ", ");
            pv_key(p, tlObjectKeyIter(o, order[i]), depth);
            pv_str(p, "=");
            pv_value(p, tlObjectValueIter(o, order[i]), depth + 1);
        }
        pv_str(p, "}");
        return;
    }
    if (tlBClosureIs(v)) {
        const char* name = tlStringData(tlBCodeName(tlBClosureAs(v)->code));
        if (name && name[0]) { pv_str(p, "function "); pv_str(p, name); }
        else pv_str(p, "a function");
        return;
    }
    if (tlNativeIs(v)) { pv_str(p, "function "); pv_str(p, tlSymData(tlNativeName(tlNativeAs(v)))); return; }
    tlKind* kind = tl_kind(v);
    if (tlFloatIs(v)) { char b[80]; tlFloatCode(tl_double(v), b, sizeof(b)); pv_str(p, b); return; }
    if (kind && kind->name && (tlNumberIs(v) || tlBoolIs(v) || v == tlNull)) { pv_str(p, tl_str(v)); return; }
    pv_str(p, "<");
    pv_str(p, kind && kind->name? kind->name : "value");
    pv_str(p, ">");
}

// tl_preview(v): v written short, as hotel code: "text", [1, 2], {x=1}, Point(x=1, y=2); cut off
// with ... after about 40 characters (for error messages, see tlpreview in the live editor)
const char* tl_preview(tlHandle v) {
    Preview* p = malloc_atomic(sizeof(Preview));
    p->len = 0;
    p->full = false;
    pv_value(p, v, 0);
    if (p->full) { memcpy(p->buf + p->len, "...", 3); p->len += 3; }
    p->buf[p->len] = 0;
    return p->buf;
}

// ---- did you mean: the name closest to a name that is not known ----

// edit distance, counting a swap of two neighbours and a change of case as one
static int name_distance(const char* a, int n, const char* b, int m) {
    if (n > 60 || m > 60) return 99;
    int d[62][62];
    for (int i = 0; i <= n; i++) d[i][0] = i;
    for (int j = 0; j <= m; j++) d[0][j] = j;
    for (int i = 1; i <= n; i++) {
        for (int j = 1; j <= m; j++) {
            int cost = a[i - 1] == b[j - 1]? 0 : 1;
            int best = d[i - 1][j - 1] + cost;
            if (d[i - 1][j] + 1 < best) best = d[i - 1][j] + 1;
            if (d[i][j - 1] + 1 < best) best = d[i][j - 1] + 1;
            if (i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] && d[i - 2][j - 2] + 1 < best) {
                best = d[i - 2][j - 2] + 1;
            }
            d[i][j] = best;
        }
    }
    return d[n][m];
}

static const char* name_text(tlHandle name) {
    if (tlSymIs_(name)) return tlSymData(tlSymAs_(name));
    if (tlStringIs(name)) return tlStringData(tlStringAs(name));
    return null;
}

void tlSuggestInit(tlSuggest* s, const char* name) {
    s->name = name;
    s->best = null;
    s->distance = 99;
}

// consider candidate: close enough is a change of case, 1 edit for names of 3 or 4 characters, 2
// for longer ones
void tlSuggestAdd(tlSuggest* s, tlHandle candidate) {
    const char* c = name_text(candidate);
    if (!c || !c[0] || !s->name) return;
    if (c[0] == '_' && s->name[0] != '_') return;
    if (strcmp(c, s->name) == 0) return;
    int n = (int)strlen(s->name), m = (int)strlen(c);
    if (strcasecmp(c, s->name) == 0) { s->best = c; s->distance = 0; return; }
    // one letter off a name of one or two letters is mostly another name: `z` is no typo of `y`
    int max = n <= 2? 0 : n <= 4? 1 : 2;
    if (abs(n - m) > max) return;
    int d = name_distance(s->name, n, c, m);
    if (d <= max && d < s->distance) { s->best = c; s->distance = d; }
}

void tlSuggestAddKeys(tlSuggest* s, tlHashMap* map) {
    if (!map) return;
    tlMap* m = tlHashMapToMap(map);
    for (int i = 0; i < tlMapSize(m); i++) tlSuggestAdd(s, tlMapKeyIter(m, i));
}

// "; did you mean 'size'?" or ""
const char* tlSuggestText(tlSuggest* s) {
    if (!s->best) return "";
    int size = (int)strlen(s->best) + 24;
    char* buf = malloc_atomic(size);
    snprintf(buf, size, "; did you mean '%s'?", s->best);
    return buf;
}
