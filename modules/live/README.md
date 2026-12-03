# hotel live

A browser editor that keeps running your script while you type, and shows the value of every
top-level statement next to it:

- on the line below the statement, when that line is empty (`↳ 42`) and your cursor is not on
  it (so it never gets in the way of typing there);
- a top-level `assert` shows a green `✓` when it passes, so every edit rechecks all asserts
  below it. When it fails, its expression is split at the loosest top-level operator and each
  part is evaluated again, in red: `assert 1 + x == 2` with `x = 2` shows `✗ 3 == 2`, and
  `assert a == b and c == d` shows `✗ true and false`;
- after the statement (`→ 5`) for errors, short expressions that are not an assignment
  (`p.len`), and multiline assignments ending in a closing `)`, `]` or `}`;
- otherwise only in the overlay. Resting the mouse on any statement (its code or its value)
  for 0.7s opens its overlay. While one is open,
  resting briefly on a nearby statement switches to it; moving far or fast, scrolling, typing,
  clicking or Escape closes it, and the next one again needs the mouse to rest.

Inside functions and blocks (loops, callbacks, `if` blocks, guards, `( )` scopes) every
statement shows its value too, after its line, from one *run* of that body:

- Each body keeps four runs: the first, second, second last and last. The header switch (**runs:
  first · second · second last · last**, last by default) picks one for all bodies; the numbers after the first
  line of a multiline body (`25× 1 2 … 24 25`) pick one for just that body. `not run` marks a
  body that did not run.
- A body inside another one shows what it did in the picked run of the outer one: in the first
  call of `fib`, its `if n < 2: return n` block shows nothing when that call did not return
  there. Its numbers then count its runs during that one outer run.
- A function defined in one statement and called in the statements below it counts the runs of
  all those statements, in order.
- Not traced: the value of a statement with a block (a loop, `if`; the statements in the block
  are), multiple assignment, a guard statement (its branches are), and a call that ends a
  function (it can return several values, which tracing would cut to one).
- The overlay of a traced value says which run it is from (`· run 3 of 10`).

Completion suggests what can be typed at the cursor, from the values the script has right now:

- Names: `Ha` offers `HashMap`, the names defined above the cursor (with their values) and, inside
  a function or block, its parameters and the names it defines above the cursor (with their values
  from the run that shows), then globals, modules and keywords. Names starting with `_` show once
  you type `_`.
- Members: `m.` lists what can follow the value of `m`, `m["x"].` what can follow the value under
  `"x"`, `io.File("a").readString.split("\n")[1].` the methods of a string. Nothing is run to find
  out: names, fields, indexes, `first`, `last`, `keys` and `values` are read from the values, and
  for other methods the kind of value they give is known (`xs.filter(..)` is like `xs`,
  `.split(..)` gives a list of strings, `Point(1, 2)` a Point). A key that is not there stands
  for any of the values (`counts[k].`).
- Keys: `m["` lists the keys of `m`.
- Docs (from the doc comments, as the repl's `/doc`) show next to the list. Tab or Enter takes
  the selected one, Ctrl-Space opens the list without typing.

A block that has not run yet (one you are typing) has no values, so its parameters are not known.

```bash
tl --editor                 # edit a scratch file
tl --editor script.tl       # edit (or create) script.tl
tl --editor script.tl 9000  # on another port
```

It prints the url to open, http://localhost:8017/ (or the next free port). In the repo, before
`make install`, run `./tl --editor ...`.

The server only listens on 127.0.0.1, it runs whatever code it is sent; to use it from another
machine, forward the port over ssh (`ssh -L 8017:localhost:8017 host`).

- Without a file you edit a scratch file, `~/.tlscratch.tl`, kept as you type and reopened next
  time. "Save as" saves it under a name (relative to where tl was started) and from then on
  edits that file. With a file, the header shows its name (with a dot when unsaved) and Save
  (Cmd/Ctrl-S) writes it.
- Typing reruns the statement you are editing (after 150ms), and after a second of idle all
  statements below it. Values that are out of date are dimmed until they are recomputed.
- Editing a statement above ones that already ran restarts the script and runs up to it.
- Each statement runs in a Task with a quota and a recursion limit: endless loops and endless
  recursion show `Out of quota` / `Out of recursion` instead of hanging the editor.
- The values are drawn passively: they are not part of the text, so the cursor, clicks and
  selections only see your code, and they stay put while the cursor moves.
- Overlays show the value as a tree you can drill into. **copy** copies the value as text
  (strings as they are, anything else as hotel code); the ▾ next to it copies it as hotel code
  or as JSON. Pin an overlay to keep it open: it stays
  attached to its statement while you edit and scroll, follows the value when the statement
  reruns, and keeps what you expanded. Drag it by its header; close it with ×.
- Restart runs the whole script from scratch. Tab indents to the next multiple of 4 spaces (or
  indents the selected lines), Shift-Tab dedents.
- Scripts run with the directory of the file as working directory, so `io.File("input.txt")`
  finds files next to it. `print` output goes to the server's terminal.

Re-running a statement puts back what it changed first: each statement runs with an undo journal
that records the `var` slots, `Array`s and `HashMap`s it changes, and before a statement runs
again the journals of it and of the statements below it are undone, newest first. So editing
`counts[w] += 1` or `total += 10` does not count twice, and editing a statement no longer reruns
the script from the top. Not undone yet: `Buffer`s, mutable fields of objects (`this.count += 1`),
and `Var`; press Restart for those.

Outside effects are done once and replayed: reading a file, a directory or a socket, running a
command (`io.run`, `io.shell`), an http request, `getenv`, the time. When a statement runs again,
it gets the results (or errors) of the first time back instead of doing it again, so editing a
statement does not re-read an input that changed meanwhile, and does not write, send or run
anything twice. Random numbers are drawn the same again. A statement that reads further than
before (a new statement calling a function that reads the next line of a stream) reads for real,
on with the same stream. Statements whose values come from replayed io get a `⟲` in the gutter,
those that drew random numbers again a `⚄` (hover for what), and the Restart button stands out
(`cached io`, `cached random`): Restart reads, runs and draws everything fresh. Effects are told
apart by what they do and on what (`["File.readString", name]`, `["readLine", stream]`) and how
many times that was done before; wrap your own with `io.effect(key, -> work)`. `print` is not
replayed, it prints again.

Known limitation of tracing: values are kept as they are, not copied, so a mutable value
(an `Array`, a `HashMap`) shows its contents at the end, not as it was in that run.

Files: `server.tl` splits the script into statements, runs and caches them and serves the
page; `index.html` is the CodeMirror 6 editor (loaded from esm.sh, pinned by an import map).
Completion: the page sends the receiver text (`m["x"]`) and the locals at the cursor (names with
the ids of their traced values) to `/complete`; the server parses the receiver and walks the parse
tree with `sample`, looking names up in the locals, the cached frame of the statements above the
cursor, the globals and modules. `/docs` sends the doc index and the global names once. The
helpers for names, members and docs are in `modules/completion.tl`, shared with the repl.
For completion, tracing also records the names each body defines, and keeps the values of
parameters and of functions defined in a body in hidden points (not shown).
Undo journals are `_journal_new`, `_journal_undo` and `Task.new(journal=j)`, in `vm/journal.c`:
a mutable value carries the epoch it was created or last recorded in, and a task records a value
(a copy of its contents) only the first time it changes it during a newer journal.
Replaying effects is a tape (`_tape_new`, `Task.new(tape=t)`, `vm/journal.c`): results are kept
by key, and how many of each key were used is a HashMap recorded in the statement's journal, so
undoing a statement rewinds the tape to before it. `io.effect` in `modules/io.tl` wraps the io
operations; `time()` and `localtime()` use the tape in C, and `random` keeps its state in the
journal. `_journal_stats(j)` tells the server what a statement replayed, for the gutter marks.
The module caches (`_modules` of init.tl, the server's own) are `_journal_exempt`: undoing the
statement that first used a module does not unload it.
For tracing, `server.tl` compiles each statement from its parse tree (`compiler.parse`) after
rewriting every body to start with `.t = __enter(parent, body)` and to pass its statements
through `__trace(.t, point, value)`; those are the natives `_trace_enter` and `_trace_value` in
`vm/object.c` (with hotel versions in `server.tl` for a `tl` without them).
