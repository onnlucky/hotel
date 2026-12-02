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

static __thread char* stack_low;  // lowest usable address of this thread's C stack
static __thread ptrdiff_t budget; // how much a task may use before unwinding
static __thread char* run_base;   // C stack position where the current task started running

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

char* tlStackEnterRun() {
    char here;
    char* saved = run_base;
    run_base = &here;
    return saved;
}

void tlStackLeaveRun(char* saved) {
    run_base = saved;
}

tlStackState tlStackCheck() {
    char here;
    if (!stack_low) stackInit();
    char* at = &here;
    ptrdiff_t used = run_base? run_base - at : 0;
    ptrdiff_t left = at - stack_low;
    if (left < RESERVE) return used > MIN_PROGRESS? TL_STACK_UNWIND : TL_STACK_FULL;
    if (used > budget) return TL_STACK_UNWIND;
    return TL_STACK_OK;
}
