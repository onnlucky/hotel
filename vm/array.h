#ifndef _array_h_
#define _array_h_

#include "tl.h"

void array_init();
// never record array in a journal (see journal.h)
void tlArrayJournalExempt(tlArray* array);
intptr_t tlArrayVersion(tlArray* array);
tlArray* tlArraySet(tlArray* array, int i, tlHandle v);

#endif
