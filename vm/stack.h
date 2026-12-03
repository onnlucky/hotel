#ifndef _stack_h_
#define _stack_h_

#include <stdint.h>
#include "tl.h"
#include "task.h"

typedef enum {
    TL_STACK_OK = 0,     // plenty of C stack left
    TL_STACK_UNWIND = 1, // the running task should unwind its C stack and resume from its heap frames
    TL_STACK_FULL = 2,   // no C stack left, and unwinding will not help
} tlStackState;

typedef struct { uintptr_t base; uintptr_t limit; } tlStackRun;

// call when a task starts running on this thread; pass the result to tlStackLeaveRun
tlStackRun tlStackEnterRun(tlTask* task);
void tlStackLeaveRun(tlTask* task, tlStackRun saved);

tlStackState tlStackCheckSlow(tlTask* task);

// called on every invoke: usually a single compare against the limit tlStackEnterRun set
static inline tlStackState tlStackCheck(tlTask* task) {
    char here;
    if (task->stacklimit && (uintptr_t)&here > task->stacklimit) return TL_STACK_OK;
    return tlStackCheckSlow(task);
}

#endif
