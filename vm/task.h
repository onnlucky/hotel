#ifndef _task_h_
#define _task_h_

#include "tl.h"

typedef enum {
    TL_STATE_INIT = 0,  // only first time
    TL_STATE_READY = 1, // ready to be run (usually in vm->run_q)
    TL_STATE_RUN,       // running
    TL_STATE_WAIT,      // waiting in a lock or task queue
    TL_STATE_DONE,      // task is done, others can read its value
    TL_STATE_ERROR,     // task is done, value is actually an throw
} tlTaskState;

// TODO slim this one down ...
// TODO do we want tasks to know their "parent" for exceptions and such?
struct tlTask {
    tlHead head;
    tlWorker* worker;  // current worker that is working on this task
    lqentry entry;     // how it gets linked into a queues
    tlHandle waiting;   // a single tlTask* or a tlQueue* with many waiting tasks
    tlHandle waitFor;   // what this task is blocked on

    tlObject* locals;   // task local storage, for cwd, stdout etc ...
    tlHandle value;     // current value
    tlFrame* stack;     // current frame (== top of stack or current continuation)

    tlDebugger* debugger; // current debugger
    struct tlTrace* trace; // if set, the runs of traced bodies are recorded here (trace.c)
    tlList* swap;          // if set, code that runs other code when called: [code, to, ...] (see tlBCodeSwap)
    tlQueue* yields;      // for Task.add and Task.get

    // TODO remove these in favor a some flags
    tlTaskState state; // state it is currently in
    bool hasError;
    tlHandle errorValue; // the last value thrown, and errorStack its #StackTrace (see tlTaskError)
    tlHandle errorStack;
    tlHandle caughtHandler; // the handler that caught the last error (see tlTaskError)
    bool errorTraced; // a traced run recorded the error unwinding now (see tlTraceUnwind)
    bool read; // check if the task.value has been seen, if not, we log a message
    bool waitPassive; // true while waiting on another task via task.result (do not rethrow)
    bool background; // if running will it hold off exit? like unix daemon processes
    void* data;
    long ticks; // tasks will suspend/resume every now and then
    long limit; // tasks can have a tick limit
    long initLimit; // original limit set when task was created (inherited by child tasks)
    long maxdepth; // how deep function calls may recurse, 0 means unlimited
    double timelimit; // seconds the task may run before it throws "Out of time"; 0 unlimited, < 0 ran out
    double initTimelimit; // original time limit (inherited by child tasks)
    double runtime; // seconds the task ran in the slices before this one (only counted with a timelimit)
    double runstart; // when the slice it is running now started
    void* waitTimer; // active ev_timer while waiting in _io_wait (cancelled on abort)
    bool aborted; // set by tlTaskAbort: always throws "Out of quota", never pauses on limit
    bool ownLimit; // explicit limit given inside a limit-pausing journal: throws instead of pausing
    bool ownTimelimit; // explicit time limit given inside a limit-pausing journal: throws instead of pausing
    bool journalParked; // currently parked in a journal's parked list (skip schedulerAfterRun while paused)
    long id; // task id
    bool peeks; // calls values other tasks hold the lock of without waiting (_peek_locks)
    struct tlJournal* journal; // if set, changes to mutable values are recorded here (journal.h)
    struct tlTape* tape; // if set, outside effects are recorded here, and replayed (journal.h)
    int taping; // inside a recorded effect, effects inside it are not recorded themselves
    int precision; // digits of decimal results, plus one (0: the default); see tlTaskPrecision
    int rounding; // how decimal results are rounded (0: half away from zero); see tlTaskRounding
    uintptr_t stackbase;  // C stack position where the task started running (stack.c)
    uintptr_t stacklimit; // while the C stack stays above this, tlStackCheck has nothing to check
    struct tlScheduler* scheduler; // if set, this task (and children) is scheduled by this controller
    bool stepGranted;     // true when controller put this task on vm->run_q for one step
    tlHandle pendingKind; // string describing parked action ("start", "ready", "yield", "lock", "random")
    tlHandle pendingTarget; // lock (for "lock") or upto int (for "random"), else null
    bool pendingImmutable; // true when pending lock is a pure immutable field read
};

TL_REF_TYPE(tlScheduler);
bool tlSchedulerShouldPauseLock(tlTask* task);
bool tlSchedulerShouldPauseRandom(tlTask* task);
void tlSchedulerPauseLock(tlTask* task, tlHandle lock, bool immutable);
void tlSchedulerPauseRandom(tlTask* task, int upto);
int tlRngRange(tlTask* task, int upto);

void tlTaskRun(tlTask* task);
void tlTaskStart(tlTask* task);
bool tlTaskAbort(tlTask* task);
void tlTaskUnparkFromJournal(tlTask* task);
void tlEvioCancelTimer(tlTask* task);
bool tlTaskHasError(tlTask* task);
bool tlTaskIsDone(tlTask* task);

void tlTaskEval(tlTask* task, tlHandle v);
tlHandle tlTaskErrorTake(tlTask* task, char* str);

bool tlTaskTick(tlTask* task);

tlHandle tlTaskClearError(tlTask* task, tlHandle value);
tlHandle tlTaskError(tlTask* task, tlHandle error);

tlHandle tlTaskValue(tlTask* task);
tlFrame* tlTaskCurrentFrame(tlTask* task);
void tlTaskPushFrame(tlTask* task, tlFrame* frame);
void tlTaskPopFrame(tlTask* task, tlFrame* frame);
void tlTaskPushResume(tlTask* task, tlResumeCb resume, tlHandle value);
tlHandle tlTaskUnwindFrame(tlTask* task, tlFrame* upto, tlHandle value);

void tlTaskWaitNothing1(tlTask* task);
void tlTaskWaitNothing2(tlTask* task);

// default for Task.maxdepth, deep enough for anything sane, before using gigabytes of frames
#define TL_DEFAULT_MAX_DEPTH 1000000

void task_init();
void task_vm_default(tlVm* vm);

#endif
