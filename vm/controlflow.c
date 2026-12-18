// author: Onne Gorter, license: MIT (see license.txt)

// hotel control flow functions, if, loop, break, continue etc ...
//
// Notice these could have been implemented in the language. They are here for convenience and
// speed: `if`, `and`, `or` and `while` take lazy arguments (see tlNativeNewLazy), like their
// hotel versions in test/controlflow-hotel.tl.
//
// Here you also find, return, goto, continuation; these cannot be implemented in the language.
//
// TODO instead of jumping (return, goto, continuation), lets unwind the stack without values
//      gives frames a change to release locks and run defers

#include "platform.h"
#include "controlflow.h"

#include "value.h"
#include "task.h"
#include "frame.h"
#include "eval.h"
#include "sym.h"
#include "args.h"

static tlHandle _break(tlTask* task, tlArgs* args) {
    return tlTaskError(task, s_break);
}

static  tlHandle _continue(tlTask* task, tlArgs* args) {
    return tlTaskError(task, s_continue);
}

// loop
typedef struct LoopFrame {
    tlFrame frame;
    tlHandle block;
} LoopFrame;

static tlHandle resumeLoop(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    if (error == s_continue) {
        tlTaskClearError(task, tlNull);
        tlTaskPushFrame(task, _frame);
        return null;
    }
    if (error == s_break) return tlTaskClearError(task, tlNull);
    if (!value) return null;

    LoopFrame* frame = (LoopFrame*)_frame;
again:;
    // loop bodies can be without invokes, so make loop also accounts quota
    assert(!tlTaskHasError(task));
    if (!tlTaskTick(task)) {
        if (tlTaskHasError(task)) return null;
        tlTaskWaitFor(task, null);
        if (task->journalParked) return null;
        // TODO move this to a "after stopping", otherwise real threaded envs will pick up task before really stopped
        tlTaskReady(task);
        return null;
    }
    assert(!tlTaskHasError(task));

    tlHandle res = tlEval(task, tlCallFrom(frame->block, null));
    if (!res) return null;
    goto again;
    fatal("not reached");
    return tlNull;
}

static tlHandle _loop(tlTask* task, tlArgs* args) {
    tlHandle block = tlArgsBlock(args);
    if (!block) TL_THROW("loop requires a block");

    LoopFrame* frame = tlFrameAlloc(resumeLoop, sizeof(LoopFrame));
    frame->block = block;
    tlTaskPushFrame(task, (tlFrame*)frame);
    return resumeLoop(task, (tlFrame*)frame, tlNull, null);
}

//. if(cond, [then], [else]): if #cond is true, run the block or evaluate #then, else run the else
//. block or evaluate #else; #then and #else are lazy, only one of them is ever evaluated
//. > if(1 > 0, "yes", "no") == "yes"
//. > x = "big" if n > 100
static tlHandle _if(tlTask* task, tlArgs* args) {
    tlHandle cond = tlArgsGet(args, 0);
    if (cond && tl_bool(cond)) {
        tlHandle then = tlArgsBlock(args);
        if (!then) then = tlArgsGet(args, 1);
        return tlCallBlock(task, then);
    }
    tlHandle els = tlArgsGetNamed(args, s_else);
    if (!els) els = tlArgsGet(args, 2);
    return tlCallBlock(task, els);
}

//. and(left, right): `left and right`, if #left is false, return it, else evaluate and return #right
static tlHandle _and(tlTask* task, tlArgs* args) {
    tlHandle left = tlArgsGet(args, 0);
    if (!left) left = tlNull;
    if (!tl_bool(left)) return left;
    return tlForce(task, tlArgsGet(args, 1));
}

//. or(left, right): `left or right`, if #left is true, return it, else evaluate and return #right
static tlHandle _or(tlTask* task, tlArgs* args) {
    tlHandle left = tlArgsGet(args, 0);
    if (!left) left = tlNull;
    if (tl_bool(left)) return left;
    return tlForce(task, tlArgsGet(args, 1));
}

//. xor(left, right): `left xor right`, true if exactly one of #left and #right is true, else false;
//. unlike `and` and `or` it always evaluates both
//. > (true xor false) == true
static tlHandle _xor(tlTask* task, tlArgs* args) {
    return tlBOOL(tl_bool(tlArgsGet(args, 0)) != tl_bool(tlArgsGet(args, 1)));
}

// while
typedef struct WhileFrame {
    tlFrame frame;
    tlHandle cond;
    tlHandle block;
    bool incond; // the value we resume with is that of the condition, not of the block
} WhileFrame;

static tlHandle resumeWhile(tlTask* task, tlFrame* _frame, tlHandle value, tlHandle error) {
    WhileFrame* frame = (WhileFrame*)_frame;
    if (error == s_continue) {
        tlTaskClearError(task, tlNull);
        tlTaskPushFrame(task, _frame);
        frame->incond = false;
        return null;
    }
    if (error == s_break) return tlTaskClearError(task, tlNull);
    if (!value) return null;

    if (frame->incond) goto check;
    for (;;) {
        frame->incond = true;
        value = tlCallBlock(task, frame->cond);
        if (!value) return null;
check:;
        if (!tl_bool(value)) {
            tlTaskPopFrame(task, _frame);
            return tlNull;
        }
        frame->incond = false;
        value = tlInvoke(task, tlCallFrom(frame->block, null));
        if (!value) return null;
    }
}

//. while(cond): run the block as long as #cond is true, #cond is lazy and evaluated before each run
//. > while n < 10: n += 1
static tlHandle _while(tlTask* task, tlArgs* args) {
    tlHandle block = tlArgsBlock(args);
    if (!block) TL_THROW("while expects a block");

    WhileFrame* frame = tlFrameAlloc(resumeWhile, sizeof(WhileFrame));
    frame->cond = tlArgsGet(args, 0);
    frame->block = block;
    tlTaskPushFrame(task, (tlFrame*)frame);
    return resumeWhile(task, (tlFrame*)frame, tlNull, null);
}

// temporary? solution to "x, y = y, x" -> "x, y = multi(y, x)"
static tlHandle _multiple_return(tlTask* task, tlArgs* args) {
    return tlResultFromArgs(args);
}

static const tlNativeCbs __controlflow_natives[] = {
    { "break", _break },
    { "continue", _continue },
    { "loop",  _loop },
    { "multi", _multiple_return },
    { "xor",   _xor },
    { 0, 0 },
};

void controlflow_init() {
    tl_register_natives(__controlflow_natives);
    tl_register_global("if", tlNativeNewLazy(_if, tlSYM("if"), 0x6));          // then, else
    tl_register_global("and", tlNativeNewLazy(_and, tlSYM("and"), 0x2));        // right
    tl_register_global("or", tlNativeNewLazy(_or, tlSYM("or"), 0x2));           // right
    tl_register_global("while", tlNativeNewLazy(_while, tlSYM("while"), 0x1));  // cond
}

