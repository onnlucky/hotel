#ifndef _stack_h_
#define _stack_h_

typedef enum {
    TL_STACK_OK = 0,     // plenty of C stack left
    TL_STACK_UNWIND = 1, // the running task should unwind its C stack and resume from its heap frames
    TL_STACK_FULL = 2,   // no C stack left, and unwinding will not help
} tlStackState;

// call when a task starts running on this thread; pass the result to tlStackLeaveRun
char* tlStackEnterRun();
void tlStackLeaveRun(char* saved);

tlStackState tlStackCheck();

#endif
