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

Known limitation: mutable values are not snapshotted yet. Re-running a statement that mutates
something (`counts[w] += 1`) repeats the mutation on the same object; press Restart.

Files: `server.tl` splits the script into statements, runs and caches them and serves the
page; `index.html` is the CodeMirror 6 editor (loaded from esm.sh, pinned by an import map).
