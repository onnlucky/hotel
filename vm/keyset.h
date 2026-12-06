#ifndef _keyset_h_
#define _keyset_h_

#include "tl.h"

struct tlKeySet {
    tlHead head;
    intptr_t size;
    tlHandle data[];
};

tlKeySet* tlKeySetFromList(tlList* list);

tlKeySet* tlKeySetCopy(tlKeySet* set, int size);
tlKeySet* tlKeySetDel(tlKeySet* set, tlSym key, int* at);

tlKeySet* tlKeySetUnion(tlKeySet* s1, tlKeySet* s2);
tlKeySet* tlKeySetIntersect(tlKeySet* s1, tlKeySet* s2);

bool tlKeySetIntersects(tlKeySet* s1, tlKeySet* s2);

int tlKeySetSize(tlKeySet* set);
int tlKeySetIndexof(tlKeySet* set, tlHandle key);

void keyset_init_first();
void keyset_init();

#endif
