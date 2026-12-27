# hotel live

A browser editor that keeps running your script while you type, and shows the value of every
top-level statement next to it:

- on the line below the statement, when that line is empty (`↳ 42`) and your cursor is not on
  it (so it never gets in the way of typing there);
- an `assert` shows a green `✓` when it passes, so every edit rechecks all asserts
  at a glance; a failing one shows in red the values its error has, then its message:
  `assert 1 + x == 2, "one more"` with `x = 2` shows `✗ 3 == 2  one more`;
- after the statement (`→ 5`) for errors, short expressions that are not an assignment
  (`p.len`), and multiline assignments ending in a closing `)`, `]` or `}`. After its
  first line when the last one is in a body of it (a loop, an `else`) or shows a value from
  inside; an error, what a loop printed last, or the value of the
  guard or `else` that ran, that shows inside it already does not show again;
- nothing for an assignment of a value written out as it is: a literal, a name, a list, map or
  object of those, or a function, block or class (passive until called). `x = 40`, `xs = [1, 2]`
  and `f = n -> ...` show nothing, `y = x + 2` and `p = Point(3, 4)` do. Inside functions and
  blocks too (`k = 7`); hovering still shows the value;
- a mutable value another task holds the lock of (it is in a method of it, a loop over it) as
  `🔒<MutableList>`: its kind, without its contents, as looking would wait for that task
  (`_locked_by_other`). The lock is a glyph of its own, in the color of the text (`hotel-lock`, a
  font made by `lockfont.py`, in `index.html`);
- otherwise only in the overlay. Resting the mouse on a variable or member (0.3s), a statement
  on one line (0.65s, its code or its value) or a multiline statement (1.1s) opens its overlay,
  right below the line under the mouse; above it when it does not fit below but does above, and
  when it fits neither way on the side with the most room, its body made short enough to fit
  (below when both have as much). It is placed again as its value loads, until the mouse is in
  it. Once one has opened, the others open almost at once
  (0.05s, 0.09s, 0.15s), also after it closed, until Escape (or typing), a click outside an
  overlay, scrolling or moving the mouse far away (300px) closes it and ends that. Moving the mouse off what it shows
  closes it shortly after, unless the mouse moves into the overlay.
- What the mouse is on: a name (a variable, a member, a function) shows its value and its docs, and
  only that name is highlighted. The start of a line (its indent, and a bit of the margin left of
  it) and its end (after its last name, and the value drawn there) show the value of the statement,
  and highlight the whole line, or all lines of a multiline statement; a line inside a function or
  block without a value of its own (a statement with a block, the call that ends a function) still
  is just that line (`no value of its own`). Between the names of a line, and further right of it,
  nothing opens.
- With Cmd (Ctrl on other systems) down there is no waiting: what is under the mouse opens at
  once, and the overlay follows the mouse while it stays on what it shows (or close to it, on the
  same line); leaving the line or moving onto something else opens what is there. While Cmd is
  down the overlay closes whenever the mouse is in it (also after a fast move), so moving down
  hovers the lines below it. To pin a value: Cmd-hover it, let go of Cmd, move into the
  overlay and click anywhere in it.

Inside functions and blocks (loops, callbacks, `if` blocks, guards, `( )` scopes) every
statement shows its value too, after its line, from one *run* of that body:

- Each body keeps six runs: the first three and the last three. The palette's "Show the first
  (second, second last, last) run of every function and block" (Cmd-K `v f`, `v s`, `v p`, `v l`;
  last by default) picks one for all bodies; the numbers after the first
  line of a multiline body (`25× 1 2 3 … 23 24 25`) pick one for just that body. `not run` marks a
  body that did not run.
- Hovering `not run` shows the runs it did run in, of the body it is in (`not run  ran in 5 12`),
  or when that has none, of the body around that one and the run in it (`ran in 5›2`): clicking one
  picks those runs, so a `catch:` handler or a rarely taken `if` shows what it did. Besides the first
  three and last three, the first three runs a body ran in are kept for this. A run picked this way
  that is no longer kept (after an edit) shows the run picked for all bodies.
- A guard with its body on the lines below it (`{ ins.t == "rel" }:`) has its numbers (or
  `not run`) on the line of the guard, like a block; a guard on one line (`{ n < 0 }: "neg"`) has none.
- After the numbers, the parameters of the run that shows: `25× 1 2 3 … 23 24 25  n = 24, acc = [1, 2…`,
  as many as fit before the right edge of the editor (and the value after the line). A parameter
  shows when all of its value fits, or at least 3 characters of it and an ellipsis; the ones after
  a cut one do not show. Resting on them lists them all.
- A body inside another one shows what it did in the picked run of the outer one: in the first
  call of `fib`, its `if n < 2: return n` block shows nothing when that call did not return
  there. Its numbers then count its runs during that one outer run.
- A function defined in one statement and called in the statements below it counts the runs of
  all those statements, in order.
- A class body is its constructor, traced like a function: `mutable class Rule(local line, var hits(=0)):`
  has the numbers of its runs and its parameters (`line = "a: b", hits = 0`), the fields and
  locals it sets show their values, and focusing a run builds a new object each time it runs again.
  Its methods are functions of their own.
- Not traced: the value of a statement with a block (a loop, `if`; the statements in the block
  are) and a guard statement (its branches are).
- A multiple assignment shows all the values it got (`name, ins = parse(line)` shows
  `→ "FQR", {t="rel", ...}`), and hovering each name shows its value.
- The value a function or block ends in is what it returns, so all of its values show: a body
  ending in `divmod(a, b)` shows `→ 3, 2`, as does a top-level statement `divmod(17, 5)`, fitted
  like the values of a `return` (below). What a function returns, the value of its last statement
  and what a `return` returns, shows with its own sign, in green: `↵ 3, 2` (a block of an `if`, a
  loop or `each:` keeps `→`, its value is not what a function returns). A function whose last
  statement has no value of its own to show (it ends in `xs.each: ...`, or an `if` with a block)
  shows what it returns on the empty line right below it, small, at the indentation of its body
  (`↵ null`); without an empty line there it does not show. A breakpoint on that line pauses there,
  at the end of the function.
- A `return` shows the values it returned, separated by commas (`return a // b, a % b` shows
  `↵ 3, 2`; hovering shows them as a list), fitted to the room before the right edge of the editor:
  a value that does not fit shows as much as fits (at least 3 characters) and an ellipsis; when not
  even that fits the values before it end in `, …`, or `…`, or give their last characters to an
  ellipsis, so there is always a mark that more was returned.
- The overlay of a traced value says which run it is from (`· run 3 of 10`). Pinned, it follows the
  run that is picked, and says `not in this run` when that run has no value for it.
- Resting the mouse on a name shows the value of that variable: a parameter or local of the
  functions and blocks around it from the run that shows (`n · run 3 of 25`), else a name the script
  defines at the top. On a member it shows the value of the expression up to it: `size` in `l.size`
  shows `l.size`, `keys` in `m["x"].keys` shows `m["x"].keys`, `filter` in `xs.filter(x -> x > 1)`
  that call; so do calls further on in a chain, also after arguments of several lines
  (`).map(y -> y)`). That is run (with a quota) on the values of the run that shows, the way a failing
  statement: what it changes is put back, io is replayed and `print` prints nothing.
  Not for a member with a block after it (`xs.each: ...`).
- What an overlay shows (the name, or the statement) is marked in the code: highlighted for the hover overlay (and for a pinned
  one while the mouse is on it), underlined for pinned ones. Pin it to watch it while switching runs; `not in this run` when the body that
  defines it did not run in the picked run.

Values are written on one line as hotel code, as far as they fit (40 characters, the same in
completion lists), depth first:

- Strings in quotes (`"two\nlines"`), lists, sets, maps and objects as their literals:
  `[1, [2, 3]]`, `[|1, 2|]`, `[a=1, "x y"=2, 3=4]`, `[=]`, `{x=1}`. Values of a class as their
  fields, `Point(x=3, y=4)`, with a `*` for a `mutable class`: `*Counter(count=2)`.
- A mutable collection starts with `*`: `*[1, 2]` (MutableList), `*[|1|]` (MutableSet),
  `*[a=1]` and `*[=]` (MutableMap).
- What does not fit is cut off with `...`, and then the value starts with its size: `(103) "Once
  upon a time...`, `(1000) *[1, 2, 3, ...`. Only the outer value gets a size; open the overlay
  to see the rest, one level at a time.
- A collection inside itself shows as `<circular>`.
- Functions show their name and parameters, `add(a, b(=2), &c)`, or `(x -> …)` without a name;
  natives `print(…)`; classes `class Point`; other values their kind, `<Buffer 3 bytes>`.
- A regex shows how many subexpressions it has and its pattern, `<Regex(2) "([a-z]+) (.+)">`, a
  match how many matched and what they matched, `<Match(2) ["x", "hello...>`; cut to as many
  characters as fit but at least 10 (their `toString(width)`).
- An object, or a value of a class, with a `toString` of its own shows what that gives (its first
  line: an `Error` shows `Error: boom`). It runs read-only (a read-only journal, see below): it may
  change only values it makes itself, not print, not do io, and gets 20,000 calls; when it fails
  the value shows its fields instead.
- A traced mutable value (inside a function or block) shows its contents as they are now, not as
  they were in that run, which would mean copying it every time. When it changed after it was
  traced, it starts with `~`: `~*[1, 2, 3]`. The value of a top-level statement is written when the
  statement ran, so it shows the value as it was then.

Completion suggests what can be typed at the cursor, from the values the script has right now:

- Names: `Ha` offers `MutableMap`, the names defined above the cursor (with their values) and, inside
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
- Docs (from the doc comments, as the repl's `/doc`) show next to the list. Tab takes the
  selected one; Enter does not (it closes the list and starts a new line, as you meant at the end of
  a line), Ctrl-Space opens the list without typing.

A name without a value in the run that shows completes by the type it had in another run, or in a run
before the last edits (or a Re-run); a name that had several types offers the members of all. When the
line that defines it changed since, what the code says goes first (`x = [1]` is a List). These only
give types: values of other runs are not shown. The parameters of a function that never ran are not
known.

Hovering a name shows its docs below its value, the same as the completion list does:

- `print`, `io.File`, `xs.map`, `if`: what the doc comments say, by the value the member is called
  on. A name without a value of its own shows only its docs.
- A function, class or method of the script (or of a `.tl` file it loaded): its parameters and the
  comment right above it (`# ..` or `#. name(args): ..`), also when it did not run.
- A member of something without a value in this run uses the type it had in another run, and says so.
  When it never had one (`q.size` in a function that never ran) it shows the
  docs of every type with a member of that name, the common types first.

```bash
tl --editor                 # edit a scratch file
tl --editor script.tl       # edit (or create) script.tl
tl --editor script.tl 9000  # on another port
tl --editor some/dir        # the files of a directory
```

It prints the url to open, http://localhost:8017/ (or the next free port). In the repo, before
`make install`, run `./tl --editor ...`.

The server only listens on 127.0.0.1, it runs whatever code it is sent; to use it from another
machine, forward the port over ssh (`ssh -L 8017:localhost:8017 host`).

- Without a file you edit a scratch file, `~/.tlscratch.tl`, kept as you type and reopened next
  time. "Save as" saves it under a name and from then on edits that file. With a file, the bar shows
  its name (with a dot when unsaved) and Cmd/Ctrl-S (or Save in the palette, Cmd-K) writes it.
- **Files** (Cmd-B) opens the files at the left: those that are open (a dot: not saved, red: also
  changed by something else), and below them the directory tl was given, else where it was started, or
  that of the file when it is not in there. Cmd-P opens a file by a part of its name. New, rename and
  delete are there and in the palette; a directory is only deleted when it is empty. Files that are not
  hotel (another ending than `.tl`) are edited as text and do not run; binary ones do not open.
- A file changed by something else shows its new text, unless it has unsaved edits: then it is
  marked, and saving asks before it replaces that. "Revert" goes back to the file.
- A script finds the modules in its own directory (`helper.twice(1)` loads `helper.tl` next to it),
  with their unsaved edits when they are open; it runs again when one changes. (`tl script.tl` itself
  looks there too.)
- The bar at the top: `hotel`, the file, and under it how many statements ran and how long that
  took (and `cached io` / `cached random`, see below); on the right **Commands**, **Re-run** and
  **Reference** (and a green ↻ before them when tl or the editor changed, see Reload). Between them a status message (saved, a jump, disconnected, a hint) that goes after a
  while or on a click; it never moves the buttons or changes the bar's height.
- When it runs is next to Re-run. **Auto**: on opening and on every edit. **Tests**: the same, but of
  the bare statements only its `test "..."`s (and asserts) run; what they need, `x = ...`, runs too, the
  others are dimmed. Tests show ✓ or why they fail. **Manual**: on Cmd-Enter, or Re-run.
  A file with a test starts in Tests, any other in Auto, the scratch file always in Auto.
  Nobody asked for those first runs, so one that is about to change something outside (write, rename or
  delete a file, start a program, open or listen on a socket, a http request that is no GET) is stopped
  just before: nothing it did stays, the file goes to Manual, and the bar says which line would do what.
  Reading and `http.get` are fine, they are replayed (see below). Once you pick a mode yourself (kept
  per file in this browser) or run it with Cmd-Enter or Re-run, nothing is stopped; tests may
  always change things.
- Closing or reloading the page with unsaved changes to a file asks first (the browser's own question).
- What you type and did not save is also kept in the browser's localStorage, under
  `tleditor:<absolute path>`, with when (`:time`) and the version of the file it changes (`:version`).
  Opening the file shows it again as unsaved edits, and says so. The scratch file is always kept.
  A minute after the page opens, what was kept more than a month (30 days) ago is removed.
  The browser build (on the Rust VM in wasm) has no file system to keep the scratch file in: it
  starts from what the browser kept, or in a browser that kept nothing, from a short demo,
  `demo.tl` (in the modules the page loads, see `web/build.sh`): values, runs of a function, and
  a `Row` of `Rect`s that lays out and draws the fibonacci numbers on a `Canvas`. `?demo=actors`
  opens another demo, `actors.tl`, as a file of its own (`/home/actors.tl`, kept apart from the
  scratch text): tasks and mutable values that work like actors, in three steps (counting words
  from ten tasks, dining philosophers ending in a DeadlockError, a one-lane bridge whose waiting
  cars show the line of a lock). The page boots the VM as `tl --editor [file]` does.
- Typing reruns the statement you are editing and all statements below it, 300ms after the last
  edit. Values that are out of date are dimmed until they are recomputed.
  A run answers after 50ms with what ran so far, and goes on with the rest (with twice the time each
  time, up to a second): what is above a slow statement shows while it runs, the values below it stay
  dimmed until it is done. A statement is never cut off halfway.
- Editing a statement above ones that already ran restarts the script and runs up to it.
- As in a file, a function sees what is defined below it, up to where it is first used, so functions
  can call each other (`modules/latelink.tl`, as in the repl). Not a `var` below it: that is `not known`.
- Each statement runs in a Task with a quota and a recursion limit: endless loops and endless
  recursion show `Out of quota` / `Out of recursion` instead of hanging the editor.
  A statement also gets 0.5 s of run time (time waiting for io does not count), which stops code
  that allocates a lot in few calls (`Out of time`). A statement that runs out of quota (15M calls)
  or time stops the run: the statements below it do not run, as each could take as long again. A
  bar above the editor says so, and its button runs it again with twice the quota and time; they
  stay doubled until the server stops.
- A `return` that returns from the script (at the top level, also in a block or guard there,
  not in a function or `( )`) ends the run there, as `tl` ends the script: the statement shows
  what it returned, the lines below are dimmed and do not run.
- The values are drawn passively: they are not part of the text, so the cursor, clicks and
  selections only see your code, and they stay put while the cursor moves.
- Overlays show the value as a tree you can drill into. **copy** copies the value as text
  (strings as they are, anything else as hotel code); the ▾ next to it copies it as hotel code
  or as JSON; neither pins it. Any other click in an overlay pins it (`click to pin` in its
  header): it stays attached to its statement while you edit and scroll, follows the value when
  the statement reruns, and keeps what you expanded. A new value replaces the old one in one go,
  once what was expanded and its drawing have loaded (`render`, at most 250ms), and an overlay dims
  only once its value has been out of date for 300ms (`showStale`), so a rerun does not make it
  blink or jump. A pinned variable stays while its name is there, also while the text does not
  parse or the run has not got to it yet, showing its last value. The click still does what it was on (open a
  node, say): pinning keeps the header's buttons where they are. Drag it by its header; close it with ×.
- Re-run runs the whole script from scratch. Tab indents to the next multiple of 4 spaces (or
  indents the selected lines), Shift-Tab dedents.
- Enter indents the new line (`hotelIndent`): one step more after a line that ends in `:` or `->`
  (a comment after it aside) or in an opening bracket, and on the first line break in a bracket
  opened on that line (`m = [a=1,`); a `(` that is not a call lines up with what follows it
  (`v = (catch: e -> return 0` then `risky())`). Before a closing bracket the line gets the
  indentation of the line that opened it; otherwise it keeps the indentation of the line above.
- Cmd-Up and Cmd-Down (Ctrl on other systems) move the line, or the lines of the selection, up or
  down, as they are (not indented again). Cmd-/ comments them out with `#`, or back in. Cmd-S saves,
  also when an overlay has the focus.
- Cmd-J joins the line with the next line that is not empty (empty lines between go), or all lines of
  the selection. The spaces at the join go, and what fits there comes in: nothing after `(` `[` `{`
  or before `)` `]` `}` `,` `.`, a space when the expression goes on (after an operator, `->` or `:`,
  before `else`, or into a line indented deeper), `, ` between the elements of a list or the
  arguments of a call, `; ` between statements. Line comments go to the end, two of them as one.
- Typing `(` `[` `{` or `"` also types its closing one only when that makes the brackets and quotes
  of the line better: `test.foo` -> `test(` gives `test().foo`, but `"` before `test"` does not
  pair, the line already has the closing one, while `"` in the middle of a string gives two
  (`"hello "|"world"`), as four quotes are better than three. Brackets do not pair before a name,
  number, string or bracket (that is about to be wrapped), nor in a comment or a string (except in
  `$( )`). Typing a closing one over the same one skips it, unless the line needs it: `f((x|)` and
  `)` inserts. With a selection they wrap it. `'` never pairs.
- The cursor on a name highlights it everywhere it is that same name, its definitions underlined:
  a variable is told apart by scope (a parameter `n` of one function is not the `n` of another, a
  name defined in an `if` block is not the one around it), a member or field (`p.len`, `this.x`,
  `len = ->` in a class, `{x=1}`) only by its name. Cmd-click, or Cmd-I, goes to where it is
  defined: the definition above it, or the next one when on a definition (a variable defined twice,
  fields of that name in several classes). With Cmd down, a name that can be followed is underlined.
- Cmd-R renames: it selects the name everywhere it is that name, so what you type replaces them all;
  Escape goes back to one cursor. Only names the file defines; renaming a member also renames every
  member of that name, `xs.size` too when a class has a field `size`. Cmd-R never reloads the page,
  also not when the focus is outside the editor (Shift-Cmd-R still does), except in Safari, which
  reloads anyway. Ctrl-R (also on a Mac) and F2 rename too, for Safari; after Safari reloaded, a
  hint in the bar says so.
- Cmd-K (or **Commands** in the bar) opens the command palette: every command, dimmed with the
  reason where it does not apply (Rename and the jumps need a name at the cursor). Typing filters
  them by title; typing a command's keys, the letters shown next to it, runs it at once: Cmd-K `j n`
  jumps to the next use of the name at the cursor. Cmd-. repeats the last jump (to a definition, the
  next or previous use, the next or previous error), so `j n` then Cmd-. Cmd-. walks through all uses. After a jump the palette's first entry is
  that repeat, "Repeat: Jump to next use" with keys `.`, so Cmd-K `.` does the same and shows the
  shortcut.

  | keys | command | | keys | command |
  |---|---|---|---|---|
  | `s s` | save (Cmd-S) | | `j d` | jump to definition (Cmd-I) |
  | `s n` | save as | | `j n` / `j p` | jump to the next / previous use |
  | `r r` | re-run | | `j e` / `j E` | jump to the next / previous error |
  | `r n` | rename (Cmd-R) | | `j l` | join lines (Cmd-J) |
  | `f m` | format | | `t c` | comment or uncomment (Cmd-/) |
  | `p p` | paste (Cmd-V) | | `m u` / `m d` | move lines up / down (Cmd-Up, Cmd-Down) |
  | `s a` / `s r` | save all / revert to the saved file | | `o o` | open a file by name (Cmd-P) |
  | `o n` / `o d` | new file / directory | | `o f` | show or hide the files (Cmd-B) |
  | `o r` / `o x` / `o c` | rename / delete / close the file | | `r a` / `r t` / `r m` | run: auto / tests / manual |
  | `r u` | run what changed (Cmd-Enter) | | `s d` | download (when there is nothing to save to) |
  | `p i` | paste and indent | | `f r` | find and replace (Cmd-F) |
  | `p t` | paste and translate | | `g l` | go to line |
  | `v f` / `v s` | show the first / second run of every body | | `.` | repeat the last jump (Cmd-.) |
  | `v p` / `v l` | show the second last / last run of every body | | | |
- Reload, for working on the editor or on tl itself: when the `tl` binary, a module
  (`modules/*.tl`, `*.tlb`) or a file of the editor (`modules/live/*.tl`, `*.html`, `*.js`) changed
  since the server started (the page asks `/build` every second), a green ↻ shows before
  Commands. Clicking it keeps what is not saved (in the browser), then
  the server replaces itself with a fresh `tl --editor` of the same binary, file and port (an exec:
  same process, same terminal, Ctrl-C still stops it), and the page reloads once the new one
  answers. A new `server.tl`, `index.html`, `edits.js` or a rebuilt `tl` all take effect. When the
  new one does not start (a mistake in `server.tl`), the page says so after 15 s and the terminal
  shows why.
- Format formats the file, or the selected lines with the bodies of the statements in them: bodies
  indented by 4, a line that goes on from the one above keeps its place relative to it (lined up
  guards stay lined up), `a, b`, `x -> y`, `x = 1` for assignments (not in lists or calls), no spaces
  at line ends, at most two empty lines in a row. It never changes how lines are nested: when it
  would, it says so and changes nothing.
- Paste and indent pastes with the lines kept as they are relative to each other, the first where it
  goes: at the cursor's indentation, or on an empty line one level deeper than a line above that ends
  in `:` or `->`, else as deep as the lines around it. A first line copied from the middle of a line
  (no indentation, the lines below indented) counts as one level less than them when it starts a body.
- Paste and translate does that with code in Python, JavaScript, Rust or Go, turned into hotel first
  (which language is guessed from the code): syntax only, a start to fix up by hand. Braces become
  indentation, functions `name = a, b ->`, lambdas, arrow functions and closures `(x -> x * 2)`, a
  function passed to a call a block (`xs.each: x ->`, `setTimeout(100): ->`), loops `1.to(n): i ->`,
  `xs.each: x ->` and `while c:`, `switch` and `match` guards, `x ? a : b` and `a if c else b` guards,
  `try`/`except` a `( )` with a `catch:`, classes and structs with their methods (and Go methods)
  `class Name(x, local y): ...` (parameters the constructor keeps are fields, the others `local`,
  its `this.z = v` a field `z = v`, its locals `local t = v`; fields assigned in methods become
  `var z`, python class attributes `static`), literals hotel's (`{"a": 1}` -> `["a"=1]`, `{1, 2}` -> `[|1, 2|]`,
  tuples lists, struct literals calls), strings with interpolation (`f"{x}"`, `` `${x}` ``,
  `format!("{}", x)`, `Printf("%d", x)` -> `"$x"`), operators (`&&` `and`, `===` `==`, `!x` `not x`,
  `a in b` `b.has(a)`, `0 < x < 9` `0 < x and x < 9`), names assigned again inside a body `var`, and
  `a, b = b, a` `a, b = (return b, a)`. It knows no APIs (except that printing is `print`): methods
  keep their names, indexes still start at 0, and `{}` is an immutable `[=]` where the code wants a
  `Map.mutable()`. Imports and the like become comments.
- Scripts run with the directory of the file as working directory, so `io.File("input.txt")`
  finds files next to it.

`print` output is kept, not written to the terminal. A print shows what it printed as its value
(`› hello 42`): a top-level `print` (and a statement without a value that printed, like
`xs.each(print)`) what it printed last, a print inside a function or block what it printed in the
run that shows, also on the line of a one-line block (`xs.each: x -> print x`). A print that ran,
but not in the run that shows (inside an `if`, or in a block that did not run then), says
`printed 3×, not in this run`, so every print that ran can open the print log. Its overlay shows
all output of the script, a line per call of print in the order they ran, with the lines of that
print highlighted and the one it shows the most; **copy** copies all of it. Clicking a line printed
inside a function or block shows the run that printed it: it picks that run of the body the print is
in and of every body around it (the run pickers show its number, `1 2 … 8 … 24 25`), and flashes the
print. Besides the first three and the last three runs, the runs that printed are kept for this,
up to 200 per body (lines from runs past that are not clickable). A statement that prints
a lot keeps its first and last 5000 lines (`… 10000 lines` between them). A statement that runs
again drops what it printed before. Prints from a task a statement started that runs on after it
go to the terminal.

Drawings: a `Canvas` or an `Image` shows as `<Canvas 300x200>`, and its overlay draws it:

```hotel
c = Canvas.new(300, 200)
c.fillStyle = "tomato"
c.fillRect(30, 50, 100, 100)
c.strokeRect(150, 40, 130, 120)
img = Image.fromGrid(["#..#", ".##."], ["#"="navy"])   # a pixel per character
c.imageSmoothingEnabled = false                       # drawn larger, its pixels stay sharp
c.drawImage(img, 200, 20, 64, 32)
```

- A Canvas shows as it was there: hovering line 3 shows the filled square without the other one, a
  value inside a function or block shows the drawing as far as it got in that run (the 3rd run of a
  loop that draws a dot each time shows 3 dots). That works for its first 1000 commands, which it
  keeps to draw again.
- In the browser build a Canvas that is still drawn on while its overlay shows, an animation of a
  task the script started, shows as it is now, drawn again on each frame of the page it changed.
- An Image shows its pixels as they are now (`~` when they changed since).
- Both show at most 440 pixels wide or high, a small one larger, on a checkerboard where they are
  transparent.
- Editing a statement that draws puts back what it drew (the journal keeps how many commands a
  Canvas had, and the pixels of an Image), so it is drawn again, not twice.
- `img.writePNG("picture.png")` writes a PNG, of a Canvas with `c.getImageData(0, 0, 300, 200)`, so
  a script that draws is useful outside the editor too. See `/doc Canvas` and `/doc Image` in the
  repl.

A statement that fails shows its error after it, underlined: clicking it stops at that error and
shows what led to it. A parse error shows on the line it is in, and the place where the parser got
stuck is marked. When inserting a `->`, `:`, `,` or a closing bracket or quote close to that place
makes the statement parse, that is shown instead, dashed, where it is missing: `findOp = seed, a, b`
with an indented body gets a dashed `->` at the end of its line and "missing `->`?", where the
parser stopped at the `,`. Clicking the dashed text inserts it (with the space before it, if any);
typing at the end of the line goes before it. A line that stops halfway (`z = 1 +`, or `seed +` in a
function body) shows "missing a value" at its end (elsewhere an error says "expected a value"), not where that value (or the function) started.
An error of the statement being edited goes as soon as it is edited (its parse error marks too). An
error that a run after an edit brings waits until nothing was edited for a second, or the cursor
leaves the line; meanwhile the statement keeps what it showed, dimmed. A parse error the parser found
past the statement (a bracket never closed, at the end of the file) shows at the end of the
statement.

Inside functions and blocks an error shows where it happened, in red, in the run that shows, like a
value (`→ too big: 10`):

- Where it was thrown (a `throw`, a failing `assert`, a call of a native that failed, `Out of quota`)
  in red; the calls it came out of on its way up, in the runs of the functions that called it,
  fainter (`deep(n - 1)` in every run of a recursive `deep`). A statement that caught it (`v =
  try(f(), 0)`, `catch:`) shows its value as usual.
- Also errors that were caught: a function that threw in its run 10 of 20, caught by a `try` around
  the call, shows it in that run.
- The run pickers show the runs that threw in red. Runs that threw are kept besides the first three
  and the last three (as runs that printed are), and the first three of them that are not among
  those show between them (`1 2 3 … 10 … 18 19 20`).
- Clicking an error of the statement that failed stops at that error, with the frame of that run
  picked (when stopped there, it picks that frame). Clicking one that was caught focuses on that run
  (or on the run of the function it is in): it runs again, and the bar shows the error it throws.
- A statement without a value of its own (a loop, an `if` with a block) shows an error only when it
  was thrown there (the loop itself failed); otherwise the block inside it shows it. `break` and
  `continue` are not errors.
- An undefined is almost an error: a statement with that value says why in amber
  (`→ undefined: no index 0, a list starts at 1`), and clicking it shows where it came from, as for an
  error value. One made on purpose (`undefined`) has no cause and shows as any value. Inside functions and
  blocks it shows plain, as the next line often handles it; its overlay says why.

- A bar above the editor shows the error and the frames of its stack, from the statement (1) to
  where it threw (the highest number); frames in modules (`_map (<init>:70)`) show between them
  but cannot be picked. Hovering a frame lists its locals.
- The gutter numbers the frames on their lines (a recursive function has several on one line:
  `3 4 5`, with many only the first, the picked one and the last), and the call each frame was at
  is underlined; the picked frame is highlighted. Clicking a number (or a frame in the bar) picks
  it; it starts at the frame where it threw.
- Every function and block on the stack shows the run that was going on in the frames up to the
  picked one (`run 3` after its first line, instead of the run pickers), and the bodies those runs
  are in show the runs around them.
- Every other function and block shows its last run that is part of the error: that started
  inside the run of the outermost frame in a function or block, and before the picked frame made
  its call (the loops a function went through before it threw, a function it called earlier).
  Its run pickers offer the runs of it that were kept and are part of the error. Picking a frame
  further out goes back further: a function called from the picked frame shows its previous call.
  Functions and blocks with no such run do not show, nor do the statements below the one that
  failed. Only kept runs can show (the first three, the last three and those that printed),
  so a frame further out can show an earlier run than the last one before its call.
- Hovering a name in a frame shows the value it had when it threw (a `var` too).
- The statements below are undone, so the MutableLists, MutableMaps and `var`s the script changes are as
  they were when it threw, and the tasks of all statements are paused (`!` tasks stop where they
  next run). Escape or the × in the bar goes back: the tasks run on, the statements below run again
  (their io replayed).
- Editing focuses, as when paused (see below): an edit in a function on the stack focuses on its
  call, the innermost one the edit is in; an edit elsewhere on the innermost function on the stack.
  Only when no function is on the stack (the error is in a statement at the top level) does editing
  go back and run all again.
- `Out of quota` stops where the endless loop was; a thrown value that is not an Error
  (`throw "too long"`) has its stack as well.

### Running to a line, and stepping

The narrow gutter left of the code shows a ▸ on the line under the mouse: clicking it runs the
script again from the top, and pauses in front of the first statement on that line that is about to
run. Everything that ran so far shows as it always does, traced, and as when stopped at an error the
frames of the stack are numbered in the gutter and in the bar (blue now, not red), each frame
showing the run it is in; an arrow and a yellow tint mark where it is paused, a dot the line asked
for.

- A line in a function or block pauses in front of its statement each time a call gets there,
  the first time first (a function defined above runs in the statements below it: those run until
  one calls it). The line where a function or block starts pauses in front of its first statement.
  A blank line, a comment or the line of a statement that goes on pauses in front of the next
  statement, except right below the last line of a function or block: that pauses at its end, after
  its last statement ran, before it returns (in the innermost function the last line is in, or the
  one a comment is indented in). A line that never runs runs the script to its end.
- The bar steps from there: **over** to the next statement of this run (or where it returns to),
  **into** the first statement of the next call that starts (or the next statement), **out** until
  this run returns, to the statement after the call, **continue** on until the asked line comes up
  again, or to the end. F10, F11, Shift-F11 and F8 do the same. A call of something that is not
  traced (a native like `print`, the std lib) is stepped over, also by into, but a function of the
  script it calls (a block given to `map`) is stepped into.
- Over and into stop at the end of a function too, after its last statement ran, and at a `return`
  once it worked out what it returns: the gutter shows ↵ on that line, its value shows as always,
  and the bar says what the call returns (`↵ check returns 7`); stepping on returns. Blocks (of an
  `if`, `each:`, a loop) do not stop at their end, stepping goes on to the statement after them.
- **◎ focus** focuses on the function of the picked frame (see below): that call runs to its end and
  runs again as it is edited.
- Editing a function on the stack focuses on its call (also when stopped at an error), the innermost one the edit is in (its first
  line and the lines indented below it): the script is replayed up to where that call started, so
  what it changed so far is put back, and the call runs again as now written, with the arguments it
  got, on every edit, as when focused. The runs of the other frames on the stack keep showing, and
  the code does not move. An edit outside the functions on the stack (a function they call, the top
  level) focuses on the innermost one the same way.
- Escape or the bar's × stop stepping: the script runs as always again.
- The line asked for stays a breakpoint, its dot in the gutter, also when the script ran to its end
  or stepping stopped; it moves with its line as the text is edited. **Re-run** then runs to it
  again, from scratch (reading files and drawing random numbers fresh). Clicking the dot, or Escape
  when not stepping, removes it; clicking ▸ on another line moves it there.

### Focusing on a run

Any function or block that ran can be focused on, one run of it: its ◎ (after its first line,
before the run numbers) focuses on the run that shows, and when stopped at an error the bar's
**◎ focus** button focuses on the call of the nearest function on the stack (picking a frame first
picks which one). A yellow bar in the gutter, next to the code, marks the lines of the focused
function or block (its first line and the lines indented below it, as they are edited). Hovering
the ◎ or a run number opens no value overlay. Focused from a stop (paused, or at an error), the
runs of the frames on its stack around it (its callers) keep showing too; those of the frames it
called do not, the run may go another way now.

- The script is replayed up to where that run starts: the statement it ran in runs again, with the
  code it ran with and the io of the tape, and stops right as the run starts. Everything is then as
  it was when the call started; the statements below are undone and all tasks paused.
- Every edit runs that call again: the function or block as written now, with the arguments it got
  then, from that state (what a run changes is undone before the next). It shows in place of the old
  run, with the values inside it, the loops and blocks in it, and the functions it called (with
  the blocks and guards inside those, picking their runs as usual); the bar shows what it returned
  (`→ 28`) or the error it threw.
- A function or block that did not run shows `not run` as usual, its hover offering the runs it ran
  in: inside the focused run (a loop in it) these just show, focus stays; outside it (the other
  branches of a guard the focused run is in, or other runs of the focused body) they read `ran outside
  focus 4 ↗ 12 ↗`, with dashed buttons: picking one ends focus and shows that run, as it ran before
  focusing.
- The functions and blocks the run is in show the run it is in; nothing else shows. A function the
  run is in that it also calls (a guard or block in a recursive function) keeps showing the run it is
  in, not the calls it made.
- The call runs with the code as edited: of the focused function or block, and of every function
  above it in the script (in the statements up to the one the call ran in) that it calls, also
  itself when it recurses, and one made before it ran (a closure kept in a variable). Nothing else
  runs while focused: edits to the code around the focused body (the functions it is in: its
  callers) and to the top level of the script wait until focus ends, and focus never moves by
  itself. A function that does not compile (while typing it) gives `undefined` when called, until it
  compiles again; one that was deleted throws `'name' is not known`, as its name would. A function
  that was renamed is still the same function (its recursive calls too, until they are renamed).
  Focused on a call of a recursive function, the function shows that call (the run focused on, or
  paused in), not the calls it makes of itself, though those run the edited code too.
- Escape (or the bar's ×) ends focus: the script runs from the top again, with all edits.

Re-running a statement puts back what it changed first: each statement runs with an undo journal
that records the `var` slots, `MutableList`s and `MutableMap`s it changes, and before a statement runs
again the journals of it and of the statements below it are undone, newest first. So editing
`counts[w] += 1` or `total += 10` does not count twice, and editing a statement no longer reruns
the script from the top. Not undone yet: `Buffer`s, mutable fields of objects (`this.count += 1`),
and `Var`; press Re-run for those.

Outside effects are done once and replayed: reading a file, a directory or a socket, running a
command (`io.run`, `io.shell`), an http request, `getenv`, the time. When a statement runs again,
it gets the results (or errors) of the first time back instead of doing it again, so editing a
statement does not re-read an input that changed meanwhile, and does not write, send or run
anything twice. Random numbers are drawn the same again. A statement that reads further than
before (a new statement calling a function that reads the next line of a stream) reads for real,
on with the same stream. Statements whose values come from replayed io get a `⟲` in the gutter,
those that drew random numbers again a `⚄` (hover for what), and the Re-run button stands out
(the stats under the file say `cached io`, `cached random`): Re-run reads, runs and draws everything fresh. Effects are told
apart by what they do and on what (`["File.readString", name]`, `["readLine", stream]`) and how
many times that was done before; wrap your own with `io.effect(key, -> work)`. `print` is not
replayed: a statement that runs again prints again, its earlier output is dropped.

Tracing keeps values as they are, not copied, so a mutable value shows its contents now, not
as it was in that run. A MutableList, MutableMap and MutableSet count their changes
(`_mutable_version(v)`); tracing keeps that count with the value (the 8th element of a run), and a
preview starts with `~` when it differs now. A `toString` for a preview runs in a Task with a
read-only journal (`_journal_new(readonly=true)`): changing a var slot or mutable collection made
before it, a mutable field, `io.effect` or print (`_journal_readonly()`) throws, random numbers
leave the state alone. Tracing is off while it runs. Buffers are not guarded.

Where the files are is apart from what runs them: `files.js` has the stores the page can use
(`hotelFiles`, its head says what a store does), one for the files of `tl --editor` (`/files/list`, `read`,
`write`, ... answered by `filestore.tl`, only below its directory) and one for WebDAV. The browser build uses
that when the directory its page is served from answers `OPTIONS` with a `DAV` header: put the build in a WebDAV
directory and it edits the files there (the ETag is the version). Scripts see them below `/files`: the VM asks
the page for a listing or a file when a script looks there (`mount` in `web/hotel.js`, `MemFs::wants`), and what
they write stays in memory. `node test/webdav.mjs target/web some/dir` serves one to try. Without a store
there is no file list, and the commands to save, rename, revert and such are not there, only Download.

`/run` has, next to the source, `path` (of the file), `unsaved` (the texts of the other open files that are not
saved), `auto` (nobody asked for this run) and `tests`. An `auto` run has a guard on its tape
(`_tape_guard(tape, true)`): the natives that change something outside, and `io` and `http`, call
`outside` (`src/natives/journals.rs`; in hotel `_outside(what)`) first, which then stops the task, so no `catch` or `try`
goes on, and keeps what it was for `_tape_outside(tape)`. The answer is `{outside: {what, line}}`; for a task that
goes on after the run the page asks `/outside`. Requests from another website (a `Host` or `Origin` that is
not the server's own) get a 403.

Files: `server.tl` splits the script into statements, runs and caches them and serves the
page; `index.html` is the CodeMirror 6 editor (loaded from esm.sh, pinned by an import map);
`editor.js` is the script of that page, which also draws an Image; `edits.js`
has the text transforms of the palette (format, paste and indent, the translation) and the bracket
scanner the page uses, as one global, `hotelEdits` (a plain script, so node can load it to try them:
`node -e 'console.log(require("./edits.js").translate(src).text)'`).
Names (highlighting, Cmd-I, Cmd-R) are worked out in the page by `analyzeNames`, a pass over the
text rather than the parser, so it also works on a half-typed line: it finds the scopes (bodies after
`->` and `:`, on their line or indented below, `( )` that is not a call), the names each defines
(`x =`, `var x`, `a, b =`, parameters) and gives every name the key of what it refers to, the
innermost scope that defines it before it, else after it, else `global:`.
Completion: the page sends the receiver text (`m["x"]`) and the locals at the cursor (names with
the ids of their traced values) to `/complete`; the server parses the receiver and walks the parse
tree with `sample`, looking names up in the locals, the cached frame of the statements above the
cursor, the globals and modules. `/docs` sends the doc index and the global names once. The
helpers for names, members and docs are in `modules/completion.tl`, shared with the repl.
Docs on hover: the page asks `/doc` (`docOf`) with the name, the receiver text, the locals and the
line that defines the name; `memberDoc` and `valueDoc` find the docs by value, as completion does,
without running code. What the script defines is found by its lines, not by the parser
(`definitions` in `modules/completion.tl`), so it works while typing; a function value is matched
to its definition by the module and line it was compiled from.
Types of other runs: the page keeps, for each place a function or block defines a name, the id of a
value of each type it had (`seenTypes` in `editor.js`, at most 3), as marks that move along with edits;
text that was removed and put back is found by its path (the functions around it and the name). It
sends them with the locals (`seen`), and `lookupType` in `server.tl` picks between them and the code.
The page sends the ids it still uses with each run (`keep`), so a Re-run does not drop those values.
Names at the top are kept by the server, by name (`topSeen`).
For completion, tracing also records the names each body defines, and keeps the values of
parameters and of functions defined in a body in hidden points (not shown). A statement that
fails before it is traced (a half-typed `v.` does not parse) keeps the bodies and names of its
last traced run, so its locals still complete.
Undo journals are `_journal_new`, `_journal_undo` and `Task.new(journal=j)`, in `src/journal.rs`:
a mutable value carries the epoch it was created or last recorded in, and a task records a value
(a copy of its contents) only the first time it changes it during a newer journal.
Replaying effects is a tape (`_tape_new`, `Task.new(tape=t)`, `src/journal.rs`): results are kept
by key, and how many of each key were used is a MutableMap recorded in the statement's journal, so
undoing a statement rewinds the tape to before it. `io.effect` in `modules/io.tl` wraps the io
operations; `time()` and `localtime()` use the tape, and `random` keeps its state in the
journal. `_journal_stats(j)` tells the server what a statement replayed, for the gutter marks.
The module caches (`_modules` of init.tl, the server's own) are `_journal_exempt`: undoing the
statement that first used a module does not unload it.
Drawings: `Image` is a native in `src/natives/image.rs`, `Canvas` in `src/natives/canvas.rs`. The
page of the browser build draws a Canvas itself, the native server draws it again up to the command
it had then and sends that as an Image (`_canvas_image`). `_mutable_version(c)` is the number of
commands of a Canvas, which tracing keeps with a traced value (as for a MutableList), and
`keep(v, version)` keeps for the page (`drawnUpto`). The page asks `/drawing` for a value whose
preview is `<Canvas WxH>` or `<Image WxH>`: `{width, height, rgba}` for an Image, its pixels in
base64 (`drawImage` in `editor.js`), `{canvas, upto, width, height}` for a Canvas in the browser build.
A journal keeps the position of a Canvas in its commands and the pixels of an Image.
Printing: `print` in the script is `scriptPrint` (unless the script names something `print`); a
print call has a print site, a point of its own (see `analyze`), which `_code_trace` gives the VM with
the statement it is in, and `scriptPrint` asks `_trace_here()` for the run and site of its caller. It
adds `{seq, site, text}` to the log of the statement running (`PRINTING`) and traces the entry at its
site; the log also counts the calls of each site, which `traced` sends as `prints` for the sites that
ran. A run (see `src/trace.rs`) is
`[values, children, n, parent, body, runs, seq, versions, errors, stmt]`, seq numbering all runs in the order they started
(`_trace_seq()` is the last one); a print walks up from its run to record the path of
`[body, n]` to it (`keepRuns`), and keeps those runs in `runs[8]` (n -> run), which `summarize` sends
as well. When a body starts its first run inside a run of the body it is in, the VM keeps
that run too (`traceRanIn`), for the first three runs the body ran in, counted per statement in the
9th element of the runs of the outermost run; the page's `ranIn` finds them for `not run`. `/value`
gives the value of a variable for hovering it, `/eval` the value of a member
expression (`evalHover`). `print` used as a value is logged without a site, unless the statement
calling it has a print call too. `/prints` sends the logs of the statements, in order.
Errors inside bodies: when an error unwinds a frame of the bytecode (`Vm::code_error`),
`Vm::trace_unwind` (`src/trace.rs`) takes the run of the frame's env, finds the statement it was at
from its pc (`Code::stmt_at`), and records the error in the run's 9th element, a MutableMap of the error
point of that statement -> `[error, origin]`; origin is true for the first traced frame since it was
thrown (`error_traced` of the task, reset by `Vm::throw` unless the handler that caught it throws it
again). It keeps the run like `keepRuns` does. A lazy frame (`try(f(x))`) records in the run of the
body it is in. `analyze` gives each statement an error point (a point of its own for a statement
that has no value, `ERROR_ONLY`); `summarize` puts an error at that point, unless that statement
has a value, and marks the run `threw`.
Errors: each statement is compiled as a module of its own, `<live:N>`, so a frame tells which
statement it is in. `Task.errorStack` of the statement's task is the stack of where it threw (for any
value thrown); `StackTrace.frame(n)` gives each frame's file, line, offset (where the call it was at
starts), locals and run. `errorFrames` keeps the frames in the script, takes the run of a traced body
and keeps it (and the runs around it) with `keepRuns`; `stackFor` sends them as
`stack` of a failed result: lines, columns, the path of runs (as a print's), the locals, and the
span of runs of each frame (`seq` of its run, `until` the seq of the run it called), which the page
uses to pick the runs of the bodies not on the stack. `/run`
with mode `error` undoes the statements below the one on `line` and pauses the journals of all
statements (`_journal_pause`, `src/journal.rs`: a task of a paused journal is parked where it would
next run); any other run resumes them first.
Focus (`/run` mode `focus`, see `focusEnter`): the run's path `[[body, n]]` finds the statement it
ran in; that statement is undone and runs again with `_trace_trap(path)` (`src/trace.rs`), which
makes the task throw when that run starts, past the script's catch handlers. The
frame of the call is the first in its `errorStack`; `frame(n)` gives its function and args. Mode
`focusEdit` (`focusRerun`) gets the changes since focusing (CodeMirror's ChangeSet as JSON;
`lineMap` maps each line as it was to where it is now). In each statement up to the focused one,
the outermost functions that changed (and the focused body, but not the functions around it) are
put as written now into the statement as it was, which is compiled again (the compiler records
where each function starts, `_module_code_at` finds the new code). Old and new code pair up by the
line a body moved to and its place on that line; the call runs with the old args
(`_call_with_args`) in a task with `Task.new(swap=[[old code, new code], ...])` (`Vm::push_code_frame`
in `src/vm.rs`: a call of the old code runs the new in the closure's scope; `undefined` for code that
does not compile, a String to throw for code that is gone) under a journal of its own, summarizes
the runs, and undoes it; `traced` puts that run in place of the focused one, the functions that
changed and ran as compiled now, the rest as they ran before, on the lines they are on now.
For tracing, `server.tl` compiles each statement as written: the compiler puts an `OP_STMT` before
each statement of the source, and the statement runs in a task with a trace (`_trace_new`,
`Task.new(trace=t)`, see `src/trace.rs`). `analyze` walks the parse tree for the bodies, their
statements and points; `registerCodes` finds the code of each body (`_module_codes`: where it starts
and how many statements it has) and gives it the points with `_code_trace`. The VM records the value
each statement left when the next one starts (or the body ends): its first value, all of them (a
multiple assignment and the last statement of a body: a list, with `-point -> count`), or for a
`return` what it returned. The value a statement ends in comes from `_values_of(frame.run)`, all
values of it. A top-level `return` (also `return x if c`) ends the script: `_trace_returned`.
Breakpoints (`/run` mode `break`, see `breakStart`) use the same statements: `breakTargets` finds the
statements on the asked line (of a body, or a top-level statement), and the script runs again from
the top by a runner task (`breakRunner`), each statement under a trace made to break
(`_trace_new(true)`). Before a statement runs, `_code_break(code, stmts)` marks the statements to
stop in front of in its code; `_break_set(0)` arms them. A task of that trace that comes to a marked
`OP_STMT` parks (`break_at`, `src/trace.rs`); `_break_wait()` waits for that, `_break_stopped()` gives
`[task, run, body, statement, depth, kind, values]` and `_break_stack()` its stack: kind `end` at
the end of a body (statement one more than it has: `_code_break` takes that for a breakpoint at
its end, `breakArmEnd`), `return` at a return, values what it returns; stepping stops at those only
for functions (`_code_trace`'s `ends`). Mode `step` (`breakStep`) sets
how it goes on, `_break_set(1)` into: any next statement, `_break_set(2, depth)` over: the next one at
that depth or less, `_break_set(3, depth)` out: less (the depth counts the traced frames), then
`_break_resume()`; the breakpoints stay armed. `/run` mode `break` with `fresh` (Re-run with a
breakpoint) restarts first, as mode `restart` does. The statement before a constructor seals its object is
quiet (`_code_trace`'s last argument): stepping never stops there. Only one task is stopped at a time.
