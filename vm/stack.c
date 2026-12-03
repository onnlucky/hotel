// author: Onne Gorter, license: MIT (see license.txt)

// C stack accounting
//
// Hotel frames live on the heap, but while a task runs, calls nest on the C stack
// (beval -> tlInvoke -> beval ...). That is fast, but deep recursion would overflow the
// thread's C stack long before any quota is reached. tlInvoke asks tlStackCheck() how much
// C stack the running task has used; when it is too much, the task unwinds its C stack (its
// frames are already on the heap) and resumes from tlTaskRun with a fresh C stack.

#define _GNU_SOURCE // for pthread_getattr_np on linux
#include <pthread.h>
#include <stddef.h>
#include <stdint.h>

#include "stack.h"

// never let a task use more than this much C stack between unwinds
#define MAX_BUDGET (1024 * 1024)
// always leave this much C stack free for natives, the gc, printing errors, etc.
#define RESERVE (64 * 1024)
// below this much use, unwinding does not help, the stack is full from elsewhere
#define MIN_PROGRESS (8 * 1024)

// Thread locals are only read when a task starts running, or when the stack gets deep: on macOS
// reading a __thread variable is a function call (_tlv_get_addr), too slow for every invoke.
static __thread char* stack_low;  // lowest usable address of this thread's C stack
static __thread ptrdiff_t budget; // how much a task may use before unwinding

static void stackInit() {
    char here;
    size_t size = 0;
    char* low = 0;
#ifdef __APPLE__
    pthread_t self = pthread_self();
    size = pthread_get_stacksize_np(self);
    low = (char*)pthread_get_stackaddr_np(self) - size;
#else
    pthread_attr_t attr;
    if (pthread_getattr_np(pthread_self(), &attr) == 0) {
        void* addr = 0;
        pthread_attr_getstack(&attr, &addr, &size);
        pthread_attr_destroy(&attr);
        low = addr;
    }
#endif
    // sanity: we must be inside the stack we found, otherwise assume a small stack
    if (!low || size < 4 * RESERVE || &here <= low || &here > low + size) {
        size = 256 * 1024;
        low = &here - size + RESERVE;
    }
    stack_low = low;
    budget = size / 4;
    if (budget > MAX_BUDGET) budget = MAX_BUDGET;
}

tlStackRun tlStackEnterRun(tlTask* task) {
    char here;
    if (!stack_low) stackInit();
    tlStackRun saved = { task->stackbase, task->stacklimit };
    uintptr_t base = (uintptr_t)&here;
    uintptr_t unwind = base - budget;                   // used more than the budget
    uintptr_t full = (uintptr_t)stack_low + RESERVE;    // too little stack left
    task->stackbase = base;
    task->stacklimit = unwind > full? unwind : full;
    return saved;
}

void tlStackLeaveRun(tlTask* task, tlStackRun saved) {
    task->stackbase = saved.base;
    task->stacklimit = saved.limit;
}

// below task->stacklimit, or not inside tlTaskRun: work out the state
tlStackState tlStackCheckSlow(tlTask* task) {
    char here;
    if (!stack_low) stackInit();
    char* at = &here;
    ptrdiff_t used = task->stackbase? (ptrdiff_t)(task->stackbase - (uintptr_t)at) : 0;
    ptrdiff_t left = at - stack_low;
    if (left < RESERVE) return used > MIN_PROGRESS? TL_STACK_UNWIND : TL_STACK_FULL;
    if (used > budget) return TL_STACK_UNWIND;
    return TL_STACK_OK;
}
