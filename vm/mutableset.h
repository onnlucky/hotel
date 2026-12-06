#ifndef _mutableset_h_
#define _mutableset_h_

#include "tl.h"

tlMutableSet* tlMutableSetNew();
int tlMutableSetSize(tlMutableSet* set);
bool tlMutableSetHas(tlMutableSet* set, tlHandle v);
tlHandle tlMutableSetGet(tlMutableSet* set, int at);
int tlMutableSetAdd(tlTask* task, tlMutableSet* set, tlHandle v, tlHandle* unhashable);
bool tlMutableSetDel(tlTask* task, tlMutableSet* set, tlHandle v);
tlSet* tlMutableSetToSet(tlMutableSet* set);
tlList* tlMutableSetToList(tlMutableSet* set);
// a new MutableSet of set with other: op '|' is union, '&' intersect and '-' difference
tlHandle tlMutableSetOperation(tlTask* task, int op, tlMutableSet* set, tlHandle other);
// record set in the journal of task, before changing it (see journal.h)
void tlMutableSetRecord(tlTask* task, tlMutableSet* set);
// never record set in a journal
void tlMutableSetJournalExempt(tlMutableSet* set);
intptr_t tlMutableSetVersion(tlMutableSet* set);

void mutableset_init();

#endif
