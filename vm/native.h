#ifndef _native_h_
#define _native_h_

#include "tl.h"

struct tlNative {
    tlHead head;
    tlNativeCb native;
    tlSym name;
    unsigned lazy; // bit n set: positional argument n is passed unevaluated, see tlNativeNewLazy
    unsigned undef; // bit n set: argument n may be undefined (~0: all), else passing one throws
};
tlNative* tlNativeNew(tlNativeCb native, tlSym name);
tlSym tlNativeName(tlNative* fn);

void native_init_first();
void native_init();

#endif
