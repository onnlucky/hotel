// author: Onne Gorter, license: MIT (see license.txt)

// Tracing for the live editor (modules/live/server.tl): what the functions and blocks of a script did.
//
// The compiler puts an OP_STMT before every statement that came from the source. The live editor
// registers the bodies of the script it wants traced on their code (_code_trace): an id for the
// body, and per statement the point its value shows at. A task with a trace (Task.new(trace=t),
// tasks it starts get the same) then records every call of such a body as a run, when its first
// statement starts: the value of each statement as the next one starts (or the body ends), the
// errors that unwind it, and the runs of the bodies inside it.
//
// A run is an #Array [values, children, n, parent, body, runs, seq, versions, errors, stmt]:
// values a #HashMap point -> value (see traceRecord), children a #HashMap body -> runs of the bodies
// that ran inside it (or null), n its number in runs, parent the run it is in (null at the top),
// body its id, runs where it is counted, seq its number among all runs in the order they started
// (see _trace_seq), versions null or a #HashMap point -> #_mutable_version of a mutable value
// recorded, errors null or a #HashMap point -> [error, origin] of the errors that unwound it (see
// tlTraceUnwind), stmt the statement it is at (counted, see tlTraceStmt). runs is an #Array
// [count, first, second, third, third last, second last, last, kept], kept null or a #HashMap n ->
// run of other runs the live editor keeps (those that printed, threw, or that a body inside them
// ran in, see traceRanIn), and the runs of an outermost body can have a 9th element (traceRanIn).
//
// The run a call is in hangs off its env (env->run), so the lazy arguments it evaluates (a lazy
// frame shares the env) and the blocks it makes (their scope is this env) find it: the run of a
// body is a child of the run of the body around it in the source, the closest env up with a run.

#include "platform.h"
#include "trace.h"

#include "value.h"
#include "array.h"
#include "hashmap.h"
#include "args.h"
#include "list.h"
#include "bcode.h"
#include "env.h"
#include "eval.h"
#include "task.h"
#include "journal.h"
#include "frame.h"
#include "native.h"
#include "error.h"

static tlKind _tlTraceKind = { .name = "Trace" };
tlKind* tlTraceKind;

// every run gets the next number of this counter when it starts (see _trace_seq)
static intptr_t traceSeq = 0;

// a trap on a run (see _trace_trap): the path to it, a #List of [body, n] from the top, and the run
// it caught; tl_trace_trapped is what the task throws when it is caught, which the catch handlers
// of that task (tl_trace_trapped_task) let pass (see handleBFrameThrow)
static tlList* traceTrap = null;
static tlArray* traceTrapped = null;
tlHandle tl_trace_trapped = null;
tlTask* tl_trace_trapped_task = null;

// the slots of a run (see above)
enum { RUN_VALUES, RUN_CHILDREN, RUN_N, RUN_PARENT, RUN_BODY, RUN_RUNS, RUN_SEQ, RUN_VERSIONS, RUN_ERRORS, RUN_STMT, RUN_SIZE };

//. _trace_new(breaks): a trace, for Task.new(trace=t): the tasks that have it record the runs of
//. the bodies registered with _code_trace; _trace_runs(t) gives them. Only the tasks of a trace made
//. with breaks true stop at breakpoints and step (see _break_set)
static tlHandle _trace_new(tlTask* task, tlArgs* args) {
    tlTrace* trace = tlAlloc(tlTraceKind, sizeof(tlTrace));
    trace->top = tlHashMapNew();
    trace->active = true;
    trace->breaks = tl_bool(tlArgsGet(args, 0));
    return trace;
}

//. _trace_runs(t): the runs of the bodies that ran outside any other traced run: a #HashMap body ->
//. runs (see vm/trace.c)
static tlHandle _trace_runs(tlTask* task, tlArgs* args) {
    tlTrace* trace = tlTraceCast(tlArgsGet(args, 0));
    if (!trace) TL_THROW("expect a trace");
    return trace->top;
}

//. _trace_stop(t): the tasks that have trace t record nothing more (a task the script started goes
//. on after its statement ended)
static tlHandle _trace_stop(tlTask* task, tlArgs* args) {
    tlTrace* trace = tlTraceCast(tlArgsGet(args, 0));
    if (!trace) TL_THROW("expect a trace");
    trace->active = false;
    return tlNull;
}

//. _trace_active(t, [on]): get or set whether trace t records runs
static tlHandle _trace_active(tlTask* task, tlArgs* args) {
    tlTrace* trace = tlTraceCast(tlArgsGet(args, 0));
    if (!trace) TL_THROW("expect a trace");
    if (tlArgsSize(args) >= 2) trace->active = tl_bool(tlArgsGet(args, 1));
    return tlBOOL(trace->active);
}

//. _trace_clear(t): drop all recorded runs from trace t
static tlHandle _trace_clear(tlTask* task, tlArgs* args) {
    tlTrace* trace = tlTraceCast(tlArgsGet(args, 0));
    if (!trace) TL_THROW("expect a trace");
    trace->top = tlHashMapNew();
    trace->returned = false;
    return tlNull;
}

//. _trace_returned(t): whether a `return` returned from the main code of a module (a statement of
//. the live editor) in a task that has trace t
static tlHandle _trace_returned(tlTask* task, tlArgs* args) {
    tlTrace* trace = tlTraceCast(tlArgsGet(args, 0));
    if (!trace) TL_THROW("expect a trace");
    return tlBOOL(trace->returned);
}

//. _trace_trap(path): stop at a run as it starts: when the run at path starts, a #List of [body, n]
//. from a run at the top (n counted in the runs of its trace) to the run itself, the task throws,
//. unwinding past all its catch handlers (a task waiting for it can catch it, `task.value`). Its
//. errorStack then has the frame of that call, and the state is what it was when the call started;
//. _trace_trapped() gives the run. _trace_trap(null) takes the trap away. The live editor replays a
//. statement up to a run with it.
static tlHandle _trace_trap(tlTask* task, tlArgs* args) {
    traceTrap = tlListCast(tlArgsGet(args, 0));
    traceTrapped = null;
    return tlNull;
}

//. _trace_trapped(): the run the trap of _trace_trap caught, or null; once
static tlHandle _trace_trapped(tlTask* task, tlArgs* args) {
    tlArray* run = traceTrapped;
    traceTrapped = null;
    return tlOR_NULL(run);
}

// if run is the one at the path of the trap: its body and n, and those of the runs it is in
static bool trapMatches(tlList* path, tlArray* run) {
    for (int i = tlListSize(path) - 1; i >= 0; i--) {
        tlList* step = tlListCast(tlListGet(path, i));
        if (!step || tlListSize(step) < 2 || !run || tlArraySize(run) < RUN_SIZE) return false;
        if (tlArrayGet(run, RUN_BODY) != tlListGet(step, 0)) return false;
        if (tlArrayGet(run, RUN_N) != tlListGet(step, 1)) return false;
        run = tlArrayCast(tlArrayGet(run, RUN_PARENT));
    }
    return run == null;
}

//. _trace_seq(): the number the last traced run got when it started; a run with a higher number
//. started after now
static tlHandle _trace_seq(tlTask* task, tlArgs* args) {
    return tlINT(traceSeq);
}

static void traceKeep(tlArray* run);

// how many runs of the body a body is in are kept because the body ran in them (see traceRanIn)
#define RAN_IN_RUNS 3

// body starts its first run in run parent: keep parent (and the runs it is in, see traceKeep) when
// it is one of the first RAN_IN_RUNS runs body ran in, counted in the runs of the outermost run
// parent is in (slot 8: a #HashMap body -> how many runs it ran in), so per statement
static void traceRanIn(tlArray* parent, tlHandle body) {
    tlArray* top = parent;
    while (true) {
        tlArray* up = tlArrayCast(tlArrayGet(top, RUN_PARENT));
        if (!up || tlArraySize(up) < RUN_SIZE) break;
        top = up;
    }
    tlArray* runs = tlArrayCast(tlArrayGet(top, RUN_RUNS));
    if (!runs || tlArraySize(runs) < 8) return;
    while (tlArraySize(runs) < 9) tlArrayAdd(runs, tlNull);
    tlHashMap* ranIn = tlHashMapCast(tlArrayGet(runs, 8));
    if (!ranIn) {
        ranIn = tlHashMapNew();
        tlArraySet(runs, 8, ranIn);
    }
    tlHandle had = tlHashMapGet(ranIn, body);
    int n = had? tl_int(had) : 0;
    if (n >= RAN_IN_RUNS) return;
    tlHashMapSet(ranIn, body, tlINT(n + 1));
    traceKeep(parent);
}

// how many runs of a body (and of each run of the body it is in) are kept besides the first three
// and the last three, because they printed or threw (the live editor's PRINT_RUNS)
#define KEEP_RUNS 200

// keep run, and the runs it is in, in the kept runs of their bodies, so the live editor can show
// them: as its keepRuns does for a run that printed
static void traceKeep(tlArray* run) {
    while (run && tlArraySize(run) >= RUN_SIZE) {
        tlArray* runs = tlArrayCast(tlArrayGet(run, RUN_RUNS));
        tlHandle n = tlArrayGet(run, RUN_N);
        if (!runs || tlArraySize(runs) < 8) return;
        tlHashMap* kept = tlHashMapCast(tlArrayGet(runs, 7));
        if (!kept) {
            kept = tlHashMapNew();
            tlArraySet(runs, 7, kept);
        }
        if (!tlHashMapGet(kept, n)) {
            if (tlHashMapSize(kept) >= KEEP_RUNS) return;
            tlHashMapSet(kept, n, run);
        }
        run = tlArrayCast(tlArrayGet(run, RUN_PARENT));
    }
}

// keep version for point in the versions of run
static void traceVersion(tlArray* run, tlHandle point, tlHandle version) {
    if (tlArraySize(run) <= RUN_VERSIONS) return;
    tlHashMap* versions = tlHashMapCast(tlArrayGet(run, RUN_VERSIONS));
    if (!versions) {
        versions = tlHashMapNew();
        tlArraySet(run, RUN_VERSIONS, versions);
    }
    tlHashMapSet(versions, point, version);
}

// record value v for point in run: an undefined value as -point -> true, a #HashMap does not keep
// undefined; several values (a #Result) as a #List of them, with -point -> how many there are. The
// version of a mutable value goes in the versions of run, for several values a #List of them (null
// for the values that are not mutable)
static void traceRecord(tlArray* run, tlHandle point, tlHandle v) {
    tlHashMap* values = run && tlArraySize(run) > 0? tlHashMapCast(tlArrayGet(run, RUN_VALUES)) : null;
    if (!values || !point || !tlIntIs(point)) return;
    if (v && tlResultIs(v) && tlResultSize(v) != 1) {
        int size = tlResultSize(v);
        tlList* list = tlListNew(size);
        tlList* versions = null;
        for (int i = 0; i < size; i++) {
            tlHandle e = tlOR_UNDEF(tlResultGet(v, i));
            tlListSet_(list, i, e);
            intptr_t version = tlMutableVersion(e);
            if (version < 0) continue;
            if (!versions) {
                versions = tlListNew(size);
                for (int j = 0; j < size; j++) tlListSet_(versions, j, tlNull);
            }
            tlListSet_(versions, i, tlINT(version));
        }
        tlHashMapSet(values, point, list);
        tlHashMapSet(values, tlINT(-tl_int(point)), tlINT(size));
        if (versions) traceVersion(run, point, versions);
        return;
    }
    v = tlFirst(v);
    if (!v || tlUndefinedIs(v)) {
        tlHashMapSet(values, tlINT(-tl_int(point)), tlTrue);
    } else {
        tlHashMapSet(values, point, v);
        intptr_t version = tlMutableVersion(v);
        if (version >= 0) traceVersion(run, point, tlINT(version));
    }
}

//. _trace_value(run, point, value): record value for point in run (as a statement's value is), and
//. return it; the live editor records what a print printed at its site with it
static tlHandle _trace_value(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 2);
    traceRecord(tlArrayCast(tlArgsGet(args, 0)), tlArgsGet(args, 1), v);
    return tlOR_UNDEF(v);
}

static tlBCode* frameCode(tlCodeFrame* frame) {
    return tlBClosureAs(frame->locals->args->fn)->code;
}

// a run of body starts, in env: a new run, in the children of the run it is in (the closest env up
// that has one), else in the top of trace; null when it is caught by the trap of _trace_trap (the
// task threw)
static tlArray* traceEnter(tlTask* task, tlTrace* trace, tlEnv* env, tlHandle body) {
    tlArray* parent = null;
    for (tlEnv* up = env->parent; up; up = up->parent) {
        if (up->run) { parent = tlArrayAs(up->run); break; }
    }
    tlHashMap* children = trace->top;
    if (parent) {
        children = tlHashMapCast(tlArrayGet(parent, RUN_CHILDREN));
        if (!children) {
            children = tlHashMapNew();
            tlArraySet(parent, RUN_CHILDREN, children);
        }
    }

    tlArray* runs = tlArrayCast(tlHashMapGet(children, body));
    if (!runs) {
        runs = tlArrayNew();
        tlArrayAdd(runs, tlINT(0));
        for (int i = 0; i < 7; i++) tlArrayAdd(runs, tlNull);
        tlHashMapSet(children, body, runs);
    }
    int count = tl_int(tlArrayGet(runs, 0)) + 1;
    tlArraySet(runs, 0, tlINT(count));
    // its first run in the run it is in: the run it is in is kept when it is one of the first
    // RAN_IN_RUNS runs the body ran in, so the live editor can show where a body that seldom runs ran
    if (count == 1 && parent) traceRanIn(parent, body);

    // a new run every time: one that drops out of the last two can still be running (recursion)
    tlArray* run = tlArrayNew();
    tlArrayAdd(run, tlHashMapNew());
    tlArrayAdd(run, tlNull);
    tlArrayAdd(run, tlINT(count));
    tlArrayAdd(run, parent? (tlHandle)parent : tlNull);
    tlArrayAdd(run, body);
    tlArrayAdd(run, runs);
    tlArrayAdd(run, tlINT(++traceSeq));
    tlArrayAdd(run, tlNull);
    tlArrayAdd(run, tlNull);
    tlArrayAdd(run, tlINT(0));
    if (count <= 3) tlArraySet(runs, count, run);
    tlArraySet(runs, 4, tlArrayGet(runs, 5));
    tlArraySet(runs, 5, tlArrayGet(runs, 6));
    tlArraySet(runs, 6, run);
    if (traceTrap && trapMatches(traceTrap, run)) {
        traceTrap = null;
        traceTrapped = run;
        tl_trace_trapped_task = task;
        tlTaskError(task, tl_trace_trapped);
        return null;
    }
    return run;
}

// record value v of statement at (from 1) of run, as info says
static void traceStatementValue(tlArray* run, tlTraceInfo* info, int at, tlHandle v) {
    if (at < 1 || at > info->size) return;
    int point = info->values[at - 1];
    if (!point) return;
    switch (info->modes[at - 1]) {
        case TRACE_FIRST: traceRecord(run, tlINT(point), tlFirst(v)); break;
        case TRACE_ALL: traceRecord(run, tlINT(point), v); break;
    }
}

// OP_STMT: a statement of a body starts, v the value of the one before it. The first statement of a
// registered body starts its run (the default values of its arguments are set then, so its
// parameters are recorded); after that, the statements of a body run in order (a body has no
// jumps: loops and branches are calls, and return, goto and errors leave it), so the run counts them
// start the run of a call of code, recording its parameters; false when the trap caught it
static bool traceStart(tlTask* task, tlTrace* trace, tlEnv* env, tlBCode* code, tlTraceInfo* info) {
    tlArray* run = traceEnter(task, trace, env, info->body);
    if (!run) return false;
    env->run = run;
    for (int i = 0; i < info->params; i++) {
        tlHandle value = null;
        int local = info->paramLocal[i];
        if (local >= 0) {
            bool var = code->localvars && tl_bool(tlListGet(code->localvars, local));
            value = var? tlEnvGetVar(env, local) : tlEnvGet(env, local);
        }
        if (!value && info->paramArg[i] >= 0) value = tlBCallGetExtra(env->args, info->paramArg[i], code);
        traceRecord(run, tlINT(info->paramPoint[i]), value);
    }
    tlArraySet(run, RUN_STMT, tlINT(1));
    return true;
}

bool tlTraceStmt(tlTask* task, tlCodeFrame* frame, tlBCode* code, tlHandle v) {
    tlTrace* trace = task->trace;
    tlTraceInfo* info = code->trace;
    if (!trace->active || !info || !info->body) return true;
    tlEnv* env = frame->locals;
    tlArray* run = tlArrayCast(env->run);
    if (!run) return traceStart(task, trace, env, code, info);
    int at = (int)tl_int(tlArrayGet(run, RUN_STMT));
    traceStatementValue(run, info, at, v);
    tlArraySet(run, RUN_STMT, tlINT(at + 1));
    return true;
}

// OP_END of a traced body: v is the value of its last statement. A body without statements (a
// class with only methods) starts its run here, for its parameters; false when the trap caught it
bool tlTraceEnd(tlTask* task, tlCodeFrame* frame, tlBCode* code, tlHandle v) {
    tlTrace* trace = task->trace;
    tlTraceInfo* info = code->trace;
    if (!trace->active || !info || !info->body) return true;
    tlArray* run = tlArrayCast(frame->locals->run);
    if (!run) return info->size > 0 || traceStart(task, trace, frame->locals, code, info);
    traceStatementValue(run, info, (int)tl_int(tlArrayGet(run, RUN_STMT)), v);
    return true;
}

// a return (bcode.c __return): from is the frame of the statement that returns (or a lazy frame
// in it), to the frame it returns from. A statement registered as a return records what it
// returned; returning from the main code of a module (a statement of the live editor) is noted
void tlTraceReturn(tlTask* task, tlCodeFrame* from, tlCodeFrame* to, tlHandle res) {
    tlTrace* trace = task->trace;
    if (!trace || !trace->active) return;
    if (tlBCodeIsModuleBody(frameCode(to))) trace->returned = true;
    tlBCode* code = frameCode(from);
    tlTraceInfo* info = code->trace;
    tlArray* run = tlArrayCast(from->locals->run);
    if (!info || !run) return;
    int at = (int)tl_int(tlArrayGet(run, RUN_STMT));
    if (at < 1 || at > info->size || info->modes[at - 1] != TRACE_RETURN || !info->values[at - 1]) return;
    traceRecord(run, tlINT(info->values[at - 1]), res);
}

// (a frame's pc is past the op it is at when it makes a call, at the next op, which can be the OP_STMT
// of the next statement: the statement it is in is that of pc - 1)

// an error unwinds a code frame (bcode.c): when the frame is in a run (its env has one), the run
// records the error, at the error point of the statement the frame was at, in its errors: [error,
// origin], origin true for the first traced run the error unwinds (where it was thrown, as far as
// the script goes), false for the runs it passes on through (a call that threw, as the run it
// called did). The run is kept (see traceKeep). A lazy frame (a lazy argument, `try(f(x))`) records
// in the run of the body it is in. Not break, continue, or a trap of _trace_trap; the first error at
// a point stays
void tlTraceUnwind(tlTask* task, tlFrame* _frame, tlHandle error) {
    if (error == s_break || error == s_continue || error == tl_trace_trapped) return;
    tlCodeFrame* frame = tlCodeFrameAs(_frame);
    tlArray* run = tlArrayCast(frame->locals->run);
    if (!run || tlArraySize(run) < RUN_SIZE) return;
    tlBCode* code = frameCode(frame);
    tlTraceInfo* info = code->trace;
    if (!info) return;
    int at = tlBCodeStmtAt(code, frame->pc - 1);
    if (at < 1 || at > info->size || !info->errors[at - 1]) return;
    tlHandle point = tlINT(info->errors[at - 1]);
    tlHashMap* errors = tlHashMapCast(tlArrayGet(run, RUN_ERRORS));
    if (!errors) {
        errors = tlHashMapNew();
        tlArraySet(run, RUN_ERRORS, errors);
    }
    bool origin = !task->errorTraced;
    task->errorTraced = true;
    if (tlHashMapGet(errors, point)) return;
    tlHashMapSet(errors, point, tlListFrom2(error, tlBOOL(origin)));
    traceKeep(run);
}

// a #List of ints as a C array of size, 0 for anything else
static int* intsOf(tlList* list, int size) {
    int* res = malloc_atomic(sizeof(int) * (size + 1));
    for (int i = 0; i < size; i++) {
        tlHandle v = list? tlListGet(list, i) : null;
        res[i] = v && tlIntIs(v)? (int)tl_int(v) : 0;
    }
    return res;
}

//. _code_trace(code, body, values, modes, errors, sites, params): trace the runs of code (see
//. _module_codes) as body, an id (null: no runs, only print sites). Per statement (in order, as its
//. OP_STMTs) values the point its value is recorded at, modes what is recorded (1 the first value,
//. 2 all values, 3 what a return in it returns, 0 nothing), errors the point an error that unwinds it
//. is recorded at, sites the print site of the print in it (see _trace_here); 0 or null for none.
//. params [[name, point]] the parameters, recorded when the first statement starts. quiet the
//. statements (numbers from 1) not in the source, which stepping never stops in front of (the one the
//. compiler adds before a constructor seals its object). ends true: stepping stops at the end of a
//. run of it, before it returns (a function, see _break_set). False when the lists do not have a
//. value for each statement of code (nothing is traced then)
static tlHandle _code_trace(tlTask* task, tlArgs* args) {
    tlBCode* code = tlBCodeCast(tlArgsGet(args, 0));
    if (!code) TL_THROW("expect code as args[1]");
    tlHandle body = tlArgsGet(args, 1);
    tlList* values = tlListCast(tlArgsGet(args, 2));
    tlList* modes = tlListCast(tlArgsGet(args, 3));
    tlList* errors = tlListCast(tlArgsGet(args, 4));
    tlList* sites = tlListCast(tlArgsGet(args, 5));
    tlList* params = tlListCast(tlArgsGet(args, 6));
    tlList* quiet = tlListCast(tlArgsGet(args, 7));
    bool ends = tl_bool(tlArgsGet(args, 8));
    int size = code->nstmts;
    tlList* lists[] = { values, modes, errors, sites };
    for (int i = 0; i < 4; i++) {
        if (lists[i] && tlListSize(lists[i]) != size) {
            code->trace = null;
            return tlFalse;
        }
    }
    tlTraceInfo* info = malloc(sizeof(tlTraceInfo));
    info->body = body && !tlNullIs(body) && !tlUndefinedIs(body)? body : null;
    info->size = size;
    info->breaks = null;
    info->quiet = null;
    info->ends = ends;
    for (int i = 0, n = quiet? tlListSize(quiet) : 0; i < n; i++) {
        tlHandle q = tlListGet(quiet, i);
        if (!tlIntIs(q) || tl_int(q) < 1 || tl_int(q) > size) continue;
        if (!info->quiet) { info->quiet = malloc_atomic(size + 1); memset(info->quiet, 0, size + 1); }
        info->quiet[tl_int(q) - 1] = 1;
    }
    info->values = intsOf(values, size);
    info->errors = intsOf(errors, size);
    info->sites = intsOf(sites, size);
    int* m = intsOf(modes, size);
    info->modes = malloc_atomic(size + 1);
    for (int i = 0; i < size; i++) info->modes[i] = (int8_t)m[i];
    int count = params? tlListSize(params) : 0;
    info->params = 0;
    info->paramPoint = malloc_atomic(sizeof(int) * (count + 1));
    info->paramLocal = malloc_atomic(sizeof(int) * (count + 1));
    info->paramArg = malloc_atomic(sizeof(int) * (count + 1));
    for (int i = 0; i < count; i++) {
        tlList* p = tlListCast(tlListGet(params, i));
        if (!p || tlListSize(p) < 2 || !tlStringIs(tlListGet(p, 0)) || !tlIntIs(tlListGet(p, 1))) continue;
        tlSym name = tlSymFromString(tlStringAs(tlListGet(p, 0)));
        int local = -1;
        for (int l = 0, n = code->localnames? tlListSize(code->localnames) : 0; l < n; l++) {
            if (tlListGet(code->localnames, l) == name) { local = l; break; }
        }
        int arg = -1;
        for (int a = 0, n = code->argspec? tlListSize(code->argspec) : 0; a < n; a++) {
            tlList* spec = tlListCast(tlListGet(code->argspec, a));
            if (spec && tlListSize(spec) > 0 && tlListGet(spec, 0) == name) { arg = a; break; }
        }
        if (local < 0 && arg < 0) continue;
        info->paramPoint[info->params] = (int)tl_int(tlListGet(p, 1));
        info->paramLocal[info->params] = local;
        info->paramArg[info->params] = arg;
        info->params++;
    }
    code->trace = info;
    return tlTrue;
}

//. _trace_here(): where the code that called the function calling this is, when that code has a
//. trace (see _code_trace): [run, site], run the run it is in (or null), site the print site of the
//. statement it is at (or null); null when it has none. The live editor's print uses it
static tlHandle _trace_here(tlTask* task, tlArgs* args) {
    int seen = 0;
    for (tlFrame* f = tlTaskCurrentFrame(task); f; f = f->caller) {
        if (!tlCodeFrameIs(f)) continue;
        if (seen++ == 0) continue; // the function calling this
        tlCodeFrame* frame = tlCodeFrameAs(f);
        tlBCode* code = frameCode(frame);
        tlTraceInfo* info = code->trace;
        if (!info) return tlNull;
        int at = tlBCodeStmtAt(code, frame->pc - 1);
        int site = at >= 1 && at <= info->size? info->sites[at - 1] : 0;
        return tlListFrom2(tlOR_NULL(frame->locals->run), site? tlINT(site) : tlNull);
    }
    return tlNull;
}

//. _values_of(value): all values value has, a #List (`f()` returning `1, 2`: [1, 2]); value is lazy
typedef struct ValuesOfFrame {
    tlFrame frame;
} ValuesOfFrame;

static tlHandle valuesList(tlHandle v) {
    if (v && tlResultIs(v)) {
        int size = tlResultSize(v);
        tlList* list = tlListNew(size);
        for (int i = 0; i < size; i++) tlListSet_(list, i, tlOR_UNDEF(tlResultGet(v, i)));
        return list;
    }
    return tlListFrom1(tlOR_UNDEF(v));
}

static tlHandle resumeValuesOf(tlTask* task, tlFrame* frame, tlHandle value, tlHandle error) {
    if (!value) return null;
    tlTaskPopFrame(task, frame);
    return valuesList(value);
}

static tlHandle _values_of(tlTask* task, tlArgs* args) {
    tlHandle lazy = tlArgsGet(args, 0);
    ValuesOfFrame* frame = tlFrameAlloc(resumeValuesOf, sizeof(ValuesOfFrame));
    tlTaskPushFrame(task, (tlFrame*)frame);
    tlHandle res = tlCallBlock(task, lazy);
    if (!res) return null;
    tlTaskPopFrame(task, (tlFrame*)frame);
    return valuesList(res);
}

// ---- breakpoints: the live editor stops a traced task in front of a statement, and steps ----
// A statement of a registered body has a breakpoint when _code_break says so. When armed
// (_break_set), a task with a trace checks at each statement (OP_STMT, after recording) whether it
// stops there: at a breakpoint, or stepping: in (at the next statement anywhere), over (the next one
// in a frame no deeper than depth), out (one less deep). Depth counts the frames on the stack running
// registered code. Only tasks of a trace made to break stop (see _trace_new), so a task of a run that
// was given up on (aborted, but not ended yet) never does. Stopping parks the task (nothing makes it ready but _break_resume) and wakes the
// task waiting in _break_wait; it takes the step away, _break_set gives the next. One worker only.
enum { STEP_NONE, STEP_IN, STEP_OVER, STEP_OUT };
bool tlBreakArmed = false;
static int breakStep = STEP_NONE;
static int breakDepth = 0;
static tlTask* breakTask = null;  // the task stopped now
static tlList* breakAt = null;    // where: [task, run, body, statement, depth]
static tlTask* breakWaiter = null;
static bool breakSignaled = false;

static void breakSignal() {
    if (!breakWaiter) { breakSignaled = true; return; }
    tlTask* waiter = breakWaiter;
    breakWaiter = null;
    tlTaskReady(waiter);
}

// how deep task is: the frames on its stack running registered code (not lazy ones, they are part
// of the frame they are in)
static int breakDepthFrom(tlFrame* from);
static int breakDepthOf(tlTask* task) {
    return breakDepthFrom(tlTaskCurrentFrame(task));
}

// how deep frame is (see breakDepthOf)
static int breakDepthFrom(tlFrame* from) {
    int depth = 0;
    for (tlFrame* f = from; f; f = f->caller) {
        if (!tlCodeFrameIs(f) || tlCodeFrameIsLazy(f)) continue;
        if (frameCode(tlCodeFrameAs(f))->trace) depth++;
    }
    return depth;
}

// whether stepping stops at depth (not at a breakpoint)
static bool breakStepStops(int depth) {
    if (breakStep == STEP_NONE) return false;
    if (breakStep == STEP_OVER && depth > breakDepth) return false;
    if (breakStep == STEP_OUT && depth >= breakDepth) return false;
    return true;
}

// task stops: where it is goes in breakAt, [task, run, body, statement, depth, kind, values], kind
// null in front of a statement, "end" at the end of a body (statement its last + 1), "return" at
// a return (statement the one returning), values what it returns (a #List)
static void breakStop(tlTask* task, tlCodeFrame* frame, tlTraceInfo* info, int at, int depth, const char* kind, tlHandle values) {
    breakStep = STEP_NONE;
    breakTask = task;
    breakAt = tlListFrom(task, tlOR_NULL(frame->locals->run), tlOR_NULL(info->body), tlINT(at), tlINT(depth),
            kind? (tlHandle)tlSTR(kind) : tlNull, values? values : tlNull, null);
    // the other tasks of its journal stop now too, where they next run (see tlJournalParks), so
    // all is as it was when it stopped; _journal_resume lets them go on
    if (task->journal) task->journal->paused = 1;
    tlTaskWaitFor(task, null);
    breakSignal();
}

bool tlBreakAt(tlTask* task, tlCodeFrame* frame, tlBCode* code, int pc, tlHandle v) {
    tlTraceInfo* info = code->trace;
    if (!tlBreakArmed || breakTask || !task->trace->active || !task->trace->breaks || frame->lazy) return false;
    int at = tlBCodeStmtAt(code, pc - 1);
    if (info->quiet && at >= 1 && at <= info->size && info->quiet[at - 1]) return false;
    bool stop = info->breaks && at >= 1 && at <= info->size && info->breaks[at - 1];
    int depth = breakDepthOf(task);
    if (!stop && !breakStepStops(depth)) return false;
    task->value = tlOR_NULL(v);
    breakStop(task, frame, info, at, depth, null, null);
    return true;
}

// the frame that stopped at its end: when it continues it ends again, and goes on (see beval)
static tlCodeFrame* breakEnded = null;

// a body ends with value v, its last statement ran (OP_END): stop at a breakpoint at its end
// (statement size + 1, see _code_break), or stepping (into, over) when it is a function (ends)
bool tlBreakAtEnd(tlTask* task, tlCodeFrame* frame, tlBCode* code, tlHandle v) {
    tlTraceInfo* info = code->trace;
    if (frame == breakEnded) { breakEnded = null; return false; }
    if (!tlBreakArmed || breakTask || !task->trace->active || !task->trace->breaks || frame->lazy) return false;
    if (!info->body || info->size == 0 || !frame->locals->run) return false;
    bool stop = info->breaks && info->breaks[info->size];
    int depth = breakDepthOf(task);
    if (!stop && !(info->ends && breakStepStops(depth))) return false;
    breakEnded = frame;
    task->value = tlOR_NULL(v);
    breakStop(task, frame, info, info->size + 1, depth, "end", valuesList(tlOR_NULL(v)));
    return true;
}

// a return in frame `from` (or a lazy frame in it) worked out res, it returns from frame `to`:
// stepping (into, over) stops when `to` is a function, as at its end; the return goes on when the
// task continues (see __return)
bool tlBreakAtReturn(tlTask* task, tlCodeFrame* from, tlCodeFrame* to, tlHandle res) {
    if (!tlBreakArmed || breakTask || !task->trace || !task->trace->active || !task->trace->breaks) return false;
    tlTraceInfo* info = frameCode(from)->trace;
    tlTraceInfo* toInfo = frameCode(to)->trace;
    if (!info || !info->body || !toInfo || !toInfo->ends || !from->locals->run) return false;
    int depth = breakDepthFrom((tlFrame*)to);
    if (!breakStepStops(depth)) return false;
    int at = (int)tl_int(tlArrayGet(tlArrayAs(from->locals->run), RUN_STMT));
    task->value = tlOR_NULL(res);
    breakStop(task, from, info, at, depth, "return", valuesList(tlOR_NULL(res)));
    return true;
}

// a stopped deadlock runs on (see tlBreakAtDeadlock): it throws its error
static tlHandle resumeDeadlock(tlTask* task, tlFrame* frame, tlHandle value, tlHandle error) {
    if (!value) return null;
    tlTaskPopFrame(task, frame);
    return tlTaskError(task, value);
}

// task finds it would wait for itself, through tasks waiting for each other (err the DeadlockError
// it is about to throw): when it may stop at breakpoints it stops here instead, as at one (kind
// "deadlock", values [err]), in its innermost frame of traced code, so all tasks are as they were
// when the circle closed; it throws err when it runs on (_break_resume). False when it does not
// stop. Breakpoints need only be armed: no statement has to be marked
bool tlBreakAtDeadlock(tlTask* task, tlHandle err) {
    if (!tlBreakArmed || breakTask || !task->trace || !task->trace->active || !task->trace->breaks) return false;
    tlCodeFrame* frame = null;
    for (tlFrame* f = tlTaskCurrentFrame(task); f; f = f->caller) {
        if (!tlCodeFrameIs(f) || tlCodeFrameIsLazy(f)) continue;
        if (frameCode(tlCodeFrameAs(f))->trace) { frame = tlCodeFrameAs(f); break; }
    }
    if (!frame || !frame->locals->run) return false;
    tlTraceInfo* info = frameCode(frame)->trace;
    int at = tlBCodeStmtAt(frameCode(frame), frame->pc - 1);
    int depth = breakDepthFrom((tlFrame*)frame);
    tlTaskPushResume(task, resumeDeadlock, err);
    breakStop(task, frame, info, at, depth, "deadlock", tlListFrom1(err));
    return true;
}

//. _code_break(code, statements): stop in front of these statements of code (registered with
//. _code_trace; a #List of their numbers, from 1; one more than it has: at its end, after the last
//. ran, before it returns), when a task with a trace runs them and breakpoints are armed
//. (_break_set); null or [] for none
static tlHandle _code_break(tlTask* task, tlArgs* args) {
    tlBCode* code = tlBCodeCast(tlArgsGet(args, 0));
    if (!code || !code->trace) TL_THROW("expect code with a trace (see _code_trace) as args[1]");
    tlList* stmts = tlListCast(tlArgsGet(args, 1));
    tlTraceInfo* info = code->trace;
    if (!stmts || tlListSize(stmts) == 0) {
        info->breaks = null;
        return tlNull;
    }
    int8_t* breaks = malloc_atomic(info->size + 1);
    memset(breaks, 0, info->size + 1);
    for (int i = 0; i < tlListSize(stmts); i++) {
        tlHandle n = tlListGet(stmts, i);
        if (!tlIntIs(n) || tl_int(n) < 1 || tl_int(n) > info->size + 1) TL_THROW("not a statement of that code: %s", tl_str(n));
        breaks[tl_int(n) - 1] = 1;
    }
    info->breaks = breaks;
    return tlNull;
}

//. _break_set(step, depth): arm breakpoints (see _code_break), and step: 0 (no stepping, only at a
//. breakpoint), 1 (in: at the next statement), 2 (over: the next statement no deeper than depth), 3
//. (out: less deep than depth); into and over also stop at the end of a function and at a return
//. (see _code_trace); _break_set() or _break_set(null) disarms, no task stops
static tlHandle _break_set(tlTask* task, tlArgs* args) {
    tlHandle step = tlArgsGet(args, 0);
    tlBreakArmed = step && tlIntIs(step);
    if (!tlBreakArmed) breakEnded = null;
    breakStep = tlBreakArmed? (int)tl_int(step) : STEP_NONE;
    breakDepth = tl_int_or(tlArgsGet(args, 1), 0);
    breakSignaled = false;
    return tlNull;
}

//. _break_stopped(): where a task stopped, [task, run, body, statement, depth, kind, values], or
//. null: run the run of the frame (null for code without runs, a module's main code), body its id,
//. statement the one it stopped in front of (from 1), depth how deep it is (see _break_set); kind
//. null there, `end` at the end of a body (statement one more than it has), `return` at a return
//. (the statement returning; depth that of the function it returns from), values a #List of what
//. it returns; `deadlock` where it found it would wait for itself (values [the DeadlockError], it
//. throws that when it runs on; see tlBreakAtDeadlock)
static tlHandle _break_stopped(tlTask* task, tlArgs* args) {
    return tlOR_NULL(breakAt);
}

//. _break_resume(): let the stopped task run on; false if none was stopped
static tlHandle _break_resume(tlTask* task, tlArgs* args) {
    tlTask* stopped = breakTask;
    if (!stopped) return tlFalse;
    breakTask = null;
    breakAt = null;
    breakSignaled = false;
    tlTaskReady(stopped);
    return tlTrue;
}

//. _break_wait(): wait until a task stops, or _break_signal is called (once for each)
static tlHandle _break_wait(tlTask* task, tlArgs* args) {
    if (breakSignaled) {
        breakSignaled = false;
        return tlNull;
    }
    breakWaiter = task;
    task->value = tlNull;
    tlTaskWaitFor(task, null);
    return null;
}

//. _break_signal(): wake the task in _break_wait (the live editor's run of the statements ended)
static tlHandle _break_signal(tlTask* task, tlArgs* args) {
    breakSignal();
    return tlNull;
}

//. _break_stack(): the #StackTrace of the stopped task, its frames as they are now
static tlHandle _break_stack(tlTask* task, tlArgs* args) {
    if (!breakTask) return tlNull;
    return tlStackTraceNew(breakTask, breakTask->stack, 0);
}

void trace_init() {
    INIT_KIND(tlTraceKind);
    tl_register_global("_trace_new", tlNativeNew(_trace_new, tlSYM("_trace_new")));
    tl_register_global("_trace_runs", tlNativeNew(_trace_runs, tlSYM("_trace_runs")));
    tl_register_global("_trace_stop", tlNativeNew(_trace_stop, tlSYM("_trace_stop")));
    tl_register_global("_trace_active", tlNativeNew(_trace_active, tlSYM("_trace_active")));
    tl_register_global("_trace_clear", tlNativeNew(_trace_clear, tlSYM("_trace_clear")));
    tl_register_global("_trace_returned", tlNativeNew(_trace_returned, tlSYM("_trace_returned")));
    tl_register_global("_trace_value", tlNativeNew(_trace_value, tlSYM("_trace_value")));
    tl_register_global("_trace_seq", tlNativeNew(_trace_seq, tlSYM("_trace_seq")));
    tl_register_global("_trace_trap", tlNativeNew(_trace_trap, tlSYM("_trace_trap")));
    tl_register_global("_trace_trapped", tlNativeNew(_trace_trapped, tlSYM("_trace_trapped")));
    tl_register_global("_trace_here", tlNativeNew(_trace_here, tlSYM("_trace_here")));
    tl_register_global("_code_trace", tlNativeNew(_code_trace, tlSYM("_code_trace")));
    tl_register_global("_values_of", tlNativeNewLazy(_values_of, tlSYM("_values_of"), 0x1));
    tl_register_global("_code_break", tlNativeNew(_code_break, tlSYM("_code_break")));
    tl_register_global("_break_set", tlNativeNew(_break_set, tlSYM("_break_set")));
    tl_register_global("_break_stopped", tlNativeNew(_break_stopped, tlSYM("_break_stopped")));
    tl_register_global("_break_resume", tlNativeNew(_break_resume, tlSYM("_break_resume")));
    tl_register_global("_break_wait", tlNativeNew(_break_wait, tlSYM("_break_wait")));
    tl_register_global("_break_signal", tlNativeNew(_break_signal, tlSYM("_break_signal")));
    tl_register_global("_break_stack", tlNativeNew(_break_stack, tlSYM("_break_stack")));
    tl_trace_trapped = tlSYM("trapped at a run (see _trace_trap)");
}
