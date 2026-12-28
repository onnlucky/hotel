# AGENTS.md — working in the hotel repo

Hotel is a dynamic, mostly-immutable, concurrent scripting language (author: Onne
Gorter, ~2012–2015, revived for Advent of Code). This file is the cheat sheet for
agents: how to build/run/test, where things live, and the language syntax with the
gotchas that are not obvious from reading code.

## Build, run, test

Hotel is a Rust project: the VM is the cargo crate at the root (`src/`, binary `tl`), the standard
library, compiler and REPL are hotel (`modules/`). The C VM it was first written in is gone (it is in
the history of master, up to `2f40c1a`).

```bash
make                     # ./tl (cargo build --release, copied to the root), modules/*.tlb, modules/tldoc.txt
make tl                  # just the interpreter
make test                # cargo test, test/spec/*.tl, test/noboot, test/scripts/*.tl, test/canvas
make test-wasm           # the specs on the VM in wasm, in node; one: node test/wasm.mjs string
test/runspec.sh string   # run one spec file: test/spec/string.tl
make pregen              # recompile src/boot/init.tlb and compiler.tlb, after changing modules/init.tl or compiler.tl
make parsers             # regenerate src/parser/*.rs from tools/parser/*.tlg
make web                 # the editor in the browser (VM in wasm) into target/web
make install             # installs to /usr/local (bin/tl, bin/tlmeta, lib/tl/*.tl, *.tlb, tldoc.txt, live/)
make BUILD=debug         # cargo's dev profile (target/debug) instead of --release
./tl test/bench/controlflow.tl  # benchmarks control flow, calls and sorting; test/bench/run.sh the --init ones
./tl test/bench/suite.tl         # the whole interpreter, 22 benchmarks; in wasm: node test/bench/wasm.mjs
node test/bench/ab.mjs A B       # two built checkouts side by side, natively and in wasm
```

- `./tl` is a copy of `target/release/tl`; `target/release/tl` itself also finds the checkout's modules
  (`checkout_modules` in `src/main.rs`).
- Module path: `TL_MODULE_PATH` (`:` separated) if set; otherwise a `tl` with `modules/`
  next to it (`./tl` in the repo, also via a symlink) uses that checkout's `modules`; otherwise the
  installed `$(prefix)/lib/tl` (`TL_PREFIX` when built, `make` passes `PREFIX`). So `./tl script.tl`
  uses the repo's modules and `/usr/local/bin/tl` the installed ones. `system.exe` is the resolved
  binary path.
- `tl` with no arguments starts the interactive REPL (`modules/commandline.tl`); without a terminal it
  runs its input the same way, a statement at a time: `echo "1 + 1" | tl` prints 2.
- `tl --editor [file.tl or directory] [port]` starts the live browser editor (`modules/live/`, its compiled
  `server.tlb` when that is not older) and prints its url; it has a file list, and
  runs files on edits, only their tests, or by hand (its README); without a file it edits a scratch file
  (`~/.tlscratch.tl`).
- The same editor in the browser, on the VM in wasm (`wasm/`, a crate of its own using the root one):
  `web/build.sh` (`make web`) builds it into `target/web`; `./tl web/dev.tl [port]` (8018) serves that
  and builds again when the VM, a module or the editor changes, and the open page's green ↻ button
  reloads into the new build. `?demo=actors` opens the concurrency demo, `modules/live/actors.tl`.
- `tl file.tl a b` runs a script; `args` holds `["a","b"]`. An uncaught error prints its message and
  the script's frames with their line of code (`_uncaughtText` in `modules/init.tl`), a parse error
  the line with a caret and the fix the live editor would offer (`parsehint.explain`, in
  `modules/parsehint.tl`, which also has the editor's statement splitter); `tl --debug file.tl`
  prints the full stack, hotel's own frames too. If the script's last
  expression has a value, it is printed (that is how AoC answers get shown).
- `tl --init file.tlb` boots another init (and the `compiler.tlb` next to it); `tl --disasm`,
  `--links`, `--missing` look at a compiled module, `tl --parse file.tl` prints a parse tree.
- Module loading prefers `name.tlb` (compiled) if it is not older than `name.tl`, else
  compiles `name.tl`. After editing a module either rebuild (`make`) or just rely on the newer `.tl`
  being picked up.
- Bootstrap: `src/boot/init.tlb` and `src/boot/compiler.tlb` are built into `tl` (`include_bytes!`).
  `make pregen` compiles the sources with `tl`, then again with the compiler that gave; a second
  `make pregen` changes nothing. The compiler writes an Object's keys sorted and tlmeta walks the rules
  by name, so the output does not depend on hash order.
- The plain `tl` on `PATH` (`/usr/local/bin/tl`) uses the installed modules; changes to
  the REPL or modules only show up there after `make install`.

## Repo layout

| Path | What |
|---|---|
| `src/` | The VM in Rust: values (`value.rs`, `collections.rs`, `number.rs`), counting, collecting cycles and memory (`heap.rs`, `pool.rs`), bytecode loader, what it is decoded to and the interpreter (`code.rs`, `decode.rs`, `vm.rs`, `ops.rs`; see "The interpreter" below), tasks and locks (`task.rs`), tracing (`trace.rs`), journals (`journal.rs`), the event loop of the native host (`native_host.rs`, `posix.rs`, `net.rs`) and the wasm one (`host.rs`), the globals and methods (`natives/`), `main.rs` = `tl` |
| `src/raster/`, `src/color.rs` | Canvas in the native tl: `mod.rs` the canvas, `path.rs`, `cover.rs` (antialiasing), `paint.rs` (gradients, blends, filters), `font.rs`; CSS colors |
| `src/parser/` | The parsers of hotel and json, generated from `tools/parser/*.tlg` by `make parsers`, and their runtime `meta.rs`; `xml.rs`, written by hand, splits xml and html in tags and texts for `modules/html.tl` |
| `src/boot/` | `init.tlb` and `compiler.tlb`, the compiled `modules/init.tl` and `modules/compiler.tl` that `tl` boots (`make pregen`) |
| `modules/init.tl` | Boot script: defines the part of the std lib that is hotel (`try`, `min`, `max`, `toString`, `List.sum/mean/flatten/…`, `Map.each`, module resolution, `eval`; what calls a block per element, like `map` and `sort`, is in `src/natives/iterate.rs`) then runs the main script or the REPL |
| `modules/compiler.tl` | Compiler from parse tree to bytecode (written in hotel) |
| `modules/io.tl`, `json.tl`, `http.tl`, `html.tl`, `log.tl`, … | Std modules, auto-loaded on first reference by name (`io.File(...)` just works) |
| `modules/commandline.tl` | The interactive REPL: line editor, history (`~/.tlhistory`), tab completion, `/help` `/modules` `/doc` `/vars` `/quit` |
| `modules/latelink.tl` | Lets a function compiled on its own (live editor, REPL) see names defined after it, as in a file |
| `modules/completion.tl` | Names, members (`membersOf`) and docs (`tldoc.txt`) for completion, shared by the REPL and the live editor |
| `tools/parser/hotel.tlg` | **The grammar** (PEG, tlmeta). Source of truth for syntax; `tlmeta.tlg` there is the generator (`tlmeta.tl`), `rustabstract.tl` its Rust backend |
| `tools/` | What builds hotel: `tlcompiler`, `docindex.tl` (builds `modules/tldoc.txt`, installed next to the modules, from the doc comments; the REPL reads it for `/doc` and completion), `release.sh`; `tlmeta/` the parser generator that writes hotel (`tlmeta`, installed, makes `modules/sizzle.tl`), `editors/` vim and sublime syntax, `tree-sitter-hotel` (a grammar for highlighting in zed, neovim, helix) and the zed extension |
| `wasm/`, `web/` | The VM as a wasm module and its JavaScript host (`web/hotel.js`), the browser build of the editor and the website (`web/build.tl`, the pages in `web/site/`) |
| `test/spec/*.tl` | Behaviour specs, the best reference for how built-ins behave (`test/runspec.sh [name...]`) |
| `test/scripts/`, `test/noboot/` | More tests: scripts that assert (`net/` needs the network, not run by `make test`); `noboot` compares output against `.ref` files |
| `tests/https.rs`, `tests/tls/` | https through `tl` against a server in the test, with certificates made for it (`cargo test --test https`) |
| `test/fuzz/` | Random programs checked against Python (`gen.py`, `gen_values.py`, `gen_misc.py`), handwritten ones, bugs found and not fixed (`bugs/`); `ideas.md` says how to run them and what was tested. Not part of `make test` |
| `test/bench/` | Benchmarks |
| `modules/live/` | Live browser editor, started with `tl --editor [file]`: `server.tl` runs a script statement by statement in sandboxed Tasks and serves `index.html` (CodeMirror) showing each value, and the values inside functions and blocks (one of the first three or last three runs), and completes names, members and keys from the current values; `edits.js` formats, re-indents pastes and translates Python/JavaScript/Rust/Go to hotel (Cmd-K palette); see `modules/live/README.md` |

Not kept from the C VM: gtl and the native modules for audio and sdl.

Doc comments: `//.` in the Rust sources, above the native that implements it, `#.` in hotel, e.g.
`//. String.split(on): …` or `#. List.map([fn]): …`. `make` turns them into `modules/tldoc.txt` for
the REPL. How `tools/docindex.tl` names entries:
- In Rust sources each block of `//.` lines stands alone and names a method in full
  (`//. Bytes.size: …`); `//. object String: …` (above its table in `src/natives/tables.rs`)
  documents the object. A second entry on one function follows a line `//`.
- In hotel files `#. object File: …` sets the current object; following `name(args): text` lines
  become `File.name` (in a module file: `io.File.name`).
- `#. module: one line description` describes a module file (shown by `/modules`).
- In hotel files an *unindented* `#. name(...)` is a module-level function (`try`,
  `io.run`); indented ones are methods of the current object.
- `#. List.map(...)` with a dot is always taken literally.
- Lines starting with `[opt]` document options, `>` lines are examples.
- An internal native or helper (`_name`) has a plain comment (`//`, `#`), so it stays out of the index.
- A continuation line must not start with `word:` or `word(...):`, that starts a new entry.
- A type without its own doc for a method uses that of the type it shares it with (`FALLBACK_TYPES` in
  `modules/completion.tl`): document `filter` for List, not again for MutableList.

How to write them: the first line says what you get, in everyday words with the usual term where there
is one, so a beginner can look it up; the next lines settle what an expert asks (defaults, empty, what
throws, whether it changes the original). Cut every sentence that does neither: a few lines, one or two
examples. Say "a list", not `#List`; put parameters, code and exact types in backticks. Defaults go in
the signature, `[option]` lines only when the name is not enough. A function argument is `fn`, "a
function or block", written as it is called: `fn(element, index)`. `test/spec/docs.tl` fails for a public
name without a doc, a doc that is too long, and an example with `==` that is not true.

REPL introspection natives (`src/natives/maps.rs`, `objects.rs`, `classes.rs`): `_names_of(value)` returns a MutableMap
name → `"field"|"method"|"static"` without calling anything; `_type_name(value)`
returns `"String"`, `"List"`, a user class name, etc.; `_fields_of(obj)` returns a user
object's fields as `[[name, value], …]` in the order declared (not inner classes, an unset one
as undefined), without calling getters.
Tracing (`src/trace.rs`, for the live editor): the compiler puts an `OP_STMT` before each statement that
came from the source (not before what it adds itself; a constructor has one more before its seal).
A task with a trace (`t = _trace_new()`, `Task.new(trace=t)`, inherited by the tasks it starts)
records the runs of the code registered with `_code_trace(code, body, values, modes, errors, sites,
params, quiet, ends)` (per statement the point its value is recorded at; `_module_codes(module)` lists the code of
a module): a run starts at its first statement, then each `OP_STMT` records the value the statement
before it left. `_trace_runs(t)` gives them, `_trace_stop(t)` ends recording, `_trace_returned(t)`
tells a `return` from a module's main code. A run's 7th element numbers it among all runs as they
start (`_trace_seq()` gives the last). An error that unwinds a frame in a run is recorded in that run
(its 9th element: error point -> `[error, origin]`, see `Vm::trace_unwind`), so the live editor shows
errors where they were thrown, caught ones too. The run of a call is on its env (`env->run`) and in
`trace.frame(n).run`; `_trace_here()` gives the run and print site of the code calling the function
that calls it, `_values_of(x)` all values of a lazy `x` (`[1, 2]` for `return 1, 2`). Spec:
`test/spec/trace.tl`.
Breakpoints (one stopped task at a time): `_code_break(code, stmts)` marks statements (from 1) of a
traced code (one more than it has: its end), `_break_set(0)` arms them, `_break_set(1)` /
`_break_set(2, depth)` / `_break_set(3, depth)` step into / over / out, `_break_set()` disarms. Only
tasks of a `_trace_new(true)` stop, in front of the statement (`break_at`), at the end of a body
(`break_at_end`, after its last statement) or at a `return` (`break_at_return`); into and over stop
at an end or return only of code registered with `ends` (`_code_trace`'s last argument: functions).
`_break_wait()` waits for it, `_break_stopped()` gives `[task, run, body, statement, depth, kind,
values]` (kind null, `"end"` or `"return"`, values what it returns), `_break_stack()` its stack,
`_break_resume()` goes on. The live editor's
▸ gutter runs to a line with them (`breakStart` in `modules/live/server.tl`).
Focus in the live editor: `_trace_trap(path)` makes a task throw when a run starts (past its own
catch handlers, `_trace_trapped()` gives the run); `trace.frame(n)` also gives the frame's `fn` and
`args`; `_module_code_at(module, offset)` finds the code of a function by where it starts
(`compiler.load(...).module`), `_closure_with_code(fn, code)` runs it in the scope of fn, and
`_call_with_args(fn, args)` calls it with an `args` as a function got it; `Task.new(swap=[[code or fn,
to], ...])` makes the task (and the tasks it starts) run `to` instead when a function of that code is
called (new code in the function's scope, recursion too; undefined returns undefined, a String is
thrown), so a focused call runs with all the code as edited; `_constructor_args(args)` gives
the args of a constructor run with a new object as `this` (the one it built is sealed), so a focused
constructor runs again. A class body is traced as its constructor, its methods
and statics are bodies of the body around the class (the scope they are compiled in).
Undo journals (`src/journal.rs`): `j = _journal_new()`, `Task.new(journal=j)` (inherited by tasks it
starts), `_journal_undo(j)`; they record `var` slots, MutableLists, MutableSets and MutableMaps the first
time a task changes them, so the live editor can put values back before re-running a statement.
Tapes (`_tape_new`, `Task.new(tape=t)`) record outside effects so a re-run replays them:
`io.effect(key, -> work)` in `modules/io.tl` wraps file, dir, stream, socket, command and http
operations; `_tape_guard(t, true)` stops a task on the tape that is about to change something outside
(a new native or module function that does so calls `outside` / `_outside(what)` first); `time()`/`localtime()` use the tape, `random` keeps its state in the journal
(`_random_seed(n)` reseeds). `_journal_exempt(v)` keeps a mutable collection out of all journals.
`_journal_new(readonly=true)` records nothing: its tasks may only change values made after it, other
changes (var slots, mutable collections and fields, `io.effect`) throw; the live editor runs a
`toString` for a preview that way (`_journal_readonly()` tells a task it is in one).
`_mutable_version(v)` counts the changes of a MutableList, MutableMap or MutableSet; tracing keeps it
with each mutable value, so the live editor marks values that changed since (`~*[1, 2]`). `_same(a, b)`
is identity, `_is_user_object(v)` tells a value of a script's class.
`_journal_pause(j)` / `_journal_resume(j)` stop and restart the tasks of a journal (parked where
they would next run; one worker only), for the live editor stopping at an error.
Stacks: a `StackTrace` keeps the frames and their pc, and works out file/function/line when asked;
`trace.frame(n)` gives `{file, function, line, offset, locals, lazy}`, locals as they were when it
threw. `task.errorStack` is the stack of the last value a task threw, also for a plain value
(`throw "x"`), kept when it is thrown again in its handler or passed on by `task.value`; an
uncaught plain value prints that stack.

## Language cheat sheet

### Basics
```hotel
# line comment;   (# inline comment #);   ### multi-line comment ###
x = 42                       # immutable binding
var n = 0                    # mutable variable (closures can mutate it)
n += 1                       # op-assign: += -= *= /= //= %= **= <<= >>= etc.
m[k] += 1                    # also on an index (MutableMap, MutableList) and a mutable field `o.n += 1`;
                             # target and key are evaluated once, a missing slot counts as null
                             # (so a counter needs a default: `Map.mutable(default=0)`)
c += 1 if done               # a postfix if/unless makes the whole op-assign conditional (compiler)
f(n += 1)                    # op-assign is an expression: passes the new value (also `[n += 1]`)
var $total = 0               # `$` is just a legal name char; convention for mutables
a, b = f()                   # multiple return values: `return 1, 2`; a name that gets none is undefined
a, b = b, a                  # several values, all evaluated first; another number of them does not compile
[x, ..rest] = xs             # patterns take a value apart, see "Several values, spread and patterns"
x, var y, z = f()            # mix new immutable/mutable bindings
```
Indentation is significant (like Python); `;` separates statements on one line. A line that
starts with an operator continues the expression above only when indented deeper than its block
(`return x` then a line `-1` are two statements; `x = f(a)` then a deeper `+ b` is one).
The statements of a block line up: a line indented deeper than the one above is a parse error
("the line above opens no block (a ':' missing?)") unless that line opens a block (`:`, `->`), is
continued (an open bracket, an operator line) or the line is a comment; so is a dedent to a column
no block is at. A whole file or `"…".eval` may be indented, its first statement sets the column.
Inside `( )` this holds when the first statement starts a line; one on the line of the `(` leaves
the layout free (`v = (catch: e -> return 0` then `risky())` lined up under `catch`). The check is
`body`/`bodyst` in `tools/parser/hotel.tlg`, `linestart` is a built-in rule in `src/parser/meta.rs`.

### Values
```hotel
42  1_000_000  0xff  0b101  -1            # Number: Int, a bignum when needed
3.14  0.10  1.0                           # Decimal: exact, keeps its digits ("0.10"); 0.1 + 0.2 == 0.3
1.5f  1f  Float(x)                        # Float (a double): only when asked for; 1.5f is read as text
"text $name $(expr + 1)"                  # String; interpolation with $name / $(expr) ("$a$b": a then b,
                                          # a name ends at a `$`, write $($total)); any other `$` is
                                          # just a `$` ("costs $5"), `$$` is one `$`; `$true`, `$null`
                                          # are a compile error: write `$(x)` for anything but a name
'no $interpolation'                       # String without `$`: the same escapes, a `$` is a `$`
"abc"[1] == "a"  "a".code == 97  97.toChar   # no Char: a character is a String of one; code point
# """ starts a String of several lines (with `$`; ''' without): the lines up to the closing quotes,
# less the indentation of those; a line indented less is an error, nothing follows an opening """
t = """
    line one $name
      line two
    """                                   # "line one …\n  line two": no new line at either end
true false null undefined
[1, 2, 3]                                 # List (immutable)
[a=1, b=2]                                # Map (immutable, keeps the order added, keys by value)
[1="a", 2.5="b", "x y"=3]                 # Map keys: names, "strings", numbers; [=] is empty
{x=1, y=2}                                # Object (immutable value object; o.x)
{{ x, y }}                                # shorthand for {x=x, y=y}
[|1, 2, 3|]                               # Set (immutable, keeps the order added, by value); [||] is empty
List(1, 2)  Set(1, 2)  Map(a=1)           # constructors take elements, same as the literals
[1, 2].mutable  [|1|].mutable  [a=1].mutable  # mutable copies: MutableList, MutableSet, MutableMap
List.mutable(1, 2)  Set.mutable(1)  Map.mutable(default=0)  # new mutable ones
m.toList  m.toSet  m.toMap  xs.toSet  s.toList  # convert (back) to immutable
Bytes(0x48, "i", [1, 2])  "€".toBytes       # Bytes (immutable, by value): numbers 0 to 255, text as utf8
Bytes.mutable(1, 2)  b.mutable            # MutableBytes, by identity; String(b) reads bytes as utf8
Buffer.new  Regex("[0-9]+")               # misc; a Buffer is a stream: write at the end, read the front
```
- Set elements and Map keys compare by value (`1 == 1.0`, `[1, 2]` equals another `[1, 2]`);
  mutable values (MutableList/Set/Map, objects of a `mutable class`) are Set elements and Map
  keys by identity, as `==` compares them; a list holding one is still a value. MutableMap keys are in
  hash order (by address for mutable keys, so that order varies between runs).
- A method a mutable shares with its immutable kind does the same and gives the immutable kind:
  `filter sort reverse randomize slice union intersect difference map flatten` and the set
  operators never change the receiver (`xs.filter(..)` of a MutableList is a List, `sort` of a Set or
  MutableSet is a List, of a MutableMap a Map). Their in-place versions end in `InPlace`:
  MutableList `filterInPlace sortInPlace reverseInPlace randomizeInPlace`, MutableSet `filterInPlace
  sortInPlace unionInPlace intersectInPlace differenceInPlace`, MutableMap `filterInPlace`; they
  return the receiver. Methods only mutables have (`add addAll prepend set del remove insert splice
  pop clear`) change it in place.
- `add prepend insert addAll cat del union intersect difference` (and `InPlace`) take any number of
  values (`addAll cat union …` of collections), on every collection that has them: `[1].add(2, null)`
  is `[1, 2, null]`, `xs.insert(at, a, b)`; with none nothing changes. They return the collection, but
  `MutableMap.del` the values it removed.
- `xs[k] = v` and `xs[k] += v` need a mutable (MutableList, MutableMap, an object with a `set`): on
  a List, Map or value object they throw ("cannot set an element of [1, 2]: a List cannot change");
  `xs.set(k, v)` on a List gives a new list. The compiler wraps the target in `_settable(x)`.
- **Indexing is 1-based.** `list[1]` is the first, `list[-1]` the last.
- **Slices are inclusive**: `"hello"[2:4] == "ell"`, `xs[2:]`, `xs[:-2]` (drop last).
- Out-of-range index returns `undefined` (not an error).
- `undefined` is "no value possible here": an index past the end, a key a Map or MutableMap does
  not have, `get` without a default, `[].max`, an argument a call did not give: a parameter
  (`f = a, b ->` called as `f(1)`, also a class's `class C(i)` as `C()`) or one read through `args`
  (`args["x"]`, `args[n]`); its error says "missing argument 'b'". An optional parameter says so
  with a default, `b(=null) ->`; read an option with `args.get("x", null)`. `null` is "no value
  now": `var x`, a slot a MutableList grew past, a guard with no branch taken. null is a value:
  falsy, it compares with `==`, `and`/`or`/`not` take it, a String joins it
  (`"a" + null == "anull"`); with Bytes `+` skips it (`Bytes(1) + null`); any other operator throws (`null + 1`, `null + [1]`, `sqrt(null)`), and
  so does `<` (`null < 1`, `1 < "a"`: values that do not compare).
- undefined is no value at all. A function may keep it in its locals (a block may store it in a var
  of its function, while that function runs) and return it; operators pass it on (`m[k] + 1` is
  undefined, the left one when both are), `and` passes it on, `or` gives its other side
  (`m[k] or 0`), `==` holds for any two, a String joins it, and a condition takes it as false (`if
  m[k]:`, `else if`, guards, `while`, `unless`, `not`, `xor`, the predicate of `filter any all count
  find`). Everything else throws an UndefinedError whose `origin` is a StackTrace of where the
  undefined came from (printed as "undefined from:"): `<` and the other comparisons, `assert`,
  passing it to a function, a method call on it, storing it in a collection or object. Test with `isUndefined(x)`, `x == undefined`, `m.has(k)`, `m.get(k, null)`.
  A function takes it when the argument is lazy (`&x`), has undefined as default
  (`x(=undefined)`), or is one it only has in `args` (more than it declares, like `print`); natives by their `undef` mask (`allow_undefineds` in `src/natives/core.rs`: operators,
  `print`, `repr`, `isX`, ...). How it works: an undefined records a step (frame, pc) where it is
  made and in each frame it is returned to (`Undef::step` in `src/undefined.rs`, hooks in `Vm::exec`),
  and works out its origin only when an error needs it (`Vm::undefined_origin`). It also knows why there is no
  value, which errors add: `cannot compare undefined < 3 (undefined: no index 0, a list starts at 1)`. That is
  a `Cause`, what was asked for and not found, made words only when shown; a native that finds nothing gives
  one (`Value::no_index`, `no_key`, `no_element`). `_undefined_cause(x)` gives the text and the StackTrace, null
  for an undefined made on purpose. Spec: `test/spec/null.tl`.

### Operators
`+ - * / // /. % ** << >> >>> & | ^ ~` · `== != < <= > >=` · `and or xor not` · `isa`

- `7 / 2 == 3.5`, `7 // 2 == 3` (integer div), `/.` float div (a Float), `**` power.
- Numbers are exact (Int, bignum, Decimal); a Float on either side makes the result a Float.
  A Decimal's digits after the point are its precision. A result keeps the digits of its most
  precise operand, is exact up to `Decimal.precision` (6 by default) digits, and is rounded half
  away from zero beyond that: `1 / 3 == 0.333333`, `2.50 * 2` is `5.00`, `0.1 * 0.1 == 0.01`.
  `Decimal.precision(2): 10.00 / 3` is `3.33`; `x.round(2)`, `Decimal(x, 2)` round to 2 digits.
  `Decimal.rounding("even"): …` changes how all of these round: `"half"` (away from zero, the
  default), `"even"`, `"floor"`, `"ceil"`, `"trunc"`; `x.round(2, rounding="even")` for one call.
  Like the precision it belongs to the task (a block puts it back, new tasks inherit it).
  `sqrt`, `sin`, `**` with a fraction give a Decimal at that precision too (a Float for a Float).
- `/` and `//` give a second result: `q, r = 10.00 / 3` the leftover `a - q * b`, `q, m = 7 // 2`
  the modulo. Only `q, r = ...` (or a tail result) sees it; as an argument or element it is `q`.
- `%` and `//` are floored, as in Python, for all numbers alike: the remainder has
  the sign of the divisor, `-1 % 5 == 4`, `-7 // 2 == -4`, and `a == (a // b) * b + a % b`.
- `/ 0`, `// 0`, `% 0` throw (also by `0.0`); a Float division by `0` gives infinity.
- `"a" + "b"` concatenates; a String and anything else gives the other as `toString` writes it
  (`"n is " + 3 == "n is 3"`, like `"n is $n"`; null and undefined too); `"ab" * 3` throws: use `"ab".times(3)`.
- Comparisons chain: `1 < x <= 10` is `1 < x and x <= 10` with x evaluated once, left to right, stopping at
  the first that fails (`chained` in `modules/compiler.tl`; `( )` make it no chain). A chain goes one way,
  with `<` `<=` `==` or `>` `>=` `==`; others (`a < b > c`, `!=`, `a == b == true`) are a compile error.
  `isa` is not part of one.
- `and` binds tighter than `or`, as in most languages: `a or b and c` is `a or (b and c)`
  (`true or false and false` is `true`); `xor` sits between them, gives `true` or `false`
  and, unlike `and` and `or`, always evaluates both sides.
- `o?name` — safe call: `null`/missing instead of throwing.
- `compare(a, b)` gives -1/0/1 total ordering.

### Functions and calls
```hotel
add = a, b -> a + b               # one-line function
sq = (x -> x * x)                 # parenthesise when inside expressions
f = x, y ->                       # multi-line body: indent
                                  # (a one-line `f = x -> a; b` swallows `; b` into the body)
    z = x + y
    z * 2                         # last expression is the return value
f(1, 2);  f 1, 2                  # parens optional for a simple statement call
assert solve ex == 2              # a call without parens inside one takes its argument up to a
if valid a and valid b: …         # comparison, `and`, `or` or `xor`: assert(solve(ex) == 2); the
print g x, y                      # first call takes all (print x == 3); without those, the rest: g(x, y)
f(y=2, 1)                         # named arguments, any order; built-ins take them too, by the names in their
                                  # docs, and throw for others; a hotel function has those in `args`
lazy = &cond -> cond()            # lazy arg: passed as a thunk
d = (x(=10) -> x)                 # default value (no space before `(`); `x(@Number)` annotates a type;
                                  # a parameter without one that a call does not give is undefined:
                                  # write `x(=null)` for an optional one
                                  # a literal default is that value; any other is evaluated when the
                                  # argument is missing (or undefined): `(x, y(=x * 2) -> ...)`
f = a, ..rest -> rest.size        # `..rest`, last: the list of the other positional arguments
f(..xs, 1);  f(..[y=2, x=1])      # spread a list or set; a Map or object gives named arguments
g = -> f(..args)                  # passes on all arguments, names and block included
args, args[2:], args["name"]      # inside any function: all args, rest, named
args.block(1)                     # calls the block (also without parens), throws "f expects a block"
                                  # if there is none; `args["block"]` is the block itself (undefined
                                  # if none), `args.has("block")` tells if there is one
obj.method                        # NO parens needed: this *calls* method (also a function stored
                                  # in a field: read it with Object.get(obj, "fn"))
obj.method(1)
```
**Blocks** — a trailing `:` passes a block (`args.block` calls it, `args["block"]` is the block):
```hotel
[1,2,3].each: x -> print x
xs.map(x -> x * 2)                # or pass a function
10.times: print "hi"
1.to(5): i -> print i
solve lines.map: l -> f(l)        # the block goes to the OUTER call (solve), like `if xs.isEmpty: …`
solve(lines.map: l -> f(l))       # inside ( ) a block after the last argument is that argument's
solve(lines.map: l ->             # (after an operator, the call right before the `:`); it may
    { l.a }: 1                    # span lines and ends where the arguments end: `)` on its own
    {     }: 2                    # line or after the last line
)
```
A function in `( )` is an argument like any other (`f(x -> x + 1)` gives f the function); only
a `:` passes a block. Built-ins that take a block take a function argument too, and call a hotel
function like a block, `fn(e, at)` (`xs.map(x, i -> x * i)`); a native one (`Number`, `print`)
only gets the element. `find(fn)` takes a function as the predicate (`indexOf` finds one).
`return` takes guards or an `if` with a block like an assignment does (`return { x > 0 }: "pos"`
with `{ }: "neg"` lined up below); `return if done` without a block is a postfix if.
`return` inside a block returns from the *enclosing function* (non-local return), or from the
enclosing `( )` scope: `v = (return 1 if x; 2)` is 1 or 2, while `if x: return 1` in a
function body returns.
`continue`/`break` work inside `each:`, `loop:`, `while` blocks.
`goto f(x)` is a tail call (no stack growth).

### Several values, spread and patterns
```hotel
a, b = 1, 2                       # `a, b = [1, 2]` is a compile error, a list is one value: `= ..[1, 2]`
a, ..rest = ..xs                  # `..xs` gives its elements as values, not strict: too few leaves names
..init, last = f()                # undefined, too many are dropped; `..name` (once) takes the others
[..xs, 4]  [|..a, ..b|]           # spread in a List, Set; `return ..xs` returns the elements
["k"=1, ..m]  [=, ..m]  {..o, x=5}  # in a Map (one with only spreads starts with `=,`), object: last wins
[x, [y, z]] = v                   # patterns are strict: exactly as many elements, else it throws
[x, ..] = v;  [x, ..more] = v     # `..` allows more
{{name, age}} = p;  {name=n} = p  # members of an object, read as `p.name`
["host"=h, port=p] = m            # keys of a Map; one it does not have throws
xs[1], o.f, var n = 1, 2, 3       # targets: names, `var`, elements, fields, patterns
pairs.each: [k, v] -> ...         # patterns as parameters of functions and blocks (names only); not of a
f = [a, b], {{x}}, c(=1) -> ...   # class, there `[a, b] = v` in the body declares fields
{{name, port(=80)}} = p           # a default makes a part optional: a name or a nested pattern
[x, y(=x), ..r] = v               # (`{pos=[x, y](=[0, 0])}`), for what is missing, not for null; in a list
a, b(=2) = f()                    # the last ones; evaluated when needed, it sees the names before it
```
Spreading null, a number or a String throws; a mutable value another task is in a call on is waited for. An assignment of several values has no value and takes no
postfix `if`. How it works: ordinary calls and assignments compile as before; with a `..` or a pattern the
compiler calls the natives in `src/natives/spread.rs` (`_call_spread`, `_send_spread`, `_object_spread`,
`_map_spread`, `_values`, `_args_rest`, and `_unpack`, which gets the pattern as data and gives all its
leaves in order as several values; a part with a default comes as undefined when it is missing, the compiler
fills those in, see `lexers["multiassign"]`). Spec: `test/spec/patterns.tl`.

### Control flow
```hotel
if x > 3: print "big"
else if x > 1: print "medium"     # `else if` chains, also as a value: `v = if c: 1` then `else: 2`
                                  # on the next line (`if c: 1 else: 2` on one line does not parse)
else: print "small"               # an `else` belongs to the `if` of its own column
print "big" if x > 3              # postfix if / unless
loop:                             # infinite loop, exit with break or return
    if done: break
while n < 10:
    n += 1
while (line = next()): print line # `if line = next():` is a parse error ("did you mean `==`?"): in ( ) an
                                  # assignment is a value, but only of a var or a var field; a new name there
                                  # (`x = (y = 3)`) is a compile error (`checkBinding` in the compiler)

# guards: the idiomatic multi-way conditional, also usable as an expression
kind = { x == 1 }: "one"
       { x == 2 }: "two"
       {        }: "many"         # `{}` is the else
```
Guards also work inside parentheses or a list (`[{ x == 1 }: "one"]`), but not directly as a
call argument. With no `{}` branch and nothing true their value is `null`.
Elsewhere the `{ }:` lines must line up; in parentheses holding only guards they need not
(`xs + ({ c }: a` then `{ }: b)` on the next line at any column).
`if`, `and`, `or` and `while` are ordinary functions taking lazy arguments and blocks, but native
(`lazy(vm, "if", ...)` in `src/natives/core.rs`). As long as the global is that native, the interpreter
does them in place and makes no function for their blocks; `return`, `break` and `continue` drop the
frames in between. They still count against a `Task.new(limit)` quota: an `if` 2 calls (itself and its
block), guards about 2. Such a count is no contract: a quota has to stop any program, at the same call
each time; `test/noboot/taskquota.ref` has a few exact ones. Their hotel versions are in
`test/scripts/controlflow-hotel.tl`; `./tl test/bench/controlflow.tl` benchmarks them against the natives.

### Errors
```hotel
throw "message";  Error("msg").throw
catch: e -> print "failed: $e"    # handler for the REST of the current scope
v = (catch: e -> return 0         # 0 if risky() throws, and the function goes on; the handler
     risky())                     # needs its own line: in `catch: e -> return 0; risky()`
                                  # risky() is part of the handler, and v is null
v = try(risky(), "fallback")      # value or fallback on error
assert x > 0, "message"
```
`assert condition, *message` checks only its first argument; the rest is the message, joined with spaces as
`print` does and evaluated only when it fails, so `assert ok, res` may give a null. The error shows the
values itself (`Assertion Failed: status == 1`, below it `0 == 1`), so use the message for why the assert
is there. A later argument that is a condition (`assert a, b == 1`), or a text as the first, is a compile
error: use `and`. The compiler does this (`assertCall` in `modules/compiler.tl`, `_assert` and `_check…`
in `src/natives/core.rs`); each side is evaluated once.
`assert` throws when given a block (`assert f(2): ... == y` gives the block to assert, not f: write
`assert(f(2): ...) == y`). `assert(x)` alone checks x; with more after it, it is a call like any
other: `assert(x).abs == 2` checks x and calls `.abs` on its result, `assert (x) == 2` only checks x.

### Objects and classes
```hotel
p = {x=1, y=2};  p.x                   # value object
Object.keys(p)  Object.set(p, {x=5})   # helpers; objects are immutable

class Point(x, y):                     # its arguments are fields
    len = -> (x ** 2 + y ** 2) ** 0.5  # a method; inside the class `x` is `this.x`
    static square = n -> Point(n, n)   # Point.square(2); a static value is evaluated at
p = Point(3, 4);  p.len;  p isa Point  # definition, before Point is bound
class Rule(local line):                # the body is the constructor; `local`: not a field
    local parts = line.split(": ")     # a local of the constructor
    name = parts[1]                    # a name assigned at its top is a field
    rest = { parts.size > 1 }: parts[2]   # a field set conditionally is an expression
           {                }: null
mutable class Counter(var count(=0)):  # mutable class: identity equality, locked, may have var fields
    var steps = 0                      # also at the top of the body; `local var n = 0` is a local
    inc = -> count += 1                # `count = v` / `count += 1` / `this.count = v` set a var field
class Point3(local x, local y, z):
    extend Point(x, y)                 # runs Point's constructor here (once, also in a diamond)
    len = -> (super.len ** 2 + z ** 2) ** 0.5
class Empty(a)                         # no body: no colon
Anon = { x -> ... }                    # the same as an expression (`mutable { x -> ... }` for mutable)
```
- **Declarations**: at the top of a class body `name = <function>` is a method, `class Name` /
  `name = <class>` an inner class, `x = v` a field, `var x = v` a var field, `local x = v` and
  `local var x = v` locals of the constructor (also `a, local b, var c = f()`); every other
  statement is constructor code, and names assigned in its blocks (`if c: x = 1`) are locals of those
  blocks. A name declared twice is a compile error ("'x' on line 3 is already declared in class D;
  use 'local x' ..."). `local x = x.trim` with an argument `local x` then a field `x = x.trim` works.
  `local` is only a keyword before a name (`local = 1` is an ordinary name); outside a class
  `local x = v` is a plain local. `local`/`var` arguments are for classes only; lazy `&x` arguments
  are not fields.
- **Value vs mutable**: a plain `class` is a value class: `==` compares class and fields, it hashes,
  it can be a Set element or Map key by value, and it cannot declare `var` fields (`local var` in
  its constructor is still allowed). A `mutable class` (or `mutable { ... }`) compares by identity
  (`isMutableObject(o)`), locks calls to one task at a time, and may declare `var` fields (or none
  at all, e.g. `mutable class Fork(id):`). `mutable` is only a keyword before `class` or `{ ... -> }`.
  A `mutable class` cannot extend a value class with fields, and a plain `class` cannot extend a
  `mutable class`.
- **Write-once construction**: a field is set by its declaration only, once ("Point.x is already
  set" when two base classes declare the same field). The object is *sealed* as soon as all its
  non-var fields are set, after which the constructor may give `this` away; when the constructor
  ends (also by `return`), unset fields become null and the object is the result. Reading a field
  that is not set yet throws ("Point.y is not set yet"), so does hashing such an object (putting it
  in a Set). Only var fields can be set (`o.x = 1`, `this.x = 1`, also in the constructor): "cannot
  set Point.x, it is not a var field".
- **Implicit this (Newspeak)**: a name resolves to a local or argument, then a member of the class
  (field, method, inner class: a late-bound send, `len` is `this.len`, so overrides work), then the
  scopes around it (outer classes' members included), then members of base classes the compiler can
  see (defined in the same file), then a global. Members of a base from another module need
  `this.x`. Bare `len` calls it, like `o.len`. In a method, assigning a name that is an immutable
  field makes a local (`name = name.trim`). In the constructor itself an argument is the argument;
  in functions inside it, a field argument is the field.
- **Inner classes**: `class Cell(i): ...` in a class body is made by each object's constructor
  (a hidden field, not part of `==` or printing); its methods see the outer object's members
  (`right = -> Cell(i + 1)`, `wide = -> w` for the outer field w); `grid.Cell(1)` makes one.
- **Printing**: `toString`, `print` and `"$p"` show `Point(x=3, y=4)` and `*Counter(count=2)`
  (`*`: `mutable class`), `repr` `<Point@0x..>` / `<*Counter@0x..>`, the class `<Class@0x.. *Counter>`.

### Concurrency
```hotel
t = !slowCompute()        # run in a new task, returns a Task
t.value                   # wait for its result
ts = List.fill(10): !work()   # ten tasks
Task.waitAll(ts)          # wait for all: a List of their values (also Task.waitAll(!a(), !b()))
bg = !( ...block... )     # background block
                          # an error nobody can ask for any more (no reference to the task) is printed
Task.yield
Task.sleep(0.5)           # pause this task, in seconds, while others go on
t = Task.new(100_000, depth=1000)   # sandbox: throws Error "Out of quota" after 100k calls,
t.run: loop: 1 + 1                  # "Out of recursion" past 1000 nested calls
Task.new(time=0.5)                  # "Out of time" after running 0.5 s (waiting does not count)
Task.new(f)                         # starts f at once, as Task.new.run(f); also Task.new(1000, f) and a block
                                    # (an option it does not know or a wrong value throws)
t.abort                             # stop it from another task
Task.current.background(true)       # the program does not wait for this task, also not while it reads; what it writes
                                    # is still written, and it goes on while the script itself waits for it
```
Default recursion depth is 1,000,000 calls per task (~400MB of frames); `!` and
`Task.new` inherit the current task's depth, `depth=0` is unlimited. Hotel code never runs on the host stack (its frames are in
`Vm::stack`, `src/vm.rs`), so deep recursion does not crash.

A task that threw while nobody waited for it is in `HostState.failed`; once only that list and stack traces
(`Task.stacks`) refer to it, the io loop prints its error (`find_lost` in `src/host.rs`, `_taskFailed` in
`modules/init.tl`), at the end of the program also of those still held; `tl` then exits with 1. Not for tasks that were aborted
or have a journal, tape, trace or scheduler (the live editor, `explore`).

A mutable value works as if one lock is around it, like an actor: a call on it (a method of a
`mutable class`, a native of a MutableList, ...) is a message that runs to completion,
also when it yields, waits or is preempted, before another task's call on it starts; that task is
queued on the lock (a hotel-level lock: it queues tasks, the worker goes on). The task holding the
lock calls the value freely; tasks waiting for each other's locks get a DeadlockError.
It names the circle, numbered from the task started first: `deadlock: task 1 waits for *Fork(n=2),
held by task 2; task 2 waits for the result of task 1`; its `cycle` has `{name, text, task, waitsFor,
stack, threw}` for each (one task threw it, the others go on once it lets go of its locks), and the
live editor shows the summary with a line per task, where it waits (`deadlockOf` in
`modules/live/server.tl`). Built by `Vm::deadlock_error`.
The text of a value (`print`, `"$x"`, `toString`) waits too, unless the task has `_peek_locks(true)`.
A field read waits too, and gives the field as it is once the lock is free (`resolve_again` in
`src/task.rs`: the member is looked up again after the wait); `_locked_by_other(v)` tells, without
waiting, that another task holds v (the live editor shows it as `🔒<MutableList>`).
`_with_lock(a, b): ...` holds several locks for several steps (`Lock` in
`src/task.rs`). Spec: `test/spec/lock.tl`.
A lock is one word: null, or the `LockOwner` of the task holding it, with the tasks waiting in
line behind it (the last one's `next` is a marker naming the lock, so joining
and letting go change the same word). A task has a `LockOwner` per lock it holds or waits for: two in
the task, more boxed in a list that only grows. Unit tests: `cargo test lock_tests`.
An op-assign is one message too: its value is evaluated first, then the target is read, combined and
written with no other task's write in between. `o.f op= v` and `x[k] op= v` hold the lock of o or x
(`_with_lock`; the native `_setindexop` in `src/natives/core.rs` does a MutableList or MutableMap whose lock
is free, anything else goes to `_setindexop_locked` in `modules/init.tl`); `x op= v` on a var is `_opassign(env, at, op, v)`, the env from `OP_VENV` /
`OP_EVENV` (an Int op is done inline). The vars closures share make an env an actor too
(`Env.lock`): an operator of hotel code runs holding the lock of the env, and a store to a var
of it waits while another task holds it (`_envstore`, `EnvFrame` in `src/natives/core.rs`).
Several steps on a var (`$n = $n + 1`, or reading it, yielding, writing it) are not one message.

### Modules
Referencing an unknown global name `foo` loads module `foo` from the module path.
A module file's last expression is its export, usually `{{ parse, toString }}`.
`modules/init.tl` exports the same way, to the global scope: `_exports = {{ try, min, ... }}` in its middle.
A new global goes in there; keep them few, all other names in the file are only for the file.

| Module | Exports |
|---|---|
| `io` | `File`, `Dir`, `Path`, `Socket`, `stdin/stdout/stderr`, `shell`, `run`, `getenv`, `chdir`, `mkdir` |
| `json` | `parse`, `toString`, `toBuffer`, `toBytes` |
| `http` | `get`, `post`, `send`, `listen`, `Server`, `WebSocket`; `trust=` (the text of a certificate) for an https server with one of its own |
| `html` | `parse`, `escape`, `unescape` |
| `log` | `log.info(...)`, `log.error(...)`, levels |
| others | `dom`, `sizzle` (CSS selectors), `Persist`, `ssl`, `email`, `couchdb`, `repl` |

### Built-ins worth knowing
- Output: `print a, b` (space separated, `sep=`, `begin=`, `end=`). `print`, `"$x"` and `join`
  write a value as `toString(x)` gives it: hotel code for collections (`[1, "a"]`, `[a=1]`, `[|1|]`),
  `{x=1, y=2}` for a value object (fields by name), `Point(x=1, y=2)` for an object of a class, or
  what a `toString` method of its own returns. Strings, numbers, booleans and null are written
  natively (`string_text` in `src/natives/core.rs`, `print_` in `boot.rs`), anything else via hotel's `toString`.
  `repr(x)` gives the VM's own text (`<Point@0x..>`).
  A Float is plain on its own (`print 1.5f` writes `1.5`) and code where values are written as code:
  in collections, `repr`, error messages and the live editor (`[1.5f, 2f]`, `Float("1e+20")` when
  it has no literal); `float_code` in `src/number.rs`.
- Type checks: `isNumber isString isList isSet isMap isObject isFunction isDefined isUndefined`,
  `isMutableList isMutableSet isMutableMap`.
- `Number("42")` parses (returns `null` on failure), `Number("0.10")` is a Decimal. `String(x)`,
  `repr(x)`, `toString(x)`. `Float(x)` and `Decimal(x, digits?)` convert; `isDecimal`, `isFloat`,
  `isInt`; `x.precision` gives a Decimal's digits; `round(digits)`, `floor`, `ceil`, `trunc`, `abs`.
- `gcd(a, b, ...)` and `lcm(a, b, ...)` on whole numbers of any size, never negative (`gcd() == 0`,
  `lcm() == 1`); `xs.reduce(1): a, b -> lcm(a, b)` for a list.
- Lists: `size each map filter reduce(initial=…) find indexOf any all count isEmpty sum min max mean median sort sort((a,b -> a > b)) join flatten random randomize slice`. `xs.reduce(0): acc, x -> acc + x` (or `initial=0`).
  `List.fill(3, 0)`, `List.fill(n): i -> f(i)` (a block runs for each index from 1, a mutable value
  throws: it would be shared), `1.to(5) == [1, 2, 3, 4, 5]` (with a block it loops instead).
  `any all count` take a predicate (`block(e, at)`), without one they test truthiness; empty
  collections are truthy, so use `isEmpty`. `find(x)` gives `position, element`, `indexOf(x)` the position.
- Set/MutableSet: `has union intersect difference subsetOf disjoint` plus the list methods; MutableSet
  `add del clear` return the set. Operators `a | b`, `a & b`, `a - b` on two sets (Set or MutableSet)
  give union, intersection, difference as a new Set (`var s = Set.mutable(..); s -= x` makes s a Set).
- Map/MutableMap: `keys` (a Set) `values each map filter find reduce min max sort any all count
  isEmpty toList has get set del`, and Map `first last`. Blocks get `(key, value, at)`; `find`,
  `first`, `last`, `min`, `max` give `key, value` (`k, v = counts.max`); `min`/`max`/`sort`
  compare values; `sort` gives a Map, `toList` `[key, value]` lists.
- `get(key, default)` on Map, MutableMap, List and MutableList returns `default` for a missing key/index.
- `Map.mutable(default=0)`: missing keys read as `0` (not stored, so a read never changes the map;
  a mutable default throws, it would be shared). `Map.mutable: List.mutable`: missing keys call the
  block with the key and store the result, also on a read (`groups[k].add(x)`, memoizing);
  `m.get(k, fallback)` and `m.has(k)` never store.
- WeakMap and WeakValueMap (`src/natives/weakmap.rs`, both `.new`): an entry goes at once when nothing
  else holds its key (WeakMap), or its value (WeakValueMap); one in a cycle when the cycle collector finds
  it. `get set has del clear size`, `toMap` for all entries.
  - WeakMap is for extra data about an object. Keys compare by identity: what is mutable, functions,
    classes, tasks; a key that compares by value (a String, List, value object) throws. For the collector
    the key holds its value, so data that refers to its key does not keep it.
  - WeakValueMap is for a cache that gives everyone the same object for a key. Keys are kept, and compare by
    value; a string, number, boolean or null as value throws.
  - The weak side has the `WEAK` bit in its header (`src/heap.rs`). A journal or trace holds what it
    recorded, so in the live editor entries can stay longer.
- MutableList: `add` (returns the list, and the index as second result), `addAll`, `remove(at)`,
  `toList`, `clear`, `cat`.
- Strings: `size split(on, trim=true, keepempty=false) find replace upper lower trim startsWith endsWith reverse each map times`; `"x".eval` evaluates code.
  Text is utf8 and a character is a code point (`"e\u{301}".size == 2`, no normalization): `size`
  counts characters, `byteSize` bytes, `toBytes` gives them as Bytes (`bytes` too). `s[i]`, `each` and `map` give
  characters as Strings of one character (the same String each time for ascii); `s.code(i)` (first
  without i) gives a code point, `n.toChar` and `[104, 0x20AC].toChar` the reverse, throwing for a
  number that is no code point (a surrogate, past 0x10FFFF). `"\u{1F600}"` and `"€"` escape one.
  A position in ascii text is its byte; in a String of 256 bytes or more past ascii, the first lookup
  makes an index of where every 64th character starts (`Str::index` in `src/value.rs`), so `find`, slices and `s[i]` cost at most 64 steps there, in any order.
  Bytes become a String (`String(bytes)`, `readString`) with each invalid utf8 part as U+FFFD; a Buffer
  leaves a character cut short at its end for the next read. A String may hold a zero byte. `upper`
  and `lower` map all of unicode (one character to one: `"ß".upper == "ß"`), `trim` takes unicode
  spaces too. `"…"` and `'…'` end on their line (a parse error otherwise); for more use `"""`/`'''`.
- Bytes and MutableBytes: a byte is a whole number from 0 to 255, anything else throws (mask with
  `n & 0xFF` to keep the low 8 bits). `b[i]` is a number, `b[2:3]` Bytes; `find startsWith endsWith`
  take a byte, String or Bytes; `toList toHex reverse map each reduce any all count`. `Bytes(...)` takes any number of values, lists
  nested too (a MutableList inside itself throws); `[104, "i"].toBytes`. `+` with Bytes or MutableBytes
  on either side gives Bytes: `b + "é"`, `"n: " + b`, `b + 10` (one byte), `b + [1, 2]`; it is
  `Bytes(a, b)`, but undefined is passed on. `"$b"` stays text. Wherever bytes are taken (Bytes,
  MutableBytes, `+`, Buffer, streams, hashes; all `write_object` in `src/natives/buffers.rs`) a null
  adds nothing, a Buffer is read empty, and what has no bytes throws.
  A Bytes never equals a String (`Bytes("a") != "a"`); `toString` writes code, `Bytes(0x01, "text")`,
  printable runs as text. MutableBytes `b[i] = byte` (past the end grows with zeros), `add insert
  remove splice pop clear reverseInPlace`, `toBytes`; File `read` and Buffer `read` give Bytes.
- Images (`src/natives/image.rs`): `Image.new(w, h)`, `img.set(x, y, color)`,
  `Image.fromData(buffer, w, h, format="rgba")`, `Image.fromGrid(lines, ["#"="black"])`,
  `img.writePNG(file)`; a Canvas draws one. Coordinates start at 0. Colors: `r, g, b, a` from 0 to 1,
  `[r, g, b]`, `"#f80"`, `"tomato"`.
- `Canvas` (`src/natives/canvas.rs`): the browser's canvas 2D API in
  hotel, drawing on a real canvas there and with `src/raster` in the native tl: `c = Canvas.new(300, 150)`, `c.fillStyle = "red"`, `c.fillRect(0, 0,
  10, 10)` (returns `c`), `c.beginPath`, `c.measureText("hi").width`, `Path2D`, gradients, patterns, an
  `Image` as ImageData. A canvas keeps its first 1000 commands so the live editor's re-runs skip what
  was drawn before and redraw from where a run differs (`_canvas_settle` after a run); past that it
  just draws. `test/runspec.sh canvas` tests it with a recording host (`HOTEL_TEST_CANVAS=1`).
  Save one with `c.getImageData(0, 0, w, h).writePNG(file)`. `src/raster` (tiny-skia for paths,
  ttf-parser for the system's fonts) aims at the pixels Chrome gives: `./tl test/canvas/run.tl
  [scene...]` compares `test/canvas/scenes.tl` with a browser's pictures in `test/canvas/ref`, `./tl
  test/canvas/serve.tl` (after `make web`) shows both side by side and makes new ones. Not there: text
  shaping (ligatures, right to left), color emoji, fonts without outlines ttf-parser reads (San
  Francisco), lab and oklch colors.
- `crypto` (`src/natives/crypto.rs`, the RustCrypto crates, the same in wasm):
  `crypto.sha256(x)` gives Bytes (`.toHex`), also `md5 sha1 sha224 sha384 sha512` and
  `crypto.hash(name, x)`; they take any number of values, hashed as `Bytes(a, b, ...)` (a null adds
  nothing, a Buffer is read), but an hmac key cannot be null.
  `h = crypto.Hash("sha256")`, `h.add(x)` (returns h, journaled), `h.addAll(stream)` (its readInto
  to the end), `h.digest` (h goes on after), `crypto.hmac(name, key, x)`, `crypto.Hmac(name, key)`,
  `crypto.randomBytes(n)` (an effect on the tape), `crypto.equal(a, b)` (constant time).
  `openssl.md5`/`openssl.sha1` too. `test/runspec.sh crypto` tests it.
- `Regex` works on characters, not bytes; a group that had no part in the match is null.
- `Regex` is **POSIX ERE** — no `\d`/`\w`; use `[0-9]`, `[a-z]`. `Regex("([0-9]+)").match(s)[1]`, `.find(s)`.
  A regex prints as `<Regex(2) "([a-z]+) (.+)">` (`r.size` groups, `r.pattern`), a match as
  `<Match(2) ["x", "hello"]>` (the main match when there are no groups); `toString(width)` on either
  cuts the pattern or what matched to fit, never below 10 characters (the live editor uses it).

### Typical AoC script
```hotel
lines = io.File("input.txt").readString.split("\n", keepempty=false)
counts = Map.mutable(default=0)
lines.each: l -> counts[l] += 1
counts.map(k, v -> [v, k]).sort[-3:].map(e -> e[1]).sum   # printed as the answer
```

Error messages write values with `preview(v)` (`src/preview.rs`): short hotel code, `[1, 2]`,
`"text"`, `Point(x=1, y=2)`, cut at about 40 characters, never an address; a name or member that is
not there gets a close one from `suggest_member` and `Vm::suggest_name` ("did you mean").
Operators that do not apply say `'*' is not an operator for: "ab" and 3`.

## The interpreter

What keeps it fast, and what a change has to respect:
- **Decoded code** (`src/decode.rs`): the bytes of a function are decoded the first time it runs, to
  `Instr`s; a frame's `pc` is an index in those, not in the bytes. Common patterns (an operator on two
  locals, `xs[i]`, `x op= v`, `if`) become one op, which leaves its work to the ordinary ops when a value
  is not of the usual kind, a name is not the native it expects, or there is a trace or handler.
- **`Vm::exec`** runs hotel calls, returns and loop rounds itself, without going to the scheduler. Its fast ways
  (`enters`, `quick_return`, `quick_jump`, `again`, `round`, `resume_native` in `src/vm.rs`) must agree with
  `invoke` about locks, depth, quota and journals. Each hotel call and loop round ticks, or a program could not
  be stopped.
  A branch more in its match can cost all scripts 4% (how it compiles changes), also one that never runs: put
  a new fast way in a function that is not inline, on a branch that is there (`Op::Whole`, `quick_whole`: `x[i] = v`
  and `x.add(v)` of a MutableList), and compare with `ab.mjs`.
- **Reuse**: frames, their Env and Args go back to a pool when nothing else holds them, else they are left to
  whoever captured them. Whatever is reused must be cleared of the last call (its data, names, target, method).
- **Blocks without a function**: `Args.fn_` of a block of an `if` or guard is its Code; the function is made
  when something asks for it (`Env::function`).
- **Leaf natives** (`mark_leafs` in `src/natives/mod.rs`) are called without a frame. Only mark one that ends
  at once, does not look at the stack, and throws or makes a call before it changed anything.
- **Natives that call back** (`src/natives/iterate.rs`) are a `NativeFrame`, resumed with the result of each
  call, so they never hold the host stack. One that can work long without calling hotel code has to count
  that (`Vm::spend`), so that limits and other tasks get their turn.
- **In place** (`Native::inplace`): `xs.add(x)` on a value nothing else holds changes it, so an extra
  reference in the VM costs a copy.
- **Memory** (`src/heap.rs`, `src/pool.rs`): a value is freed when its last reference goes, scripts see that
  through WeakMap. The pool keeps empty blocks by size, in wasm for everything, in tl for the heap.
- **Files, pipes and sockets** close when the last reference to their `Stream` goes (`Drop` in
  `src/natives/files.rs`, the host does it with its next commands), or earlier by `close`. `write`, `flush`,
  `writeclose` and `close` wait until the system has all bytes, or throw; `abort` ends a connection at once, also
  one a task is writing to, and what must not take forever sets its own limit with it. A task aborted in the middle
  of a write aborts the connection. A stream that is gone with bytes `buffer` held back is an error, printed as that
  of a lost task (`Left` in `src/natives/files.rs`).
- **Values nested deep**: a native must not recurse as deep as a value is nested, the host stack is small.
  `==`, `compare` and hashing (`src/ops.rs`) recurse 500 levels and go on with a stack on the heap
  (`src/deep.rs`); a Rust test checks that both give the same.
  `toString` does so too: `_plain_text` writes most values, the frame `ValueText` (`src/natives/strings.rs`) those
  that are deep, large, locked, circular, objects of a class, or have a `toString` in hotel.
- **In wasm** calls are on the stack of the JavaScript engine, about 1 MB, which the VM cannot measure: the
  parsers stop at an amount of the stack in wasm's memory instead (`MAX_STACK`, `MAX_STACK_JSON` in
  `src/parser/meta.rs`). `make test-wasm` runs the specs there; one that needs what node does not have
  (processes, sockets, a canvas) goes in `SKIP` in `test/wasm.mjs`.
- A panic ends `tl` (`panic = "abort"`), also one in a helper thread.

## Conventions for changes
- Rust natives: `fn name(vm: &mut Vm, args: &Gc<Args>) -> Flow`, registered with `vm.native("name", f)`
  in an `install` of `src/natives/`; fail with `vm.fail("...")`. Document it with a `//.` line just
  above it.
  Its parameter names go in `PARAMS` in `src/natives/params.rs`, the same as in its doc
  (`test/spec/params.tl` compares them), so it can be called with them: `x.round(digits=2)`. Before the
  native runs, `place_named` puts such arguments at their places; a name the native does not have throws.
  A `_name` native gets its arguments as they are.
- Hotel std lib additions usually go in `modules/init.tl` via `_install_method(Class, "name", fn)`.
- Add or extend a `test/spec/*.tl` test (`test "name": assert …`) for behaviour changes; run it
  with `test/runspec.sh <name>`.
- Changing `modules/init.tl` or `modules/compiler.tl` only takes effect after
  regenerating the boot files with `make pregen` (it uses the checkout's own `./tl`, then rebuilds
  `tl`); a change to `tools/parser/*.tlg` needs `make parsers`.
