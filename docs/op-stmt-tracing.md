# OP_STMT: tracing and breakpoints in the VM

Status: tracing and breakpoints built on branch `op-stmt`, 2026-12-14 (focus v2 not yet). Replaces
the live editor's parse-tree rewrite (`instrument` in `modules/live/server.tl`) with one opcode the
VM checks between statements, and moves the trace state from globals to the task.

This was designed and built in the C VM, whose files and functions (`vm/trace.c`, `tlBreakAt`,
`beval`, ...) it names; that VM is in the history of master up to `2f40c1a`. The Rust VM does the
same in `src/trace.rs` (`Vm::trace_unwind`, `break_at`, `break_at_end`, `break_at_return`), with
`Code::stmt_at` (`src/code.rs`) for `tlBCodeStmtAt` and `Vm::exec` (`src/vm.rs`) for `beval`.

What was built, and where it differs from the design below:
- `vm/trace.c`: `_trace_new`, `Task.new(trace=t)`, `_trace_runs`, `_trace_stop`, `_trace_returned`,
  `_code_trace`, `_trace_here`, `_values_of`, and the old `_trace_value`, `_trace_seq`,
  `_trace_trap(ped)` moved from `vm/object.c`; `_module_codes` is in `vm/bcode.c`. Spec:
  `spec/trace.tl`. `_trace_enter`, `_trace_all` and the `.t` local are gone.
- A run starts at the first `OP_STMT` of a call (after the default arguments), or at `OP_END` for a
  body without statements, and counts its statements (`run[9]`, 0-based); errors and `_trace_here`
  find the statement from the pc (`tlBCodeStmtAt`, of `pc - 1`: a frame at a call is past it).
- A class constructor has one more `OP_STMT`, before its `_seal`, so its last statement records
  what it left and not the object; `analyze` adds an empty statement for it.
- Per statement `_code_trace` takes a value point and mode (first value, all values, what a
  `return` returns), an error point and a print site; a `return a, b` is one point with a list, not a
  point per value.
- `server.tl`: `analyze` replaces `instrument` (no rewriting), `registerCodes` matches each body to
  its code by offset and statement count; `print` is `scriptPrint`, which asks `_trace_here()`.
  The page and its JSON are unchanged. Compared on the example and test scripts against master: the
  same values, runs, errors and stacks; a top-level `return x if c` now ends the script (master
  missed it); traced loops run 10–30% faster than with the rewrite.

Breakpoints and stepping, and where they differ from the design below:
- Simpler than a session per trace: one stopped task at a time, the state global (one worker only).
  `_code_break(code, stmts)` marks statements of a traced code (`info->breaks`), `_break_set(step,
  depth)` arms them: 0 breakpoints only, 1 into, 2 over, 3 out; `_break_set()` disarms. `tlBreakAt`
  runs at each `OP_STMT` of a traced task when armed, after the trace hook; the depth is the traced,
  non-lazy code frames on the stack (`breakDepthOf` walks it). Breakpoints stay armed while stepping.
- Only tasks of a trace made with `_trace_new(true)` stop: the tasks of a statement the editor gave
  up on (aborted, not ended yet) never do, which stopped a new session in the old one at first.
- Stopping sets `frame->pc` past the `OP_STMT` and `frame->stepping = 2`, so `resumeBFrame` goes
  on at that pc (`vm/debugger.c` and `stepping` stay for now).
- `_code_trace` takes the quiet statements, not in the source: stepping never stops in front of the
  one before a constructor's seal.
- Server: `breakTargets` finds the statements on the asked line from `analyze`'s bodies (`[line,
  pos]` per statement) and the top-level statements; `breakArm` marks them in the code of each
  statement as it runs. The page is the `breakpoints` branch's, pausing in front of a statement.

## Why

Today the live editor rewrites every statement it compiles: each body starts with
`.t = __enter(parent, body)`, and each statement becomes `__trace(.t, point, stm)`,
`__traceAll(...)`, `__print(.t, site, ...)` or gets `__returned()` in front of it. That has costs:

- Only code the editor compiled itself is traced. A function in another module (`aoc.tl`, the std
  lib) can be called but not looked into, focused on or stopped in.
- It changes the code being traced: hidden points for parameters, `peek` refs so reading a function
  does not close it, `.t` as a `localdecl` in class bodies, a special case for the call that ends a
  function, `ERROR_SITES` to map an error's offset back to a statement. About 400 lines of
  `server.tl` exist to make the rewrite behave like the original.
- Every traced statement is two native calls (`__trace` and the statement), every body one more
  (`__enter`); every traced body has an extra local.
- The trace state is global in C (`traceSeq`, `traceTrap`, and on the `breakpoints` branch
  `breakArmed`, `breakTask`, ...): two tasks tracing at once mix their data.
- Breakpoints (branch `breakpoints`) can only stop where a probe was injected.

## The opcode

`OP_STMT` is a data op of one byte, `0xC0 + 27` (0xDB, the next free slot after `OP_EVRSTORE`;
31 is the limit), without operands. The op scanners (`create_lazy`, `skip_ccall`, `skip_pcalls`,
`skip_value_consumers`) need no change; `op_name`, `disasm`, `tlBCodeVerify`'s skip switch and
`_env_locals` get a case.

**No statement index in the code.** Everything that needs to know which statement it is can work
it out:

- **The statement index is the count of `OP_STMT`s up to the pc.** `tlBCodeVerify` already walks
  every op when a module loads; it also collects the pcs of the `OP_STMT`s into a sorted
  `int* stmts` on the `tlBCode` (as `tlBCodePosOpsForPc` counts the ops that have a source
  position, but kept, not recounted). `tlBCodeStmtAt(code, pc)` is a binary search: the index of
  the statement the pc is in, 0 before the first. A lazy frame runs in the code of the body it is
  in, so its pc gives the statement too.
- **On the hot path not even that.** The statements of a body always run in order: a body has no
  jumps, since loops and branches are calls, guards skip only within one statement, and `return`,
  `goto` and errors leave the frame. So a run counts: each `OP_STMT` is the next statement,
  `run->stmt += 1`, no lookup.
- **Off the hot path, the pc.** An error and a `return` are put at `tlBCodeStmtAt(code, pc)` of
  the frame they happen in. That is also more exact than the counter: a lazy forced later than
  the statement that made it (a `&x` kept and called after) belongs to the statement that has its
  code, which the pc tells and the counter does not.
- **Breakpoints are kept as pcs**: `tlBCode -> set of pcs`, compared with `frame->pc`, which `beval`
  already sets to the op's pc before reading it. That works in a frame without a run, too.

**Where the compiler emits it.** In `emittop`, before every statement of a body *that came from
the source*, the first one too: that has no value to record, but it makes a breakpoint or a step
on the first line work like any other line, in any code. Not before statements the compiler adds
itself (`argdefaults`), and not inside expressions: lazy arguments and guard conditions have no
statements. Guard bodies, blocks, functions, `( )` scopes and class bodies are their own
`tlBCode`, so they get their own numbering. A class body's statements are reshaped by `lex`
(`setfield` calls, methods moved out); `lex` marks the term it makes from a source statement as
one, so `emittop` knows where to emit. There is never an `OP_STMT` right before `OP_END`, so
`_frame_allStored` (which looks at `size - 3`) keeps working.

**Debug info.** `debuginfo.stmts`: the statements' `[start, end]` source offsets in the order
their `OP_STMT`s are in the code, so the k-th `OP_STMT` is the k-th entry (start of its first
token, end of its last, not looking inside the bodies it contains: what `span` in `server.tl`
computes now). The VM does not need it to run; it is for the server and for `_break_line`.
`debuginfo.offset` (where the body starts) already exists (`_module_code_at`).

**What it costs when nothing traces** (measured on branch `op-stmt`, 2026-12-14, 5 alternating
rounds against master, best of each). `OP_STMT` is checked right after an op is read, marked
unlikely, so it skips the work `beval` does before every op (debugger, lazy argument, pc check):

| where the check is | `bench/controlflow.tl` total | `bench/statements.tl` (worst case) |
|---|---|---|
| in the data-op `switch` | +3.7% (+2–4% each) | +10–11% |
| at the fetch, plain `if` | +4.6% (every op pays the compare) | +5–6% |
| at the fetch, `__builtin_expect(op == OP_STMT, 0)` | **+0.8%** (0–1% each) | **+2–7%** (varies between sessions) |

The outlier is `guards (control)` at about +9%, but master itself swings between 84 and 94 ms
there: each guard body is a block of one statement, so it pays one `OP_STMT` per guard taken.
Recommendation stands: always emit them.

**What it does.** Between two statements of a body the frame's call stack is empty (`calltop ==
-1`) and the register `v` holds the value of the statement that just ran (stores leave `v`
alone; a multiple assignment leaves the whole `Result` in it). So:

```c
frame->pc = pc;
op = ops[pc++];
if (__builtin_expect(op == OP_STMT, 0)) {
    // frame->pc is this op's pc, pc the next op's; v is untouched
    if (task->trace && !tlTraceStmt(task, frame, pc, v)) return null; // parked at a breakpoint
    frame->pc = pc;
    op = ops[pc++];
}
```

`tlTraceStmt` (out of line, in a new `vm/trace.c`):

1. If the frame's body is traced (its run, see below, is set): record `v` as the value of
   statement `run->stmt` (not when it is 0: nothing ran yet), then `run->stmt += 1`.
2. If the session has breakpoints or is stepping: check them (see "breakpoints"); on a match park
   the task and return false.

## Where the trace lives

### Session, task, run

```
tlTrace (session, the editor makes one)          task->trace points here
  modules   tlBModule -> true: bodies of these get runs (others: only breakpoints)
  tasks     tlTask -> tlTaskTrace, in the order they started tracing
  seq       numbers all runs in the order they start, across its tasks
  breaks, enters, step, stepDepth, stopped...    (see breakpoints)

tlTaskTrace (one per task)                       task->taskTrace caches it
  ordinal   its number in the session (1 = the task the editor started)
  top       tlBCode -> runs, for runs with no parent run in this task (TRACE_STATE[2] now)
  totals    tlBCode -> how many runs of that body this task started

run (tlArray, the layout _trace_enter makes now, plus 3 slots)
  1 values   statement index -> value  (-index -> true for undefined, -index -> count for several)
  2 children tlBCode -> runs, of the bodies that ran inside this run
  3 n        its number among the runs of its body in its parent
  4 parent   the run it is in, or null
  5 body     the tlBCode (was: an int id from the rewrite)
  6 runs     [count, first, second, third, third last, second last, last, kept, ranIn]
  7 seq      order it started in the session
  8 versions statement index -> _mutable_version
  9 errors   statement index -> [error, origin]   (was: offset)
 10 stmt     the statement running now (counted, see the opcode)
 11 args     the tlArgs it was called with (fn, this, arguments, named, block)
 12 total    its number among all runs of its body in this task
```

This is what the user described as task -> traces -> trace per code block: per task a table, per
body the first three and last three runs. The tree (children per run, so a block inside a
function shows what it did in *that* call of the function) stays, because the editor is built on
it. `traceKeep`, `traceRanIn`, `traceVersion`, `traceRecord` move to `vm/trace.c` as they are.

Phase 1 keeps runs as `tlArray`s with this layout so `summarize` in `server.tl` changes little;
a C struct with accessors can come later, once the server reads runs through natives.

### Which run a frame belongs to: a field on `tlEnv`

Today a body finds its run in its local `.t`, and a nested body finds its parent by reading `.t`
from the scope around it. The VM equivalent is a field `run` on `tlEnv`, set when a frame's
locals are made for a traced body:

- **Lazy frames** (`eval_lazy`: `x if c`, `and`, `try(f())`) share the env of the body they are
  in, so they see its run without anything extra.
- **Parent run** is found lexically, as now: walk `closure->env`, `->parent` to the first env with
  a run. A block called by `List.map` gets the run of the function that made the block as parent,
  not `List.map`.
- **Errors**: `tlTraceUnwind` reads `frame->locals->run` instead of the `.t` local, and records
  the error at `tlBCodeStmtAt(code, pc)` of the frame it unwinds, so `ERROR_SITES` and
  `errorPoint` go away.
- **return**: `__return` runs in the frame of the body that has the `return`; it records `res` at
  the statement of its pc (`tlBCodeStmtAt`) before it unwinds (all values, a `Result` when there are several).
  The hidden `retOf` points go away: the server splits the list.

Alternative: a `run` field on `tlCodeFrame`, `tlBClosure` and `tlBLazy` (captured at bind and at
`create_lazy`). That costs nothing for calls of untraced code but touches three structs and three
code paths; the env field is one word per call and exactly mirrors what `.t` does now.
Recommendation: the env field.

A closure made in task A and called in task B (a block passed to `!f()`): its parent run belongs
to A's task trace. B then records the run as one of its own top runs, with parent null, so the
two tasks' data never mix. The run notes nothing about A; the editor shows it under the task.

### Hooks

| Where | What |
|---|---|
| `eval_args`, new frame, `task->trace` set, `bcode->mod` in `trace->modules` | `tlTraceEnter`: make the run (`_trace_enter` now), `run[11] = args`, `env->run = run`; check `enters` (focus, see below) |
| `OP_STMT` | value of the statement that just ran, then the next one is running (`run->stmt += 1`); breakpoints |
| `OP_END` | value of the last statement (only when the frame has a run), before the pop |
| `__return` | the returned value(s) at the current statement; the run records it returned |
| `resumeBFrame` with an error | `tlTraceUnwind`, at the statement of the frame's pc |
| `print` (hotel) | `_trace_here()` gives `[run, stmt]` of the nearest traced frame; the entry is kept there |

The top-level statement is a body like any other (the module's `<main>`), so `TRACE_TOP`, the
`__traceAll(__top, ...)` wrapping and `__returned` go away too: the server reads the main run's
last value, and whether it returned.

Values of *every* statement are kept now, also loops, calls with a block, definitions. The
server already decides which points show (`traceKind`), and the definitions' values replace the
hidden points for functions defined in a body. This keeps a few more values alive (only in the
first/last three runs); if that shows in memory, a second opcode (`OP_STMTX`,
"keep no value") can mark the statements the editor never shows, but start without it.

## Breakpoints and stepping

The natives of the `breakpoints` branch move to the session, so they work per trace:

- `breaks`: `tlBCode -> set of pcs` of `OP_STMT`s. `_break_line(module, line)` finds them from
  `debuginfo.stmts` and the code's `stmts` pcs (every body of the module whose statement starts on that line). Breakpoints
  work in any code, traced module or not: the check runs when `task->trace` is set, whatever the
  frame's run. When `trace->breaks` is empty the check is skipped.
- `step`: in (the next `OP_STMT` or run start anywhere), over (the next `OP_STMT` in a frame with
  `frame.depth <= stepDepth`), out (`< stepDepth`). `tlFrame.depth` already exists, set in
  `eval_args`, so no stack walk (`breakDepthOf` on the branch walks it).
- `enters`: stop when a given run starts (focus, see below).

**Stopping** at an `OP_STMT`: `frame->pc` already points past the operand, `task->value = v`,
`tlTaskWaitFor(task, null)`, return null. `_break_resume` makes it ready; the scheduler resumes the
frame through `resumeBFrame` with `v`, which goes through the normal `resume:` path with an empty
call stack and continues at the next op: no `stepping` state, no repeat of the check. This
replaces `vm/debugger.c` and `frame->stepping` (unused), which can be removed.

The stopped task keeps its whole stack: `_break_stack()` gives a `StackTrace` with locals, as the
branch has it now.

## Natives (hotel side)

```
t = _trace_new()                       a session
_trace_module(t, module)               trace the bodies of a module (compiler.load(...).module)
Task.new(trace=t)                      the task and the tasks it starts trace into t, each its own task trace
_trace_runs(t, task)                   that task's top runs: tlBCode -> runs (what TRACE_STATE[2] is now)
_trace_tasks(t)                        [task, ...] in order
_trace_here()                          [run, stmt] of the nearest traced frame, or null
_trace_seq(t)
_code_info(code)                       {module, offset, stmts}: to map a tlBCode to the editor's body id
_break_set(t, breaks, enters, step, depth)   _break_line(module, line) -> [code, stmt] pairs
_break_wait(t) _break_stopped(t) _break_resume(t) _break_stack(t) _break_signal(t)
```

`_trace_enter`, `_trace_value`, `_trace_all`, `_trace_trap`, `_trace_trapped`, `_break_statement`
and the global trace state go away once the server no longer uses them.

## Server and page

`instrument` becomes an analysis: it still walks the parse tree to produce `bodies` (line, col,
inline, parent, names, guard head, cls) and `points` (line, col, end, name, passive, assert,
print, multi), keyed by the body's start offset and the statement's index in its body, but it no
longer returns a new tree; `compileStatement` compiles the parse tree as it is, and calls
`_trace_module`. After loading, each body's `tlBCode` is mapped to its id with
`_module_code_at(module, pos)` (or `_code_info`), and a per-body list maps statement index to
point id.

`summarize` translates while it builds the JSON: body `tlBCode -> id`, statement index -> point
id, parameter points from `run[11]` (args by name, from the code's argspec), return values from
the list. The JSON the page gets has the same shape as now, so **the page does not change** in
phase 1–2. Print entries carry `[run, stmt]` instead of a site; the site is the point of that
statement.

Each statement already runs in a task of its own, so "a new trace per statement" becomes "a new
task trace": `TRACE_STATE[2] = runs` goes away.

What the page will see differently: errors and prints land on the statement they happened in,
not on a sub-expression site (same in practice: the rewrite only had statement sites); and values
of code from other modules, once the editor traces them.

## Focus, next step

Today (README "Focusing on a run"): replay the statement with `_trace_trap(path)`, which *throws*
when the run starts; the stack is unwound, `trace.frame(n)` gives `fn` and `args`, then each edit
calls `_closure_with_code(fn, code)` with those args in a task with its own journal, undone after.

With the VM hooks:

1. **Any run, by identity `[task ordinal, body, total]`** (`run[12]`), not by a path through kept
   runs. The page can offer run 57 of 100 even though only six were kept: replay is
   deterministic (journal, tape, random seed), so the 57th run of that body in that task is the
   same run. Bodies are found again by position after a recompile, as now.
2. **Stop, don't throw**: `enters` parks the task as the run starts, *before* its first
   statement, with its whole stack (callers, their locals) intact. The page can show the stack
   while focused, and unfocusing can later continue that task instead of starting over.
3. **Repeat**: `fn` and `args` are `run[11]`, no stack search needed. Each repetition runs
   `_call_with_args(_closure_with_code(fn, newCode), args)` in a task with a journal of its own and
   a copy of the tape cursor at the stop, then undoes that journal. The parked task's own journal
   is not touched, since everything the repetition changed is put back before anything else runs.
4. **Any code block**: guards, blocks, `( )` scopes and bodies in other modules have runs like
   functions, so all of them can be focused. Calls inside the repeated body (its callees, also
   recursive calls) are traced as children of the repeated run with no extra work. Done
   differently: `Task.new(swap=...)` hot-swaps code per task in `eval_args` (old code → new code,
   undefined or an error), so a recursive call and every function the focused call reaches run as
   edited (README "Focusing on a run").

## Build order

1. **Opcode only.** `OP_STMT` in the compiler (`writeCode`, `emittop`, `lex` marking source
   statements, `debuginfo.stmts`) and VM (op, disasm, verify collecting `stmts`, `tlBCodeStmtAt`), as a no-op. `make pregen`. Measure
   `bench/controlflow.tl` against master. Spec: `_code_info` lists the statements of a function.
2. **Trace in C.** `vm/trace.c`: `tlTrace`, `tlTaskTrace`, `Task.new(trace=)`, `env->run`, the
   hooks, the natives above. Spec in `spec/trace.tl`: values per statement, first/last three,
   lexical parent of a block in `map`, return values, errors at their statement, two tasks not
   mixing, multiple values.
3. **Server on the VM trace.** `instrument` becomes analysis only; `summarize` translates; the
   old natives stay until this passes the live editor's tests by hand (example.tl, classes,
   guards, printing, errors in blocks, focus).
4. **Breakpoints in the VM.** Port the `breakpoints` branch's UI to `_break_*` on the session.
5. **Focus v2.** Stop instead of trap, any run by identity, focus on any body.
6. Remove `_trace_enter`/`_trace_value`/`_trace_all`/`_trace_trap`, `vm/debugger.c`,
   `frame->stepping`, the hotel fallbacks (`traceEnter`, `traceValue`).

## Open questions

- **Always emit `OP_STMT`?** Decided by step 1's measurement; recommended yes.
- **Tasks a traced task starts**: recommended that they inherit the session and get their own
  task trace (as journals are inherited). The page then needs a way to show them; until it has
  one, only the first task's runs are shown, as now.
- **Merge `breakpoints` first or port it?** Its UI fits on top of this as is; its C natives are
  replaced. Recommended: build this on master, then bring the branch's `index.html` and
  `server.tl` parts over in step 4.
