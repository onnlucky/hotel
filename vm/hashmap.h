#ifndef _hashmap_h_
#define _hashmap_h_

#include "tl.h"

void hashmap_init();
// record map in the journal of task, before changing it (see journal.h)
bool tlHashMapRecord(tlTask* task, tlHashMap* map);
intptr_t tlHashMapVersion(tlHashMap* map);
int tlHashMapSize(tlHashMap* map);
// never record map in a journal
void tlHashMapJournalExempt(tlHashMap* map);

#endif
