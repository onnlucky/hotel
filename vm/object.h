#ifndef _object_h_
#define _object_h_

#include "tl.h"

struct tlObject {
    tlHead head;
    tlKeySet* keys;
    tlHandle data[];
};

tlHandle tlObjectValueIter(const tlObject* object, int i);
tlHandle tlObjectKeyIter(const tlObject* object, int i);
bool tlObjectKeyValueIter(const tlObject* object, int i, tlHandle* keyp, tlHandle* valuep);

struct tlClass {
    tlHead head;
    tlSym name;
    tlKeySet* fields;
    tlClass* super;
    tlList* mixins; // a list of tlClasses or objects, while they can extend the functionality, they cannot add state (fields)
    tlObject* methods;
    tlObject* statics;
    tlHandle constructor; // when called as Example()
};

tlClass* tlClassFor(tlHandle value);

TL_REF_TYPE(tlUserClass);

//TL_REF_TYPE(tlUserObject); // cannot use this, as we want both mutable and immutable to work
typedef struct tlUserObject tlUserObject;
extern tlKind* tlUserObjectKind;
extern tlKind* tlMutableUserObjectKind;

static inline bool tlUserObjectIs(const tlHandle v) {
    return tl_kind(v) == tlUserObjectKind || tl_kind(v) == tlMutableUserObjectKind;
}
static inline tlUserObject* tlUserObjectAs(tlHandle v) {
    assert(tlUserObjectIs(v) || !v); return (tlUserObject*)v;
}
static inline tlUserObject* tlUserObjectCast(tlHandle v) {
    return tlUserObjectIs(v)?(tlUserObject*)v:null;
}

struct tlUserClass {
    tlHead head;
    tlSym name;
    bool mutable;          // has var fields (its own or inherited): compares by identity
    tlHandle constructor;
    tlList* extends;
    tlKeySet* fields;      // all fields, sorted like any KeySet; an object's slots follow it
    tlKeySet* varfields;   // the fields that may change after construction
    tlKeySet* hidden;      // inner classes: not part of equality, hashing or printing
    tlList* order;         // the field names in the order they were declared, bases first
    tlObject* methods;
    tlObject* classfields;
};

// for now, all user objects have locks, even though there are two kinds, mutable and immutable
// A slot that is not set yet is a C null. While the constructor runs, building lists the base
// classes whose constructor already ran (see _extend), and the object is sealed as soon as all its
// fields that are not var are set, or when its constructor returns; then unset slots become null.
// Only the constructor's own `this.x = ...` (_setfield) sets a field that is not var, and only once.
struct tlUserObject {
    tlLock lock;
    tlUserClass* cls;
    tlList* building;
    bool sealed;
    intptr_t epoch; // see journal.h
    tlHandle fields[];
};

tlUserClass* tlUserClassFor(tlUserObject* oop);

tlHandle userobjectResolve(tlUserObject* oop, tlSym name);
bool userobjectIsImmutableField(tlUserObject* oop, tlSym name);
tlHandle userclassResolveStatic(tlUserClass* cls, tlSym name);


uint32_t tlObjectHash(tlObject* object, tlHandle* unhashable);

tlHandle classResolveStatic(tlClass* cls, tlSym name);
tlHandle classResolve(tlClass* cls, tlSym name);
tlHandle objectResolve(tlObject* object, tlSym msg);

void class_init_first();
void object_init();
void class_init();

#endif
