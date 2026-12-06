#ifndef _set_h_
#define _set_h_

#include "tl.h"

// an immutable set of values, in the order they were added; see hashed.h
struct tlSet {
    tlHead head;
    uint32_t size;
    uint32_t len;    // slots in the index after data, 0 if none
    tlHandle data[];
};

tlSet* tlSetFromList(tlList* list, tlHandle* unhashable);
tlSet* tlSetUnion(tlSet* s1, tlSet* s2);
tlSet* tlSetIntersect(tlSet* s1, tlSet* s2);

void set_init();

#endif
