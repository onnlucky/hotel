#ifndef _trace_h_
#define _trace_h_

// Tracing: what the functions and blocks of a script did, for the live editor. The compiler puts
// an OP_STMT before every statement of the source; a task with a trace (Task.new(trace=t)) records,
// for the bodies the live editor registered (_code_trace), each call as a run: the value of each
// statement, the errors that unwound it, and the runs of the bodies inside it. See trace.c.

#include "tl.h"
#include "bcode.h"

TL_REF_TYPE(tlTrace);

// a trace: where the runs of the bodies that are not inside another traced run go
struct tlTrace {
    tlHead head;
    tlHashMap* top;  // body -> runs (see traceEnter)
    bool active;     // false after _trace_stop: the tasks that have it record no more
    bool returned;   // a `return` returned from the code of a module (see tlTraceReturn)
    bool breaks;     // its tasks stop at breakpoints and step (see _break_set), others never do
};

// what to record of the value of a statement
enum { TRACE_NONE = 0, TRACE_FIRST = 1, TRACE_ALL = 2, TRACE_RETURN = 3 };

// what the live editor registered for a body (see _code_trace); hangs off its tlBCode
typedef struct tlTraceInfo {
    tlHandle body;     // the id of the body, or null: no runs (a module's main code), only print sites
    int size;          // its statements
    int* values;       // per statement the point its value is recorded at, 0 for none
    int8_t* modes;     // per statement what is recorded (TRACE_FIRST, ...)
    int* errors;       // per statement the point an error that unwinds it is recorded at, 0 for none
    int* sites;        // per statement the print site of the print call in it, 0 for none
    int params;        // the parameters, recorded when the first statement starts
    int* paramPoint;
    int* paramLocal;   // the local the parameter is in (a default value), or -1
    int* paramArg;     // where it is in the argspec
    int8_t* breaks;    // per statement whether a task stops in front of it (see _code_break), or null
    int8_t* quiet;     // per statement whether stepping never stops in front of it (not in the source)
    bool ends;         // stepping stops at the end of a run of it, before it returns (a function)
} tlTraceInfo;

// the hooks of the interpreter (bcode.c): a statement starts (false: the task threw, a trap of
// _trace_trap), a body ends with value v, a return returns res from frame `from` to the caller of
// frame `to`, an error unwinds a frame
bool tlTraceStmt(tlTask* task, tlCodeFrame* frame, tlBCode* code, tlHandle v);
bool tlTraceEnd(tlTask* task, tlCodeFrame* frame, tlBCode* code, tlHandle v);
void tlTraceReturn(tlTask* task, tlCodeFrame* from, tlCodeFrame* to, tlHandle res);
void tlTraceUnwind(tlTask* task, tlFrame* frame, tlHandle error);

// breakpoints and stepping (see _break_set): when armed, a traced task checks at each statement
// whether it stops in front of it; true: it stopped, the task waits (the frame continues at pc).
// It also checks at the end of a body (v what it returns; the frame ends again when it continues)
// and when a return worked out what it returns (see tlBreakAtReturn)
extern bool tlBreakArmed;
bool tlBreakAt(tlTask* task, tlCodeFrame* frame, tlBCode* code, int pc, tlHandle v);
bool tlBreakAtEnd(tlTask* task, tlCodeFrame* frame, tlBCode* code, tlHandle v);
bool tlBreakAtReturn(tlTask* task, tlCodeFrame* from, tlCodeFrame* to, tlHandle res);
bool tlBreakAtDeadlock(tlTask* task, tlHandle err);

// how many times a MutableList, MutableMap, ... changed so far, -1 for other values (object.c)
intptr_t tlMutableVersion(tlHandle v);

void trace_init();

#endif
