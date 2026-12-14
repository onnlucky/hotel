#ifndef _error_h_
#define _error_h_

#include "tl.h"

TL_REF_TYPE(tlStackTrace);
struct tlStackTrace {
    tlHead head;
    intptr_t size;
    tlTask* task;
    tlHandle entries[];
    // [frame, pc, ...] so size * 2 is entries.length; the pc as a tlInt, as the frame goes on
    // running when the error is caught below it; frames left out of a deep stack as [null, count]
};

tlStackTrace* tlStackTraceNew(tlTask* task, tlFrame* stack, int skip);
tlStackTrace* tlUndefinedOrigin(tlTask* task, tlHandle undefined);
// the #StackTrace of an error, an object with a stack field (like Error), or null
tlStackTrace* tlErrorStack(tlHandle err);

tlHandle tlDeadlockErrorThrow(tlTask* task, tlArray* tasks);

tlStackTrace* tlErrorAttachStack(tlTask* task, tlHandle _err, tlFrame* frame);

void error_init();
void error_vm_default(tlVm* vm);

#endif
