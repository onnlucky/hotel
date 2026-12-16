// author: Onne Gorter, license: MIT (see license.txt)

// this is the value that wraps something that is thrown

#include "platform.h"
#include "error.h"

#include "value.h"
#include "frame.h"
#include "object.h"
#include "bcode.h"
#include "task.h"
#include "trace.h"

static tlKeySet* _errorKeys;
static tlKeySet* _deadlockKeys;
static tlSym _s_msg;
static tlSym _s_stack;
static tlSym _s_stacks;
static tlSym _s_cycle;
static tlSym _s_origin;

static tlKind _tlStackTraceKind;
tlKind* tlStackTraceKind;

// An undefined is "open": it records where it was made and each frame it was returned to, one
// immutable node per step (so tasks can share one without locks), not a whole stack. Only when it
// causes an error is its origin worked out: the steps, then the frames below the newest step,
// which have not moved since, as an undefined only goes up the stack (see tlUndefinedOrigin).
struct tlUndefined {
    tlHead head;
    tlString* msg;
    tlStackTrace* trace; // the origin, once worked out
    tlUndefined* prev;   // the step before this one, or null
    tlFrame* frame;      // the frame of this step, or null for an undefined not seen by code yet
    intptr_t pc;
    bool read;           // this step read it from a captured variable
};

bool tlCodeFrameIs(tlHandle);

// how many frames of a very deep stack a stacktrace keeps from the top and from the bottom
#define STACKTRACE_HEAD 50
#define STACKTRACE_TAIL 10

// a StackTrace keeps the frames themselves, and the pc of each: the file, function and line are
// only worked out when asked (get, frame), and the frames give the live editor their locals at
// the throw. A frame above the one that catches the error is done and stays as it was; the one
// that catches it and those below it go on running, which is why the pc is kept.
// TODO it would be nice if we can "hide" implementation details, like the [boot.tl:42 throw()]
tlStackTrace* tlStackTraceNew(tlTask* task, tlFrame* stack, int skip) {
    if (skip < 0) skip = 0;
    if (!stack) stack = tlTaskCurrentFrame(task);
    trace("stack: %p, skip: %d, task: %s", stack, skip, tl_str(task));
    assert(task);

    tlFrame* start = null;
    for (tlFrame* frame = stack; frame; frame = frame->caller) {
        if (tlCodeFrameIs(frame)) {
            if (skip--) continue;
            start = frame;
            break;
        }
    }

    int size = 0;
    for (tlFrame* frame = start; frame; frame = frame->caller) size++;
    trace("size %d", size);

    // deep recursion can leave a million frames, keep the top and bottom, and note the rest
    int omitted = 0;
    if (size > STACKTRACE_HEAD + STACKTRACE_TAIL + 1) {
        omitted = size - STACKTRACE_HEAD - STACKTRACE_TAIL;
        size = STACKTRACE_HEAD + 1 + STACKTRACE_TAIL;
    }

    tlStackTrace* trace = tlAlloc(tlStackTraceKind, sizeof(tlStackTrace) + sizeof(tlHandle) * size * 2);
    trace->size = size;
    trace->task = task;
    int at = 0;
    int n = 0;
    for (tlFrame* frame = start; frame; frame = frame->caller, n++) {
        if (omitted && n >= STACKTRACE_HEAD && n < STACKTRACE_HEAD + omitted) {
            if (n > STACKTRACE_HEAD) continue;
            // shows as: "  at ...:999940 frames omitted"
            trace->entries[at++] = null;
            trace->entries[at++] = tlINT(omitted);
            continue;
        }
        trace->entries[at++] = frame;
        trace->entries[at++] = tlINT(tlCodeFrameIs(frame)? tlCodeFramePc(frame) : 0);
    }
    assert(at == size * 2);
    return trace;
}

static void stackTraceInfo(tlStackTrace* trace, int at, tlString** file, tlString** function, tlInt* line) {
    tlFrame* frame = trace->entries[at * 2];
    tlHandle pc = trace->entries[at * 2 + 1];
    if (!frame) {
        *file = tlSTR("...");
        *function = tlSTR("frames omitted");
        *line = pc;
        return;
    }
    if (tlCodeFrameIs(frame)) {
        tlCodeFrameGetInfoAt(frame, (int)tl_int(pc), file, function, line);
    } else {
        tlFrameGetInfo(frame, file, function, line);
    }
}

static tlHandle _stackTrace_size(tlTask* task, tlArgs* args) {
    tlStackTrace* trace = tlStackTraceAs(tlArgsTarget(args));
    return tlINT(trace->size);
}
//. get(n): the file, function and line of frame n (1 is where it was thrown) as three values
static tlHandle _stackTrace_get(tlTask* task, tlArgs* args) {
    tlStackTrace* trace = tlStackTraceAs(tlArgsTarget(args));
    int at = at_offset(tlArgsGet(args, 0), trace->size);
    if (at < 0) return tlUndef();
    tlString* file; tlString* function; tlInt line;
    stackTraceInfo(trace, at, &file, &function, &line);
    return tlResultFrom(file, function, line, null);
}
//. frame(n): frame n (1 is where it was thrown) as an object {file, function, line, offset,
//. locals, lazy, fn, args, run}: fn the function it runs and args what it was called with (its `args`),
//. offset is the position in the source of the call it was at (or null), lazy true
//. when the frame evaluates a lazy argument of a call in the frame below it, locals a
//. #HashMap of the locals of its function or block, as they were when it was thrown (when the
//. frame is done; a frame that caught the error goes on changing them). Null for frames left out
//. of a deep stack and for native frames, apart from their file, function and line.
static tlHandle _stackTrace_frame(tlTask* task, tlArgs* args) {
    tlStackTrace* trace = tlStackTraceAs(tlArgsTarget(args));
    int at = at_offset(tlArgsGet(args, 0), trace->size);
    if (at < 0) return tlUndef();
    tlString* file; tlString* function; tlInt line;
    stackTraceInfo(trace, at, &file, &function, &line);
    tlFrame* frame = trace->entries[at * 2];
    tlHandle offset = tlNull;
    tlHandle locals = tlNull;
    tlHandle lazy = tlFalse;
    tlHandle fn = tlNull;
    tlHandle call = tlNull;
    tlHandle run = tlNull;
    if (frame && tlCodeFrameIs(frame)) {
        run = tlOR_NULL(tlCodeFrameEnv(frame)->run);
        lazy = tlBOOL(tlCodeFrameIsLazy(frame));
        fn = tlOR_NULL(tlCodeFrameFn(frame));
        call = tlOR_NULL(tlCodeFrameEnv(frame)->args);
        int pc = (int)tl_int(trace->entries[at * 2 + 1]);
        int o = tlCodeFrameOffsetAt(frame, pc);
        if (o >= 0) offset = tlINT(o);
        locals = tlCodeFrameLocals(frame);
    }
    return tlObjectFrom("file", file, "function", function, "line", line, "offset", offset,
            "locals", locals, "lazy", lazy, "fn", fn, "args", call, "run", run, null);
}
static tlHandle _stackTrace_task(tlTask* task, tlArgs* args) {
    tlStackTrace* trace = tlStackTraceAs(tlArgsTarget(args));
    return trace->task;
}

static tlHandle _throw(tlTask* task, tlArgs* args) {
    tlHandle res = tlArgsGet(args, 0);
    if (!res) res = tlNull;
    trace("throwing: %s", tl_str(res));
    return tlTaskError(task, res);
}

tlUndefined* tlUndefinedNew(tlString* msg, tlStackTrace* trace) {
    tlUndefined* undef = tlAlloc(tlUndefinedKind, sizeof(tlUndefined));
    undef->msg = msg;
    undef->trace = trace;
    return undef;
}

// the undefined as seen in frame at pc: a new step, unless frame already is its newest step
tlHandle tlUndefinedStep(tlHandle v, tlFrame* frame, int pc, bool read) {
    tlUndefined* u = tlUndefinedAs(v);
    if (u->frame == frame || u->trace) return u;
    tlUndefined* step = tlAlloc(tlUndefinedKind, sizeof(tlUndefined));
    step->msg = u->msg;
    step->prev = u->frame? u : null;
    step->frame = frame;
    step->pc = pc;
    step->read = read;
    return step;
}

static bool frameOnStack(tlFrame* stack, tlFrame* frame) {
    for (; stack; stack = stack->caller) if (stack == frame) return true;
    return false;
}

// where an undefined came from, as a StackTrace: its steps, the oldest first (entry 0 is where it
// was made), then, when the newest step is a frame of the current task's stack, the frames below
// it: they wait on the same call as when the undefined came to be. Otherwise (a closure or another
// task kept it) the steps alone. Only code and pcs are read, so this is safe from any task.
tlStackTrace* tlUndefinedOrigin(tlTask* task, tlHandle v) {
    tlUndefined* u = tlUndefinedCast(v);
    if (!u) return null;
    if (u->trace) return u->trace;
    int steps = 0;
    for (tlUndefined* s = u; s && s->frame; s = s->prev) steps++;
    bool live = u->frame && task && frameOnStack(tlTaskCurrentFrame(task), u->frame);
    int below = 0;
    if (live) for (tlFrame* f = u->frame->caller; f; f = f->caller) below++;
    if (below > STACKTRACE_HEAD + STACKTRACE_TAIL) below = STACKTRACE_HEAD + STACKTRACE_TAIL;
    int size = steps + below;
    tlStackTrace* trace = tlAlloc(tlStackTraceKind, sizeof(tlStackTrace) + sizeof(tlHandle) * size * 2);
    trace->size = size;
    trace->task = task;
    int at = steps;
    for (tlUndefined* s = u; s && s->frame; s = s->prev) {
        at--;
        trace->entries[at * 2] = s->frame;
        trace->entries[at * 2 + 1] = tlINT(s->pc);
    }
    at = steps;
    if (live) {
        for (tlFrame* f = u->frame->caller; f && at < size; f = f->caller, at++) {
            trace->entries[at * 2] = f;
            trace->entries[at * 2 + 1] = tlINT(tlCodeFrameIs(f)? tlCodeFramePc(f) : 0);
        }
    }
    trace->size = at;
    return trace;
}

// close an undefined: work out its origin now, as it leaves the stack it came from (a task ends)
tlHandle tlUndefinedClose(tlTask* task, tlHandle v) {
    tlUndefined* u = tlUndefinedAs(v);
    if (u->trace || !u->frame) return u;
    tlUndefined* closed = tlAlloc(tlUndefinedKind, sizeof(tlUndefined));
    closed->msg = u->msg;
    closed->trace = tlUndefinedOrigin(task, u);
    return closed;
}

tlString* tlUndefinedMsg(tlHandle v) {
    tlUndefined* u = tlUndefinedCast(v);
    return u? u->msg : null;
}

tlHandle tlUndef() {
    return tlUndefinedNew(null, null/*tlStackTraceNew(null, null, 1)*/);
}
tlHandle _undefined(tlTask* task, tlArgs* args) {
    return tlUndefinedNew(null, null/*tlStackTraceNew(null, null, 1)*/);
}
tlHandle tlUndefMsg(tlString* msg) {
    return tlUndefinedNew(msg, null/*tlStackTraceNew(null, null, 1)*/);
}

// TODO put in full stack?
const char* stackTracetoString(tlHandle v, char* buf, int size) {
    tlStackTrace* trace = tlStackTraceAs(v);
    if (trace->size == 0) { snprintf(buf, size, "<StackTrace>"); return buf; }
    tlString* file; tlString* function; tlInt line;
    stackTraceInfo(trace, 0, &file, &function, &line);
    snprintf(buf, size, "<StackTrace: %s:%s %s>", tl_str(file), tl_str(line), tl_str(function)); return buf;
}
static tlKind _tlStackTraceKind = {
    .name = "StackTrace",
    .toString = stackTracetoString,
};

static const tlNativeCbs __error_natives[] = {
    { "throw", _throw },
    { 0, 0 }
};

static tlObject* errorClass;
static tlObject* undefinedErrorClass;
static tlObject* argumentErrorClass;
static tlObject* deadlockErrorClass;

void error_init() {
    tl_register_natives(__error_natives);
    _tlStackTraceKind.klass = tlClassObjectFrom(
        "size", _stackTrace_size,
        "get", _stackTrace_get,
        "frame", _stackTrace_frame,
        "task", _stackTrace_task,
        null
    );
    errorClass = tlClassObjectFrom(
        "call", null,
        "class", null,
        null
    );
    undefinedErrorClass = tlClassObjectFrom(
        "call", null,
        "class", null,
        null
    );
    argumentErrorClass = tlClassObjectFrom(
        "call", null,
        "class", null,
        null
    );
    deadlockErrorClass = tlClassObjectFrom(
        "class", null,
        null
    );
    tlObjectSet_(undefinedErrorClass, s_class, errorClass);
    tlObjectSet_(argumentErrorClass, s_class, errorClass);

    _errorKeys = tlKeySetNew(4);
    _s_msg = tlSYM("msg"); tlKeySetAdd_(_errorKeys, _s_msg);
    _s_stack = tlSYM("stack"); tlKeySetAdd_(_errorKeys, _s_stack);
    tlKeySetAdd_(_errorKeys, s_class);
    _s_origin = tlSYM("origin"); tlKeySetAdd_(_errorKeys, _s_origin);

    _deadlockKeys = tlKeySetNew(5);
    tlKeySetAdd_(_deadlockKeys, _s_msg);
    tlKeySetAdd_(_deadlockKeys, _s_stack);
    tlKeySetAdd_(_deadlockKeys, s_class);
    _s_stacks = tlSYM("stacks"); tlKeySetAdd_(_deadlockKeys, _s_stacks);
    _s_cycle = tlSYM("cycle"); tlKeySetAdd_(_deadlockKeys, _s_cycle);

    INIT_KIND(tlStackTraceKind);
}

void error_vm_default(tlVm* vm) {
   tlVmGlobalSet(vm, tlSYM("Error"), errorClass);
   tlVmGlobalSet(vm, tlSYM("UndefinedError"), undefinedErrorClass);
   tlVmGlobalSet(vm, tlSYM("ArgumentError"), argumentErrorClass);
   tlVmGlobalSet(vm, tlSYM("DeadlockError"), deadlockErrorClass);
}

tlHandle tlErrorThrow(tlTask* task, tlHandle msg) {
    tlObject* err = tlObjectNew(_errorKeys);
    tlObjectSet_(err, _s_msg, msg);
    tlObjectSet_(err, s_class, errorClass);
    return tlTaskError(task, err);
}
tlHandle tlUndefinedErrorThrow(tlTask* task, tlHandle msg) {
    tlObject* err = tlObjectNew(_errorKeys);
    tlObjectSet_(err, _s_msg, msg);
    tlObjectSet_(err, s_class, undefinedErrorClass);
    return tlTaskError(task, err);
}
// an UndefinedError, caused by undefined v: its origin is where v came from
tlHandle tlUndefinedErrorThrowFrom(tlTask* task, tlHandle msg, tlHandle v) {
    // why it is undefined, when it says (a missing argument): part of the message
    tlString* why = tlUndefinedMsg(v);
    if (why && tlStringIs(msg)) {
        msg = tlStringCat(tlStringCat(tlStringAs(msg), tlSTR(" (undefined: ")), tlStringCat(why, tlSTR(")")));
    }
    tlObject* err = tlObjectNew(_errorKeys);
    tlObjectSet_(err, _s_msg, msg);
    tlObjectSet_(err, s_class, undefinedErrorClass);
    tlStackTrace* origin = tlUndefinedOrigin(task, v);
    if (origin) tlObjectSet_(err, _s_origin, origin);
    return tlTaskError(task, err);
}
tlHandle tlArgumentErrorThrow(tlTask* task, tlHandle msg) {
    tlObject* err = tlObjectNew(_errorKeys);
    tlObjectSet_(err, _s_msg, msg);
    tlObjectSet_(err, s_class, argumentErrorClass);
    return tlTaskError(task, err);
}
// tasks wait for each other in a circle, task first: each waits for what the next one has (its
// waitFor: a value whose lock the next one holds, or the next task's result). They are named
// "task 1" to "task n" around the circle, from the one started first. The error's `cycle` has for
// each {name, text, task, waitsFor, stack, threw}: text what it waits for in words, threw for task
// (it throws); the message has the texts in one line; `stacks` are the stacks alone (Rust VM: Vm::deadlock_error)
static tlHandle deadlockErrorNew(tlTask* task, tlArray* tasks) {
    int n = tlArraySize(tasks);
    int first = 0;
    for (int i = 1; i < n; i++) {
        if (((tlTask*)tlArrayGet(tasks, i))->id < ((tlTask*)tlArrayGet(tasks, first))->id) first = i;
    }
    tlList* stacks = tlListNew(n);
    tlList* cycle = tlListNew(n);
    int cap = 256, len = 0;
    char* msg = malloc_atomic(cap);
    len = snprintf(msg, cap, "deadlock: ");
    for (int j = 0; j < n; j++) {
        int i = (first + j) % n;
        tlTask* t = tlArrayGet(tasks, i);
        tlTask* next = tlArrayGet(tasks, (i + 1) % n);
        tlHandle on = t->waitFor;
        tlStackTrace* stack = tlStackTraceNew(t, null, 0);
        tlListSet_(stacks, j, stack);
        char name[32];
        snprintf(name, sizeof(name), "task %d", j + 1);
        int other = (j + 1) % n + 1;
        char part[512];
        if (on == next && n == 1) snprintf(part, sizeof(part), "task 1 waits for its own result");
        else if (on == next) snprintf(part, sizeof(part), "%s waits for the result of task %d", name, other);
        else if (on) snprintf(part, sizeof(part), "%s waits for %s, held by task %d", name, tl_preview(on), other);
        else snprintf(part, sizeof(part), "%s waits for task %d", name, other);
        tlListSet_(cycle, j, tlObjectFrom("name", tlStringFromCopy(name, 0), "text", tlStringFromCopy(part, 0),
                "task", t, "waitsFor", on? on : tlNull, "stack", stack, "threw", tlBOOL(i == 0), null));
        int need = len + (int)strlen(part) + 3;
        if (need > cap) {
            while (need > cap) cap *= 2;
            char* more = malloc_atomic(cap);
            memcpy(more, msg, len + 1);
            msg = more;
        }
        len += snprintf(msg + len, cap - len, "%s%s", j? "; " : "", part);
    }
    tlObject* err = tlObjectNew(_deadlockKeys);
    tlObjectSet_(err, _s_msg, tlStringFromTake(msg, len));
    tlObjectSet_(err, _s_stacks, stacks);
    tlObjectSet_(err, _s_cycle, cycle);
    tlObjectSet_(err, s_class, deadlockErrorClass);
    return err;
}

// throws the DeadlockError of tasks (see deadlockErrorNew); a task that stops at breakpoints stops
// there first (see tlBreakAtDeadlock): returns null then, it waits
tlHandle tlDeadlockErrorThrow(tlTask* task, tlArray* tasks) {
    tlHandle err = deadlockErrorNew(task, tasks);
    if (tlBreakAtDeadlock(task, err)) return null;
    return tlTaskError(task, err);
}
// attach a stack to an error made by a native (keeping the one it has), returns its stack, or null
// when it is not an error object
tlStackTrace* tlErrorAttachStack(tlTask* task, tlHandle _err, tlFrame* frame) {
    tlObject* err = tlObjectCast(_err);
    if (err && err->keys == _errorKeys && tlObjectGetSym(err, _s_stack) == null) {
        tlObjectSet_(err, _s_stack, tlStackTraceNew(task, frame, 0));
    }
    return tlErrorStack(_err);
}

tlStackTrace* tlErrorStack(tlHandle err) {
    if (!tlObjectIs(err)) return null;
    return tlStackTraceCast(tlObjectGetSym(tlObjectAs(err), _s_stack));
}

