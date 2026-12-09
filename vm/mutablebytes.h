#ifndef _mutablebytes_h_
#define _mutablebytes_h_

#include "tl.h"

TL_REF_TYPE(tlMutableBytes);

tlMutableBytes* tlMutableBytesFrom(const uint8_t* data, int len);
const uint8_t* tlMutableBytesData(tlMutableBytes* mb);
int tlMutableBytesSize(tlMutableBytes* mb);
intptr_t tlMutableBytesVersion(tlMutableBytes* mb);
void tlMutableBytesJournalExempt(tlMutableBytes* mb);

void mutablebytes_init();

#endif
