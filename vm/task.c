// author: Onne Gorter, license: MIT (see license.txt)

// hotel lightweight tasks
//
// All execution happens in the context of a task, much like a thread, but much more light weight.
// A task is executed by a worker, and a worker belongs to a vm.
// If a task is waiting, it is assigned the vm->waiter "worker"
//
// Anything mutable needs to be owned by the task, before it can act upon it.
//
// If a task is waiting, it records what is is waiting on, this is used for deadlock detection.

#include <time.h>
#include "../llib/lqueue.h"

#include "platform.h"
#include "task.h"
#include "journal.h"
#include "trace.h"
#include "bcode.h"

#include "value.h"
#include "worker.h"
#include "vm.h"
#include "frame.h"
#include "error.h"
#include "bcode.h"
#include "stack.h"

#define START_TICKS 10000

tlHandle tlresult_get(tlHandle v, int at);
void print_backtrace(tlFrame*);

tlResult* tlresult_new(tlArgs* args);
tlResult* tlresult_new_skip(tlArgs* args);
void tlresult_set_(tlResult* res, int at, tlHandle v);

bool tlLockIs(tlHandle v);
tlLock* tlLockAs(tlHandle v);
tlLock* tlLockCast(tlHandle v);
tlTask* tlLockOwner(tlLock* lock);

void tlDebuggerTaskDone(tlDebugger* debugger, tlTask* task);

static tlKind _tlTaskKind;
tlKind* tlTaskKind;

static tlKind _tlSchedulerKind;
tlKind* tlSchedulerKind;

struct tlScheduler {
    tlHead head;
    tlTask** ready;
    int readyCount;
    int readyCap;
    tlArray* joins; // pairs [waiter, target] recorded on task.wait / task.result
    tlTask* active;
    tlTask* controller;
    tlHandle event;
    tlHandle target;
    bool pauseOnLock;
    bool pauseOnRandom;
    bool waitMode;
};

static void tlSchedulerPark(tlTask* task) {
    tlScheduler* sched = task->scheduler;
    assert(sched);
    for (int i = 0; i < sched->readyCount; i++) {
        if (sched->ready[i] == task) return;
    }
    if (sched->readyCount == sched->readyCap) {
        sched->readyCap = sched->readyCap ? sched->readyCap * 2 : 8;
        sched->ready = realloc(sched->ready, sched->readyCap * sizeof(tlTask*));
        assert(sched->ready);
    }
    sched->ready[sched->readyCount++] = task;
    if (sched->waitMode && sched->controller) {
        sched->waitMode = false;
        tlTask* ctrl = sched->controller;
        sched->controller = null;
        ctrl->value = sched;
        tlTaskReady(ctrl);
    }
}

static void tlSchedulerAfterRun(tlTask* task) {
    tlScheduler* sched = task->scheduler;
    sched->active = null;
    tlTask* ctrl = sched->controller;
    sched->controller = null;
    if (!ctrl) return;

    tlHandle ev = sched->event;
    tlHandle tgt = sched->target;
    if (!ev) {
        if (task->state == TL_STATE_DONE) {
            ev = tlSTR("done");
            tgt = task->value;
        } else if (task->state == TL_STATE_ERROR) {
            ev = tlSTR("error");
            tgt = task->value;
        } else if (task->state == TL_STATE_WAIT) {
            ev = tlSTR("wait");
            tgt = task->waitFor;
        } else {
            ev = tlSTR("yield");
            tgt = null;
        }
    }
    sched->event = null;
    sched->target = null;

    tlObject* res = tlObjectEmpty();
    res = tlObjectSet(res, tlSYM("event"), ev);
    res = tlObjectSet(res, tlSYM("target"), tlOR_NULL(tgt));
    res = tlObjectSet(res, tlSYM("task"), task);
    ctrl->value = res;
    tlTaskReady(ctrl);
}

bool tlSchedulerShouldPauseLock(tlTask* task) {
    return task && task->scheduler && task->scheduler->pauseOnLock;
}

bool tlSchedulerShouldPauseRandom(tlTask* task) {
    return task && task->scheduler && task->scheduler->pauseOnRandom;
}

void tlSchedulerPauseLock(tlTask* task, tlHandle lock, bool immutable) {
    task->pendingKind = tlSTR("lock");
    task->pendingTarget = lock;
    task->pendingImmutable = immutable;
    task->scheduler->event = tlSTR("lock");
    task->scheduler->target = lock;
    tlTaskWaitFor(task, null);
    tlTaskReady(task);
}

void tlSchedulerPauseRandom(tlTask* task, int upto) {
    tlHandle n = tlINT(upto);
    task->pendingKind = tlSTR("random");
    task->pendingTarget = n;
    task->pendingImmutable = false;
    task->scheduler->event = tlSTR("random");
    task->scheduler->target = n;
    tlTaskWaitFor(task, null);
    tlTaskReady(task);
}

tlVm* tlVmCurrent(tlTask* task) {
    return task->worker->vm;
}
tlWorker* tlWorkerCurrent(tlTask* task) {
    return task->worker;
}

tlVm* tlTaskGetVm(tlTask* task) {
    assert(tlTaskIs(task));
    assert(task->worker);
    assert(task->worker->vm);
    assert(tlVmIs(task->worker->vm));
    return task->worker->vm;
}

void tlVmScheduleTask(tlVm* vm, tlTask* task) {
    lqueue_put(&vm->run_q, &task->entry);
}

tlTask* tlTaskFromEntry(lqentry* entry) {
    if (!entry) return null;
    return (tlTask*)(((char *)entry) - ((intptr_t) &((tlTask*)0)->entry));
}
lqentry* tlTaskGetEntry(tlTask* task) {
    return &task->entry;
}

TL_REF_TYPE(tlWaitQueue);
static tlKind _tlWaitQueueKind = { .name = "WaitQueue" };
tlKind* tlWaitQueueKind;
struct tlWaitQueue {
    tlHead head;
    lqueue wait_q;
};
tlWaitQueue* tlWaitQueueNew() {
    return tlAlloc(tlWaitQueueKind, sizeof(tlWaitQueue));
}
void tlWaitQueueAdd(tlWaitQueue* queue, tlTask* task) {
    lqueue_put(&queue->wait_q, &task->entry);
}
tlTask* tlWaitQueueGet(tlWaitQueue* queue) {
    return tlTaskFromEntry(lqueue_get(&queue->wait_q));
}


void assert_backtrace(tlFrame* frame) {
    int i = 5000;
    while (i-- && frame) frame = frame->caller;
    if (frame) fatal("STACK CORRUPTED");
}

static tlHandle tlTaskDone(tlTask* task);

void tlWorkerBind(tlWorker* worker, tlTask* task) {
    trace("BIND: %s", tl_str(task));
    assert(task);
    assert(task->worker != worker);
    task->worker = worker;
}

void tlWorkerUnbind(tlWorker* worker, tlTask* task) {
    trace("UNBIND: %s", tl_str(task));
    assert(task);
    //assert(task->worker);
    //assert(task->worker == task->worker->vm->waiter);
}

void print_backtrace(tlFrame* frame) {
    while (frame) {
        print("%p", frame);
        frame = frame->caller;
    }
}

// after a worker has picked a task from the run queue, it will run it
// that means sometimes when returning from resumecb, the task might be in other queues
// at that point any other worker could aready have picked up this task
static void taskRun(tlTask* task);

static double monotonicNow() {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
}

void tlTaskRun(tlTask* task) {
    // record where on the C stack this task started, see stack.c
    tlStackRun saved = tlStackEnterRun(task);
    // a task with a time limit counts the time it runs, not the time it waits (see tlTaskTick)
    bool timed = task->timelimit > 0;
    if (timed) task->runstart = monotonicNow();
    taskRun(task);
    if (timed) task->runtime += monotonicNow() - task->runstart;
    tlStackLeaveRun(task, saved);
    if (task->scheduler && task->scheduler->active == task && !task->journalParked) {
        tlSchedulerAfterRun(task);
    }
}

static void taskRun(tlTask* task) {
    trace(">>> running %s <<<", tl_str(task));
    assert(task->state == TL_STATE_READY);
    assert(task->worker);

    assert(task->value);
    assert(task->stack);

    task->state = TL_STATE_RUN;
    // the live editor can pause the tasks of a statement (see journal.h)
    if (task->journal && tlJournalParks(task)) return;

    while (task->stack) {
        if (tlTaskHasError(task)) {
            tlFrame* unwind = task->stack;
            task->stack = unwind->caller;
            trace("%p unwinding with error: %p %s", task, unwind, tl_repr(task->value));
            if (unwind->resumecb) {
                tlHandle v = unwind->resumecb(task, unwind, null, task->value);
                assert(!v);
                UNUSED(v);
            }
        } else {
            tlFrame* running = task->stack;
            trace("%p resuming with value: %p %s", task, running, tl_repr(task->value));
            assert(running->resumecb);
            tlHandle v = running->resumecb(task, running, task->value, null);
            if (v) {
                task->value = v;
                assert(task->stack == running->caller);
            } else {
                if (task->state != TL_STATE_RUN) {
                    assert(task->value);
                    return;
                }
            }
        }
    }

    assert(task->value);
    tlTaskDone(task);
}

static void taskFinalize(tlHandle handle) {
    tlTask* task = tlTaskAs(handle);
    if (!task->read && tlTaskHasError(task)) {
        // TODO write into special uncaught exception queue
        warning("uncaught exception: %s", tl_repr(task->value));
    }
}

tlTask* tlTaskNew(tlVm* vm, tlObject* locals) {
    tlTask* task = tlAlloc(tlTaskKind, sizeof(tlTask));
    assert(task->state == TL_STATE_INIT);
    task->id = a_inc(&vm->nexttaskid);
    task->worker = vm->waiter;
    task->locals = locals;
    task->ticks = START_TICKS;
    task->maxdepth = TL_DEFAULT_MAX_DEPTH;
    trace("new %s", tl_str(task));
    return task;
}

static tlHandle resumeTaskEval(tlTask* task, tlFrame* frame, tlHandle value, tlHandle error) {
    if (!value) return null;
    tlTaskPopFrame(task, frame);
    return tlEval(task, value);
}

void tlTaskEval(tlTask* task, tlHandle v) {
    trace("on %s eval %s", tl_str(task), tl_str(v));
    task->value = v;
    tlTaskPushFrame(task, tlFrameAlloc(resumeTaskEval, sizeof(tlFrame)));
}

tlHandle tlTaskErrorTake(tlTask* task, char* str) {
    return tlTaskError(task, tlStringFromTake(str, 0));
}

bool tlTaskIsDone(tlTask* task) {
    return task->state == TL_STATE_DONE || task->state == TL_STATE_ERROR;
}
tlHandle tlTaskGetThrowValue(tlTask* task) {
    assert(tlTaskIsDone(task));
    if (tlTaskHasError(task)) return task->value;
    return null;
}

tlHandle tlTaskGetValue(tlTask* task) {
    assert(task->state >= TL_STATE_WAIT);
    if (tlTaskHasError(task)) return null;
    return tlFirst(task->value);
}

void tlTaskSetValue(tlTask* task, tlHandle h) {
    assert(task->state >= TL_STATE_WAIT);
    assert(!tlTaskHasError(task));
    task->value = h;
}

tlHandle tlTaskValue(tlTask* task) {
    return task->value;
}

void tlTaskEnqueue(tlTask* task, lqueue* q) {
    lqueue_put(q, &task->entry);
}
tlTask* tlTaskDequeue(lqueue* q) {
    return tlTaskFromEntry(lqueue_get(q));
}

// TODO all this deadlock checking needs to thread more carefully
static tlTask* taskForLocked(tlHandle on) {
    if (!on) return null;
    if (tlTaskIs(on)) return tlTaskAs(on);
    if (tlLockIs(on)) return tlLockOwner(tlLockAs(on));
    fatal("not implemented yet: %s", tl_str(on));
    return null;
}
static bool checkDeadlock(tlTask* task, tlHandle on) {
    tlTask* other = taskForLocked(on);
    if (other == task) { trace("DEADLOCK: %s", tl_str(other)); return true; }
    if (!other) return false;
    if (other->state != TL_STATE_WAIT) return false;
    if (other->waitFor == on) return false; // if a task waits on an object or such ...
    return checkDeadlock(task, other->waitFor);
}
static tlArray* deadlocked(tlTask* task, tlHandle on) {
    tlArray* array = tlArrayNew();
    tlArrayAdd(array, task);
    while (true) {
        tlTask* other = taskForLocked(on);
        if (other == task) break;
        assert(other);
        assert(other->state == TL_STATE_WAIT);
        assert(other->waitFor != on);
        tlArrayAdd(array, other);
        on = other->waitFor;
    }
    return array;
}

tlArray* tlTaskWaitFor(tlTask* task, tlHandle on) {
    assert(tlTaskIs(task));
    assert(task->state == TL_STATE_RUN);
    assert(task->value);
    trace("%s.value: %s", tl_str(task), tl_str(task->value));
    tlVm* vm = tlTaskGetVm(task);
    task->state = TL_STATE_WAIT;
    task->waitFor = on;

    if (checkDeadlock(task, on)) {
        task->state = TL_STATE_RUN;
        return deadlocked(task, on);
    }

    if (!tlWorkerIsBound(task->worker)) task->worker = vm->waiter;
    a_dec(&vm->runnable);
    return null;
}

void tlTaskWaitNothing1(tlTask* task) {
    assert(tlTaskIs(task));
    assert(task->state == TL_STATE_RUN);
    trace("%s.value: %s", tl_str(task), tl_str(task->value));
    tlVm* vm = tlTaskGetVm(task);
    task->state = TL_STATE_WAIT;
    task->waitFor = null;
    if (!tlWorkerIsBound(task->worker)) task->worker = vm->waiter;
}
void tlTaskWaitNothing2(tlTask* task) {
    tlVm* vm = tlTaskGetVm(task);
    a_dec(&vm->runnable);
}

void tlTaskReady(tlTask* task) {
    trace("%s.value: %s", tl_str(task), tl_str(task->value));
    assert(tlTaskIs(task));
    assert(task->state == TL_STATE_WAIT);
    assert(task->stack);
    if (task->scheduler && !task->stepGranted) {
        task->waitFor = null;
        if (!task->pendingKind) {
            task->pendingKind = tlSTR("ready");
            task->pendingTarget = null;
        }
        tlSchedulerPark(task);
        return;
    }
    task->stepGranted = false;
    tlVm* vm = tlTaskGetVm(task);
    task->waitFor = null;
    a_inc(&vm->runnable);
    task->state = TL_STATE_READY;
    if (tlWorkerIsBound(task->worker)) {
        tlWorkerSignal(task->worker);
    } else {
        task->worker = null;
        lqueue_put(&vm->run_q, &task->entry);
    }
}

tlTask* tlTaskWaitExternal(tlTask* task) {
    tlVm* vm = tlTaskGetVm(task);
    if (!task->background) a_inc(&vm->waitevent);
    tlTaskWaitFor(task, null);
    return task;
}

void tlTaskReadyExternal(tlTask* task) {
    tlVm* vm = tlTaskGetVm(task);
    if (!task->background) a_dec(&vm->waitevent);
    tlTaskReady(task);
    if (vm->signalcb) vm->signalcb();
}

void tlTaskStart(tlTask* task) {
    trace("%s", tl_str(task));
    assert(tlTaskIs(task));
    assert(task->state == TL_STATE_INIT);
    assert(task->stack);
    if (task->journal) tlJournalAddTask(task->journal, task);
    tlVm* vm = tlTaskGetVm(task);
    a_inc(&vm->tasks);
    if (task->scheduler) {
        task->worker = vm->waiter;
        task->state = TL_STATE_WAIT;
        task->waitFor = null;
        task->pendingKind = tlSTR("start");
        task->pendingTarget = null;
        tlSchedulerPark(task);
        return;
    }
    a_inc(&vm->runnable);
    task->worker = null;
    task->state = TL_STATE_READY;
    lqueue_put(&vm->run_q, &task->entry);
}

void tlTaskCopyValue(tlTask* task, tlTask* other) {
    trace("%p take value: %s%s", other, tl_str(other->value), tlTaskHasError(other)? " (error)":"");
    assert(task->value);
    bool passive = task->waitPassive;
    task->waitPassive = false;
    task->value = other->value;
    if (passive) {
        task->hasError = false;
    } else {
        task->hasError = other->hasError;
        if (other->hasError) {
            task->errorValue = other->errorValue;
            task->errorStack = other->errorStack;
        }
    }
    other->read = true;
}

static void signalWaiters(tlTask* task) {
    assert(tlTaskIsDone(task));
    while (true) {
        tlHandle waiting = A_PTR(a_swap(A_VAR(task->waiting), 0));
        if (!waiting) return;
        if (tlTaskIs(waiting)) {
            tlTaskCopyValue(tlTaskAs(waiting), task);
            tlTaskReady(tlTaskAs(waiting));
            return;
        }
        tlWaitQueue* queue = tlWaitQueueAs(waiting);
        while (true) {
            tlTask* waiter = tlWaitQueueGet(queue);
            if (!waiter) return;
            tlTaskCopyValue(waiter, task);
            tlTaskReady(waiter);
        }
    }
}
static void signalVm(tlTask* task) {
    if (tlTaskGetVm(task)->main == task) tlVmStop(tlTaskGetVm(task));
}

bool tlBlockingTaskIs(tlTask* task);
void tlBlockingTaskDone(tlTask* task);

static tlHandle tlTaskDone(tlTask* task) {
    trace("%p done: %s%s", task, tl_str(task->value), tlTaskHasError(task)? " (error)":"");
    assert(!task->stack);
    assert(task->value);
    assert(task->state == TL_STATE_RUN);
    // a task gives an undefined closed: its origin worked out while still the task's own
    if (!tlTaskHasError(task) && tlUndefinedIs(task->value)) task->value = tlUndefinedClose(task, task->value);
    task->state = tlTaskHasError(task)? TL_STATE_ERROR : TL_STATE_DONE;
    tlVm* vm = tlTaskGetVm(task);
    a_dec(&vm->tasks);
    a_dec(&vm->runnable);
    task->worker = vm->waiter;
    signalWaiters(task);
    signalVm(task);
    if (tlBlockingTaskIs(task)) tlBlockingTaskDone(task);
    if (task->debugger) tlDebuggerTaskDone(task->debugger, task);
    if (task->yields) tlQueueClose(task->yields);
    if (task->journal) tlJournalTaskDone(task);
    return tlTaskNotRunning;
}

tlFrame* tlTaskCurrentFrame(tlTask* task) {
    return task->stack;
}

void tlTaskPushFrame(tlTask* task, tlFrame* frame) {
    trace("%p push: %p", task, frame);
    assert(!tlTaskHasError(task));
    frame->caller = task->stack;
    frame->depth = frame->caller? frame->caller->depth : 0;
    task->stack = frame;
}

void tlTaskPushResume(tlTask* task, tlResumeCb resume, tlHandle value) {
    assert(!tlTaskHasError(task));
    tlFrame* frame = tlFrameAlloc(resume, sizeof(tlFrame));
    trace("%p push: %p value: %s", task, frame, tl_str(value));
    frame->caller = task->stack;
    frame->depth = frame->caller? frame->caller->depth : 0;
    task->stack = frame;
    task->value = value;
}

void tlTaskPopFrame(tlTask* task, tlFrame* frame) {
    trace("%p pop: %p (current: %p)", task, frame, frame->caller);
    assert(!tlTaskHasError(task));
    assert(task->stack == frame);
    task->stack = frame->caller;
}

tlHandle tlTaskUnwindFrame(tlTask* task, tlFrame* upto, tlHandle value) {
    assert(!tlTaskHasError(task));
    assert(value);
    assert(task->stack);

    tlFrame* frame = task->stack;
    task->stack = null; // to assert more down
    while (frame != upto) {
        if (!frame) fatal("error while unwinding frames");
        trace("%p forcefully unwinding: %p", task, frame);
        if (frame->resumecb) {
            tlHandle res = frame->resumecb(task, frame, null, null);
            UNUSED(res);
            assert(!res); // we don't want to see normal returns
            assert(!task->stack); // we don't want to see a stack being created
        }
        frame = frame->caller;
    }

    task->stack = upto;
    task->value = value;
    trace("%p unwind done: %p", task, upto);
    return null;
}

bool tlTaskHasError(tlTask* task) {
    return task->hasError;
}

// is the task running the handler of the last error it caught (or something that handler called)
static bool inHandler(tlTask* task) {
    if (!task->caughtHandler) return false;
    for (tlFrame* frame = task->stack; frame; frame = frame->caller) {
        if (tlCodeFrameIs(frame) && tlCodeFrameFn(frame) == task->caughtHandler) return true;
    }
    return false;
}

// throw error: an Error gets a stack when it has none, and any other value thrown (but break and
// continue) gets one kept next to it in errorStack, so it is known where a thrown string came from;
// the same value thrown again in the handler that caught it keeps the stack of where it was first
// thrown. A traced run of the live editor records the error as it unwinds (see tlTraceUnwind)
tlHandle tlTaskError(tlTask* task, tlHandle error) {
    // a new error, not the one caught thrown again in its handler: no traced run has seen it yet
    if (error != task->errorValue || !inHandler(task)) task->errorTraced = false;
    tlStackTrace* stack = tlErrorAttachStack(task, error, task->stack);
    if (!stack && error != s_break && error != s_continue) {
        if (error == task->errorValue && task->errorStack && inHandler(task)) {
            stack = task->errorStack;
        } else {
            stack = tlStackTraceNew(task, task->stack, 0);
        }
    }
    if (stack) {
        task->errorValue = error;
        task->errorStack = stack;
    }
    task->value = error;
    task->hasError = true;
    return null;
}

tlHandle tlTaskClearError(tlTask* task, tlHandle value) {
    assert(tlTaskHasError(task));
    task->hasError = false;
    task->value = value;
    return null;
}

bool tlTaskTick(tlTask* task) {
    task->ticks -= 1;
    if (task->ticks <= 0) {
        task->ticks = START_TICKS;
        trace("%p out of ticks, resetting", task);
        return false;
    }
    if (task->limit) {
        if (task->limit == 1) {
            if (!task->aborted && !task->ownLimit) {
                tlJournal* root = tlJournalLimitPauseRoot(task->journal);
                if (root) {
                    tlJournalParkOnLimit(root, task, tlSTR("quota"));
                    return false;
                }
            }
            tlErrorThrow(task, tlSTR("Out of quota")); // an Error, like "Out of recursion"
            return false;
        }
        task->limit -= 1;
    }
    // the clock is read every 256 calls; once out of time, every call throws again (like the quota)
    if (task->timelimit < 0 || (task->timelimit > 0 && (task->ticks & 255) == 0 &&
            task->runtime + (monotonicNow() - task->runstart) > task->timelimit)) {
        if (!task->aborted && !task->ownTimelimit && task->timelimit > 0) {
            tlJournal* root = tlJournalLimitPauseRoot(task->journal);
            if (root) {
                tlJournalParkOnLimit(root, task, tlSTR("time"));
                return false;
            }
        }
        task->timelimit = -1;
        tlErrorThrow(task, tlSTR("Out of time"));
        return false;
    }
    return true;
}

// called by ! operator
static tlHandle _Task_new(tlTask* task, tlArgs* args) {
    assert(task->worker && task->worker->vm);

    tlHandle v = tlArgsBlock(args);
    if (!v) v = tlArgsGet(args, 0);
    if (tlCallableIs(v)) v = tlCallFrom(v, null);

    tlTask* ntask = tlTaskNew(tlTaskGetVm(task), task->locals);
    ntask->maxdepth = task->maxdepth;
    ntask->limit = task->initLimit;
    ntask->initLimit = task->initLimit;
    ntask->timelimit = task->initTimelimit;
    ntask->initTimelimit = task->initTimelimit;
    ntask->precision = task->precision;
    ntask->rounding = task->rounding;
    ntask->ownLimit = task->ownLimit;
    ntask->ownTimelimit = task->ownTimelimit;
    ntask->journal = task->journal;
    ntask->tape = task->tape;
    ntask->trace = task->trace;
    ntask->swap = task->swap;
    ntask->scheduler = task->scheduler;
    tlTaskEval(ntask, v);
    tlTaskStart(ntask);
    return ntask;
}

//. object Task: all code is executed on a task, you can get to this task by calling #Task.current

//. new(limit, depth, time): create a new task
//. [limit] how many calls the task may make before it throws "Out of quota", default unlimited
//. [time] how many seconds the task may run before it throws "Out of time", default unlimited;
//. only the time it runs counts, not the time it waits (for io, or other tasks)
//. [depth] how deep its function calls may recurse before it throws "Out of recursion",
//. 0 is unlimited, default is the depth limit of the current task
//. [journal] a journal from #_journal_new that records the changes the task makes to var slots,
//. Arrays and HashMaps, so #_journal_undo can put them back; default is that of the current task,
//. null records nothing
//. [tape] a tape from #_tape_new that records outside effects (io, time), to replay them when the
//. task does them again (see #io.effect); default is that of the current task, null records nothing
//. [trace] a trace from #_trace_new that records what the functions and blocks the live editor
//. registered did (see vm/trace.c); default is that of the current task, null records nothing
//. [swap] a list of pairs [code, to]: in the task (and the tasks it starts) a call of a function
//. whose code is code (or that of a function) runs to instead, new code in the scope of the function
//. (compiled in a scope laid out the same, see #_closure_with_code); undefined returns undefined
//. without running anything, a String throws it. The live editor runs a focused call with the code
//. as edited; default is that of the current task, null swaps nothing
//. > t = Task.new(100_000, depth=1000)
//. > t.run: loop: 1 + 1
//. > t.value  #. throws "Out of quota"
static tlHandle _Task_new_none(tlTask* task, tlArgs* args) {
    tlTask* ntask = tlTaskNew(tlVmCurrent(task), task->locals);
    bool inLimitPause = tlJournalLimitPauseRoot(task->journal) != null;
    tlHandle lim = tlArgsGet(args, 0);
    if (!lim || tlUndefinedIs(lim)) {
        ntask->limit = task->initLimit;
        ntask->initLimit = task->initLimit;
        ntask->ownLimit = task->ownLimit;
    } else if (tlNullIs(lim)) {
        ntask->limit = 0;
        ntask->initLimit = 0;
        ntask->ownLimit = inLimitPause;
    } else {
        ntask->limit = tl_int_or(lim, -1) + 1; // 0 means disabled, 1 means at limit, so off by one ...
        ntask->initLimit = ntask->limit;
        ntask->ownLimit = inLimitPause;
    }
    ntask->maxdepth = tl_int_or(tlArgsGetNamed(args, tlSYM("depth")), task->maxdepth);
    ntask->precision = task->precision;
    ntask->rounding = task->rounding;
    if (ntask->maxdepth < 0) TL_THROW("depth must be >= 0");
    ntask->timelimit = task->initTimelimit;
    ntask->initTimelimit = task->initTimelimit;
    ntask->ownTimelimit = task->ownTimelimit;
    tlHandle time = tlArgsGetNamed(args, tlSYM("time"));
    if (time && !tlUndefinedIs(time)) {
        if (tlNullIs(time)) {
            ntask->timelimit = 0;
            ntask->initTimelimit = 0;
            ntask->ownTimelimit = inLimitPause;
        } else if (!tlNumberIs(time) || tl_double(time) < 0) {
            TL_THROW("time must be a number of seconds >= 0");
        } else {
            ntask->timelimit = tl_double(time);
            ntask->initTimelimit = ntask->timelimit;
            ntask->ownTimelimit = inLimitPause;
        }
    }
    ntask->journal = task->journal;
    tlHandle journal = tlArgsGetNamed(args, tlSYM("journal"));
    if (journal && !tlUndefinedIs(journal)) {
        if (tlNullIs(journal)) ntask->journal = null;
        else if (tlJournalIs(journal)) ntask->journal = tlJournalAs(journal);
        else TL_THROW("journal must be a Journal or null");
    }
    ntask->tape = task->tape;
    tlHandle tape = tlArgsGetNamed(args, tlSYM("tape"));
    if (tape && !tlUndefinedIs(tape)) {
        if (tlNullIs(tape)) ntask->tape = null;
        else if (tlTapeIs(tape)) ntask->tape = tlTapeAs(tape);
        else TL_THROW("tape must be a Tape or null");
    }
    ntask->trace = task->trace;
    tlHandle trace = tlArgsGetNamed(args, tlSYM("trace"));
    if (trace && !tlUndefinedIs(trace)) {
        if (tlNullIs(trace)) ntask->trace = null;
        else if (tlTraceIs(trace)) ntask->trace = tlTraceAs(trace);
        else TL_THROW("trace must be a Trace or null");
    }
    ntask->swap = task->swap;
    tlHandle swap = tlArgsGetNamed(args, tlSYM("swap"));
    if (swap && !tlUndefinedIs(swap)) {
        if (tlNullIs(swap)) ntask->swap = null;
        else if (!(ntask->swap = tlBCodeSwapList(task, swap))) return null;
    }
    ntask->scheduler = task->scheduler;
    tlHandle sched = tlArgsGetNamed(args, tlSYM("scheduler"));
    if (sched && !tlUndefinedIs(sched)) {
        if (tlNullIs(sched)) ntask->scheduler = null;
        else if (tlSchedulerIs(sched)) ntask->scheduler = tlSchedulerAs(sched);
        else TL_THROW("scheduler must be a Scheduler or null");
    }
    return ntask;
}

//. run: run some code on a new task
//. > Task.new.run: print "hello"
static tlHandle _task_run(tlTask* task, tlArgs* args) {
    tlTask* other = tlTaskAs(tlArgsTarget(args));
    if (other->state != TL_STATE_INIT) TL_THROW("cannot reuse tasks");

    tlHandle v = tlArgsBlock(args);
    if (!v) v = tlArgsGet(args, 0);
    if (tlCallableIs(v)) v = tlCallFrom(v, null);

    tlTaskEval(other, v);
    tlTaskStart(other);
    return other;
}

//. current: return the current #Task
static tlHandle _Task_current(tlTask* task, tlArgs* args) {
    return task;
}

//. id: return the current #Task id
static tlHandle _Task_id(tlTask* task, tlArgs* args) {
    return tlNUM(task->id);
}

//. errorStack: the #StackTrace of the last value this task threw (or got from a task it waited
//. for), also for values that are not an Error (`throw "boom"`); null when it threw nothing
static tlHandle _task_errorStack(tlTask* task, tlArgs* args) {
    tlTask* other = tlTaskAs(tlArgsTarget(args));
    if (!other) TL_THROW("expected a Task");
    return tlOR_NULL(other->errorStack);
}

//. stacktrace: return a #StackTrace representing the call stack of the current task
static tlHandle _Task_stacktrace(tlTask* task, tlArgs* args) {
    int skip = tl_int_or(tlArgsGet(args, 0), 0);
    return tlStackTraceNew(task, tlTaskCurrentFrame(task), skip);
}

static tlHandle _Task_bindToThread(tlTask* task, tlArgs* args) {
    tlTaskWaitFor(task, null);
    task->worker = tlWorkerNewBind(tlVmCurrent(task), task);
    assert(tlWorkerIsBound(task->worker));
    // TODO move this to "post parking"
    tlTaskReady(task);
    return null;
}

bool tlLockIsOwner(tlLock* lock, tlTask* task);
static tlHandle _Task_holdsLock(tlTask* task, tlArgs* args) {
    return tlBOOL(tlLockIsOwner(tlArgsGet(args, 0), task));
}

//. yield: put this task at the end of the scheduling queue
static tlHandle _Task_yield(tlTask* task, tlArgs* args) {
    tlTaskWaitFor(task, null);
    if (task->scheduler) {
        task->pendingKind = tlSTR("yield");
        task->pendingTarget = null;
        task->scheduler->event = tlSTR("yield");
        task->scheduler->target = null;
    }
    // TODO move this to "post parking"
    tlTaskReady(task);
    return null;
}

// TODO really need use something different
//. locals: return an object with the task local state
static tlHandle _Task_locals(tlTask* task, tlArgs* args) {
    return task->locals;
}

static tlHandle _Task_setLocals(tlTask* task, tlArgs* args) {
    tlObject* locals = tlObjectCast(tlArgsGet(args, 0));
    if (!locals) TL_THROW("Task.setLocals requires an object");
    task->locals = locals;
    return tlNull;
}

//. isDone: return true if the task is done
static tlHandle _task_isDone(tlTask* task, tlArgs* args) {
    tlTask* other = tlTaskAs(tlArgsTarget(args));
    return tlBOOL(other->state == TL_STATE_DONE || other->state == TL_STATE_ERROR);
}

static tlHandle _task_toString(tlTask* task, tlArgs* args) {
    tlTask* other = tlTaskAs(tlArgsTarget(args));
    return tlStringFromCopy(tl_str(other), 0);
}

//. id: return the tasks id
static tlHandle _task_id(tlTask* task, tlArgs* args) {
    TL_TARGET(tlTask, other);
    return tlNUM(other->id);
}

bool tlTaskAbort(tlTask* other) {
    if (!other || tlTaskIsDone(other)) return false;
    trace("task.abort: %s", tl_str(other));
    other->aborted = true;
    other->limit = 1; // set limit
    tlEvioCancelTimer(other);
    return true;
}

void tlTaskUnparkFromJournal(tlTask* task) {
    task->journalParked = false;
    if (task->scheduler && task->scheduler->active == task) {
        task->stepGranted = true;
    }
    tlTaskReady(task);
}

// TODO this is not thread save, the task might be running and changing limit cannot be done this way
//. abort: immediately halt the task, it will unwind its stack and release all locks, but without calling any catch handlers
//. quite unsafe to call from a data integrity point
static tlHandle _task_abort(tlTask* task, tlArgs* args) {
    tlTask* other = tlTaskAs(tlArgsTarget(args));
    if (!other) TL_THROW("expected a Task");
    tlTaskAbort(other);
    return other;
}

// TODO this needs more work, must pause to be thread safe, factor out task->value = other->value
static tlHandle taskWait(tlTask* task, tlArgs* args, bool passive) {
    tlTask* other = tlTaskAs(tlArgsTarget(args));
    if (!other) TL_THROW("expected a Task");
    trace("task.%s: %s", passive ? "result" : "wait", tl_str(other));

    if (task->scheduler && other->scheduler == task->scheduler) {
        tlScheduler* sched = task->scheduler;
        if (!sched->joins) sched->joins = tlArrayNew();
        tlArrayAdd(sched->joins, tlListFrom(task, other, null));
    }

    if (tlTaskIsDone(other)) {
        if (passive) {
            other->read = true;
            assert(other->value);
            return other->value;
        }
        tlTaskCopyValue(task, other);
        if (tlTaskHasError(task)) {
            // rethrow it here, with the stack of the task it was thrown in
            tlHandle stack = task->errorStack;
            tlHandle res = tlTaskError(task, task->value);
            if (stack) task->errorStack = stack;
            return res;
        }
        assert(task->value);
        return task->value;
    }

    trace("!! parking");
    tlArray* deadlock = tlTaskWaitFor(task, other);
    if (deadlock) return tlDeadlockErrorThrow(task, deadlock);

    task->waitPassive = passive;
    tlHandle already_waiting = A_PTR(a_swap_if(A_VAR(other->waiting), A_VAL(task), 0));
    if (already_waiting) {
        tlWaitQueue* queue = tlWaitQueueCast(already_waiting);
        if (queue) {
            tlWaitQueueAdd(queue, task);
        } else {
            queue = tlWaitQueueNew();
            tlWaitQueue* otherqueue = A_PTR(
                    a_swap_if(A_VAR(other->waiting), A_VAL(queue), A_VAL_NB(already_waiting)));
            if (otherqueue != already_waiting) queue = tlWaitQueueAs(otherqueue);
            tlWaitQueueAdd(queue, already_waiting);
            tlWaitQueueAdd(queue, task);
        }
        // TODO try again!
    }
    trace("!! >> WAITING << !!");
    return null;
}

//. wait: wait for a task to complete, will return its result or throw its error
static tlHandle _task_wait(tlTask* task, tlArgs* args) {
    return taskWait(task, args, false);
}

//. result: wait for a task to complete and return either its value or whatever it threw, without throwing
static tlHandle _task_result(tlTask* task, tlArgs* args) {
    return taskWait(task, args, true);
}

static void ensureYieldQueue(tlTask* task) {
    if (task->yields) return;

    tlQueue* queue = tlQueueNew(0);
    a_swap_if(A_VAR(task->yields), A_VAL(queue), 0);
}

//. add: post a result to the task, will block until Task.get is called
static tlHandle _task_add(tlTask* task, tlArgs* args) {
    TL_TARGET(tlTask, other);
    if (tlTaskIsDone(other)) return tlUndef();
    ensureYieldQueue(other);
    assert(other->yields);
    return tlQueueAdd(other->yields, task, args);
}

//TODO. static add:
static tlHandle _Task_add(tlTask* task, tlArgs* args) {
    ensureYieldQueue(task);
    assert(task->yields);
    return tlQueueAdd(task->yields, task, args);
}

//. get: receive a value from the task, blocking for it until #Task.add is called
static tlHandle _task_get(tlTask* task, tlArgs* args) {
    TL_TARGET(tlTask, other);
    if (tlTaskIsDone(other)) return tlUndef();
    ensureYieldQueue(other);
    assert(other->yields);
    return tlQueueGet(other->yields, task);
}

//. poll: receive a value from the task, returning null if no value is available
static tlHandle _task_poll(tlTask* task, tlArgs* args) {
    TL_TARGET(tlTask, other);
    if (tlTaskIsDone(other)) return tlUndef();
    ensureYieldQueue(other);
    assert(other->yields);
    return tlQueuePoll(other->yields, task);
}

//. background:
//. returns true if task is a background task, that is, not hold off the vm from exiting
//. set by calling with a boolean, `Task.current.background(true)`
// TODO will likely need a lock, for now we work around that, by not allowing outside changes
static tlHandle _task_background(tlTask* task, tlArgs* args) {
    TL_TARGET(tlTask, other);
    if (tlArgsSize(args) == 0) return tlBOOL(other->background);
    bool background = tl_bool(tlArgsGet(args, 0));
    if (other != task) {
        if (other->state >= TL_STATE_READY) TL_THROW("cannot change a running task from the outside");
    }
    other->background = background;
    return tlBOOL(background);
}

// ** blocking task support, for when external threads wish to wait on evaulations **
typedef struct TaskBlocker {
    pthread_mutex_t lock;
    pthread_cond_t signal;
    bool block;
} TaskBlocker;

bool tlBlockingTaskIs(tlTask* task) {
    return task->data != null;
}

tlTask* tlBlockingTaskNew(tlVm* vm) {
    tlTask* task = tlTaskNew(vm, vm->locals);
    TaskBlocker* b = malloc(sizeof(TaskBlocker));
    task->worker = vm->waiter;
    task->data = b;
    if (pthread_mutex_init(&b->lock, null)) fatal("pthread: %s", strerror(errno));
    if (pthread_cond_init(&b->signal, null)) fatal("pthread: %s", strerror(errno));

    assert(tlTaskGetVm(task));
    return task;
}

void tlBlockingTaskDone(tlTask* task) {
    assert(task->data);
    TaskBlocker* b = (TaskBlocker*)task->data;

    pthread_mutex_lock(&b->lock);
    b->block = false;
    pthread_cond_signal(&b->signal);
    pthread_mutex_unlock(&b->lock);
}

tlHandle tlBlockingTaskEval(tlTask* task, tlHandle v) {
    assert(task->data);
    TaskBlocker* b = (TaskBlocker*)task->data;
    tlVm* vm = tlTaskGetVm(task);

    tlTaskEval(task, v);

    // lock, schedule, signal vm, and wait until task is done ...
    pthread_mutex_lock(&b->lock);
    b->block = true;
    tlTaskStart(task);
    if (vm->signalcb) vm->signalcb();
    while (b->block) pthread_cond_wait(&b->signal, &b->lock);
    pthread_mutex_unlock(&b->lock);

    assert(tlTaskIsDone(task));
    tlHandle res = task->value;

    // re-init task ...
    task->state = TL_STATE_INIT;
    task->value = null;
    task->stack = null;

    return res;
}

static const char* _TasktoString(tlHandle v, char* buf, int size) {
    const char* state = "unknown";
    switch (tlTaskAs(v)->state) {
        case TL_STATE_INIT: state = "init"; break;
        case TL_STATE_READY: state = "ready"; break;
        case TL_STATE_RUN: state = "run"; break;
        case TL_STATE_WAIT: state = "wait"; break;
        case TL_STATE_DONE: state = "done"; break;
        case TL_STATE_ERROR: state = "error"; break;
    }
    snprintf(buf, size, "<Task@%p - %s>", v, state);
    return buf;
}

static tlHandle _scheduler_new(tlTask* task, tlArgs* args) {
    tlScheduler* sched = tlAlloc(tlSchedulerKind, sizeof(tlScheduler));
    tlHandle locks = tlArgsGetNamed(args, tlSYM("locks"));
    tlHandle rnd = tlArgsGetNamed(args, tlSYM("random"));
    sched->pauseOnLock = (!locks || tlUndefinedIs(locks)) ? true : tl_bool(locks);
    sched->pauseOnRandom = (!rnd || tlUndefinedIs(rnd)) ? true : tl_bool(rnd);
    return sched;
}

static tlHandle _scheduler_ready(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    tlArray* arr = tlArrayNew();
    for (int i = 0; i < sched->readyCount; i++) tlArrayAdd(arr, sched->ready[i]);
    return tlArrayToList(arr);
}

static tlHandle _scheduler_pending(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    tlTask* other = tlTaskCast(tlArgsGet(args, 0));
    if (!other) TL_THROW("expected a Task");
    if (other->scheduler != sched || !other->pendingKind) return tlNull;
    tlObject* res = tlObjectEmpty();
    res = tlObjectSet(res, tlSYM("kind"), other->pendingKind);
    res = tlObjectSet(res, tlSYM("target"), tlOR_NULL(other->pendingTarget));
    res = tlObjectSet(res, tlSYM("immutable"), tlBOOL(other->pendingImmutable));
    return res;
}

static tlHandle _scheduler_joins(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    if (!sched->joins) return tlListEmpty();
    return tlArrayToList(sched->joins);
}

static tlHandle _scheduler_owner(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    UNUSED(sched);
    tlLock* lock = tlLockCast(tlArgsGet(args, 0));
    if (!lock) return tlNull;
    tlTask* owner = tlLockOwner(lock);
    return tlOR_NULL(owner);
}

static tlHandle _scheduler_pauseLocks(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    bool was = sched->pauseOnLock;
    tlHandle v = tlArgsGet(args, 0);
    if (v && !tlUndefinedIs(v)) sched->pauseOnLock = tl_bool(v);
    return tlBOOL(was);
}

static tlHandle _scheduler_pauseRandom(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    bool was = sched->pauseOnRandom;
    tlHandle v = tlArgsGet(args, 0);
    if (v && !tlUndefinedIs(v)) sched->pauseOnRandom = tl_bool(v);
    return tlBOOL(was);
}

static tlHandle resumeSchedulerWait(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    if (!value) return null;
    tlScheduler* sched = tlSchedulerAs(value);
    if (sched->readyCount > 0) {
        tlTaskPopFrame(task, _frame);
        return tlTrue;
    }
    tlVm* vm = tlTaskGetVm(task);
    intptr_t idle = (vm->ioloop && !tlTaskIsDone(vm->ioloop) && vm->ioloop != task) ? 2 : 1;
    intptr_t running = a_get(&vm->runnable);
    intptr_t waiting = a_get(&vm->waitevent);
    if (running <= idle && waiting == 0) {
        tlTaskPopFrame(task, _frame);
        return tlFalse;
    }
    if (waiting > 0 && running <= idle) {
        sched->controller = task;
        sched->waitMode = true;
        task->value = sched;
        tlTaskWaitFor(task, null);
        return null;
    }
    task->value = sched;
    tlTaskWaitFor(task, null);
    tlTaskReady(task);
    return null;
}

static tlHandle _scheduler_wait(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    if (sched->active) TL_THROW("scheduler already running a task");
    if (sched->readyCount > 0) return tlTrue;
    tlTaskPushResume(task, resumeSchedulerWait, sched);
    return resumeSchedulerWait(task, task->stack, sched, null);
}

static tlHandle _scheduler_step(tlTask* task, tlArgs* args) {
    TL_TARGET(tlScheduler, sched);
    if (sched->active) TL_THROW("scheduler already running a task");
    if (sched->readyCount == 0) TL_THROW("no ready tasks to step");

    tlHandle targetArg = tlArgsGet(args, 0);
    int idx = -1;
    if (!targetArg || tlNullIs(targetArg) || tlUndefinedIs(targetArg)) {
        idx = 0;
    } else if (tlTaskIs(targetArg)) {
        tlTask* want = tlTaskAs(targetArg);
        for (int i = 0; i < sched->readyCount; i++) {
            if (sched->ready[i] == want) { idx = i; break; }
        }
        if (idx < 0) TL_THROW("task is not ready in this scheduler");
    } else {
        TL_THROW("expected a Task or null");
    }

    tlTask* other = sched->ready[idx];

    bool isRandom = other->pendingKind && tlStringIs(other->pendingKind) &&
        strcmp(tlStringData(tlStringAs(other->pendingKind)), "random") == 0;
    tlHandle randomVal = null;
    if (isRandom) {
        int upto = tl_int_or(other->pendingTarget, 0);
        tlHandle input = tlArgsGet(args, 1);
        if (input && !tlNullIs(input) && !tlUndefinedIs(input)) {
            if (!tlIntIs(input)) TL_THROW("random choice must be an integer");
            int choice = tl_int(input);
            if (choice < 0 || choice >= upto) TL_THROW("random choice out of range");
            randomVal = tlINT(choice);
        } else {
            randomVal = tlINT(tlRngRange(other, upto));
        }
    }

    for (int i = idx + 1; i < sched->readyCount; i++) sched->ready[i - 1] = sched->ready[i];
    sched->readyCount--;

    if (isRandom) other->value = randomVal;

    other->pendingKind = null;
    other->pendingTarget = null;
    other->pendingImmutable = false;
    sched->active = other;
    sched->controller = task;
    sched->waitMode = false;
    sched->event = null;
    sched->target = null;

    task->value = tlNull;
    tlTaskWaitFor(task, null);

    other->stepGranted = true;
    tlTaskReady(other);
    return null;
}

static tlKind _tlSchedulerKind = {
    .name = "Scheduler",
};

static tlKind _tlTaskKind = {
    .name = "Task",
    .toString = _TasktoString,
    .finalizer = taskFinalize,
};

static const tlNativeCbs __task_natives[] = {
    { "_Task_new", _Task_new },
    { "_scheduler_new", _scheduler_new },
    { 0, 0 }
};

static tlObject* taskClass;

void task_init() {
    tl_register_natives(__task_natives);
    _tlSchedulerKind.klass = tlClassObjectFrom(
        "ready", _scheduler_ready,
        "step", _scheduler_step,
        "pending", _scheduler_pending,
        "owner", _scheduler_owner,
        "joins", _scheduler_joins,
        "wait", _scheduler_wait,
        "pauseLocks", _scheduler_pauseLocks,
        "pauseRandom", _scheduler_pauseRandom,
        null
    );
    INIT_KIND(tlSchedulerKind);
    _tlTaskKind.klass = tlClassObjectFrom(
        "id", _task_id,
        "run", _task_run,
        "isDone", _task_isDone,
        "abort", _task_abort,
        "wait", _task_wait,
        "value", _task_wait,
        "result", _task_result,
        "errorStack", _task_errorStack,
        "toString", _task_toString,
        // queue, implements a kind of yield from python/es6
        "add", _task_add,
        "get", _task_get,
        "poll", _task_poll,
        "background", _task_background, // TODO allow Task.current.background = true
        null
    );
    taskClass = tlClassObjectFrom(
        "new", _Task_new_none,
        "id", _Task_id,
        "current", _Task_current,
        "locals", _Task_locals,
        "setLocals", _Task_setLocals,
        "stacktrace", _Task_stacktrace,
        "yield", _Task_yield,
        "holdsLock", _Task_holdsLock,
        "bindToThread", _Task_bindToThread,
        "add", _Task_add,
        "waitAll", null,
        null
    );

    INIT_KIND(tlTaskKind);
    INIT_KIND(tlWaitQueueKind);
}

void task_vm_default(tlVm* vm) {
   tlVmGlobalSet(vm, tlSYM("Task"), taskClass);
}

void tlDumpTaskTrace() {
    tlTask* task = tlDumpTraceGetTask(0);
    fprintf(stderr, "\nTaskCurrent(%s); backtrace:\n", tl_str(task));
    if (task) {
        bool dumped = false;
        for (tlFrame* frame = task->stack; frame; frame = frame->caller) {
            tlString* file;
            tlString* function;
            tlInt line;
            tlFrameGetInfo(frame, &file, &function, &line);
            fprintf(stderr, "%s - %s:%s\n", tl_str(function), tl_str(file), tl_str(line));

            if (!dumped && tlCodeFrameIs(frame)) {
                tlCodeFrameDump(frame);
                dumped = true;
            }
        }
    }
    tlDumpTraceEvents(20);
    fflush(stderr);
}

