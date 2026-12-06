#ifndef _map_h_
#define _map_h_

#include "tl.h"

// an immutable map, its entries in the order they were added; see hashed.h
struct tlMap {
    tlHead head;
    uint32_t size;
    uint32_t len;    // slots in the index after data, 0 if none
    tlHandle data[]; // key, value, key, value, ...
};

tlMap* tlMapFrom(const tlHandle* kv, int n, tlHandle* unhashable);
tlMap* tlMapSet(tlMap* map, tlHandle key, tlHandle v, tlHandle* unhashable);
tlMap* tlMapDel(tlMap* map, tlHandle key);
tlSet* tlMapKeys(tlMap* map);
tlList* tlMapValues(tlMap* map);

void map_init();

#endif
