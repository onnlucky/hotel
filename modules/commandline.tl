# the interactive hotel repl, started when running `tl` without arguments
# - line editing, history (~/.tlhistory)
# - tab completion of names, module members and methods, showing their docs
# - commands: /help /modules /doc /vars /quit
# without a terminal (`echo "1 + 1" | tl`) it runs its input the same way, see piped

# get current cursor position
cursorPosition = term ->
    term.write(27, "[6n")
    len = term.find("R")
    size = term.readString(len)[3:-2].split(";")
    return Number(size[2]), Number(size[1])

# TODO listen for signal WINCH

term = io.stdin
interactive = term.isTTY

# the terminal as the line editor needs it: every key as it is typed, and marks around what is pasted
rawTerminal = ->
    term.setRaw
    term.write(termkeys.PASTE_ON)
# and as it was, for the code that runs
restoreTerminal = ->
    term.write(termkeys.PASTE_OFF)
    term.restore

rawTerminal() if interactive
# what was typed and failed is no failure of tl, nor is a task it started
_set_exitcode(0) if interactive

prompt = "> "
var $left = ""
var $right = ""
var $running = true
var $last = { cursor=0, lines=0 }
# the line changed since it was shown: it is shown again once all input there is has been handled
var $dirty = false

# show the line being edited, over what was shown of it before
writeLine = prompt, left, right ->
    $dirty = false
    columns = term.measure
    width = { columns > 0 }: columns
            {             }: 80
    cursor, column = termkeys.position(left, width, 0, prompt.size)
    lines, end = termkeys.position(right, width, cursor, column)

    buf = Buffer.new
    # to the first line, and clear what is there
    if $last.cursor > 0: buf.write(27, "[$($last.cursor)A")
    buf.write("\r", 27, "[J", prompt, left, right)
    # after a line that is just full the cursor only goes to the next one with one more character
    if end == 0: buf.write(" \r", 27, "[K")
    # move cursor back up to cursor position line and col
    if lines - cursor > 0: buf.write(27, "[$(lines - cursor)A")
    buf.write(27, "[$(column + 1)G")
    $last = {{cursor,lines}}
    term.write(buf)

# write text below the line being edited, then redraw the prompt and line
showBelow = text ->
    down = $last.lines - $last.cursor
    if down > 0: term.write(27, "[$(down)B")
    term.write("\r\n", text.replace("\n", "\r\n"), "\r\n")
    $last = { cursor=0, lines=0 }
    writeLine prompt, $left, $right

var externalenv = {}
var env = true

# evaluate code in the repl's scope, without keeping its definitions; used for completion
evalQuiet = code ->
    frame = code.eval(frame=env, externalenv)
    frame.run

var session = latelink.Session({})

# evaluate code, keep its definitions, and print its value if it has one
evalPrint = code ->
    res, frame = session.run(code, env)
    env = frame
    if not frame.allStored and isDefined(res) and res != null: print(toString(res))

# the text of an error, also of one whose own toString throws
errorText = e -> try(toString(e), repr(e))

runcode = code ->
    restoreTerminal()
    print ""
    (
        catch: e -> print "error: $(errorText(e))"
        evalPrint(code)
    )
    term.write(" ") # seems needed to flush print's and such
    rawTerminal()

# ---- documentation and names, shared with the live editor (modules/completion.tl) ----

loadDocs = -> completion.loadDocs()
findDoc = keys -> completion.findDoc(keys)
docKeysFor = base, v, name -> completion.docKeysFor(base, v, name)
firstLine = key -> completion.firstLine(key)
isIdent = s -> completion.isIdent(s)
keywords = completion.keywords
moduleNames = -> completion.moduleNames()
memberNames = v -> completion.memberNames(v)

# names defined in this repl session
userNames = ->
    res = List.mutable
    if isFrame(env):
        var $i = 0
        while $i < env.size:
            $i += 1
            v, name = env.get($i)
            if name: res.add(toString(name))
    Object.keys(externalenv).each: k -> res.add(toString(k))
    res

topNames = ->
    seen = Map.mutable
    add = n -> seen[toString(n)] = true
    userNames().each(add)
    completion.globalNames().each(add)
    moduleNames().each(add)
    keywords.each(add)
    seen.keys.filter(isIdent)

# resolve "a.b.c" to a value, only following plain object fields, never calling methods
resolvePath = path ->
    parts = path.split(".")
    var $v = try(evalQuiet(parts[1]))
    if not isDefined($v): return undefined
    parts[2:].each: p ->
        if not isObject($v): return undefined
        if not Object.has($v, p): return undefined
        $v = Object.get($v, p)
    $v

isNamespace = v -> isObject(v) or try(repr(v).startsWith("<Class@"))

# a short description of a name: signature, docs, members
describe = full, base, v, name, maxlines ->
    key = findDoc(docKeysFor(base, v, name))
    out = List.mutable
    sig = completion.docSig(key)
    from = { key and key != full }: "   ($key)"
           {                     }: ""
    out.add(full + sig + from)
    if key:
        lines = completion.docText(key)
        lines[:maxlines].each: l -> out.add("  " + l)
        if lines.size > maxlines: out.add("  ... (/doc $full for more)")
    # show what is inside namespaces like modules and classes
    value = { base and isObject(v) and Object.has(v, name) }: Object.get(v, name)
            { not base                                     }: try(resolvePath(name))
            {                                              }: undefined
    if isDefined(value) and isNamespace(value):
        ms = memberNames(value).filter(m -> m != "call" and m != "class" and not m.startsWith("_")).sort
        if ms.size > 0: out.add("  members: " + ms.join(", "))
    if not key and out.size == 1: out.add("  (no documentation)")
    out.join("\n")

# ---- completion ----

pathRe = Regex("[A-Za-z_\$@][A-Za-z0-9_\$@]*(\\.[A-Za-z0-9_\$@]*)*\$")
strRe = Regex("\"[^\"\$]*\"\\.[A-Za-z0-9_\$@]*\$")
numRe = Regex("[0-9][0-9_]*\\.[A-Za-z_][A-Za-z0-9_]*\$")
commandNames = ["/help", "/modules", "/doc ", "/vars", "/quit"]

commonPrefix = names ->
    if names.size == 0: return ""
    var $p = names[1]
    names.each: n ->
        while not n.startsWith($p): $p = $p[:-2]
    $p

pad = s, n -> s + " ".times(max(0, n - s.size))

# list candidates with their signature and first doc line
listCandidates = cands, base, v ->
    width, height = term.measure
    shown = cands[:40]
    keys = shown.map(c -> findDoc(docKeysFor(base, v, c)))
    heads = List.mutable
    shown.each: c, at ->
        heads.add(c + completion.docSig(keys[at]))
    namew = min(30, heads.toList.map(h -> h.size).max)
    lines = List.mutable
    heads.toList.each: h, at ->
        line = "  " + pad(h, namew) + "  " + firstLine(keys[at])
        lines.add(line[:width - 1].trim)
    more = cands.size - shown.size
    if more > 0: lines.add("  ... and $more more")
    lines.toList.join("\n")

# replace the text being completed (the last `partial.size` characters of $left) by `full`
insertCompletion = partial, full ->
    $left = $left[:-(partial.size + 1)] + full

completeLine = ->
    catch: e -> showBelow("completion error: $(errorText(e))")
    line = $left

    # commands
    if line.startsWith("/") and not line.find(" "):
        cands = commandNames.filter(c -> c.startsWith(line))
        if cands.size == 1: $left = cands[1]
        if cands.size > 1: $left = commonPrefix(cands); showBelow(cands.join("  ")); return
        writeLine prompt, $left, $right
        return

    # find the expression being completed: `"str".par`, `10.par`, `a.b.par` or `par`
    var $base = null
    var $value = null
    var $partial = ""
    sm = strRe.match(line)
    nm = numRe.match(line)
    pm = pathRe.match(line)
    { sm }:
        $partial = sm.main[sm.main.find("\".", backward=true) + 2:]
        $base = "String"
        $value = ""
    { nm }:
        dot = nm.main.find(".")
        $partial = nm.main[dot + 1:]
        $base = "Number"
        $value = 0
    { pm }:
        token = pm.main
        dot = token.find(".", backward=true)
        $partial = token
        if dot:
            $base = token[:dot - 1]
            $partial = token[dot + 1:]
            $value = resolvePath($base)
        if dot and not isDefined($value):
            term.write(7)
            return
    {    }:
        term.write(7)
        return

    names = { $base }: memberNames($value)
            {       }: topNames()
    hidden = n -> (n.startsWith("_") and not $partial.startsWith("_")) or ($partial.size == 0 and (n == "call" or n == "class"))
    cands = names.filter(n -> n.startsWith($partial) and not hidden(n)).sort
    full = n ->
        if $base: return "$($base).$n"
        n

    if cands.size == 0:
        term.write(7)
        return
    if cands.size == 1:
        insertCompletion($partial, cands[1])
        showBelow(describe(full(cands[1]), $base, $value, cands[1], 6))
        return
    common = commonPrefix(cands)
    insertCompletion($partial, common)
    showBelow(listCandidates(cands, $base, $value))

# ---- commands ----

helpText = """
hotel repl: type an expression and press enter, its value is printed.

  /help            this help
  /modules         list modules; they load on first use, e.g. io.File("x").readString
  /doc <name>      documentation, e.g. /doc String.split  /doc io.run  /doc map
  /vars            names defined in this session
  /quit            leave (or ctrl-d)
  tab              complete: pri<tab>  io.F<tab>  "abc".sp<tab>  10.ti<tab>
  up/down          history (shared, in ~/.tlhistory)

syntax basics:
  x = 42                     immutable binding;  var n = 0; n += 1 for mutable
  "sum: \$x \$(x + 1)"         string interpolation;  'no \$x here' has none
  [1, 2, 3]  [a=1, b=2]      List and Map, 1-based: xs[1], xs[-1], xs[2:3] (inclusive)
  {x=1, y=2}                 Object;  Map.mutable, List.mutable, Set() are mutable
  f = a, b -> a + b          function;  f(1, 2) or f 1, 2;  obj.method needs no ()
  xs.map(x -> x * 2)         pass a function, or a block:  xs.each: x -> print x
  if x > 1: print "big"      one-line if;  also: print "big" if x > 1
  r = { x == 1 }: "one"      guards, the multi-way if (prefer over else-if chains)
      {        }: "other"
  loop: / while c: / 10.times: / 1.to(5): i -> ...    with break and continue
  try(expr, fallback)        catch: e -> ...   throw "msg"   assert x > 0
  class P(x): double = -> x * 2              value class;  mutable class C(var n=0): ... for mutable, local t = 1 no field
  print xs, p                print and "\$xs" write what toString gives: [1, 2] Point(x=1, y=2)
"""

modulesText = ->
    loadDocs()
    mods = moduleNames()
    out = List.mutable
    out.add("modules (use them by name, they load on first use):")
    mods.each: m -> out.add("  " + pad(m, 12) + firstLine(findDoc([m])))
    out.add("")
    out.add("built in: String List Map Object MutableMap MutableList Set Buffer Bytes Regex Task Number")
    out.add("explore with tab or /doc, e.g.  io.<tab>  or  /doc io")
    out.toList.join("\n")

varsText = ->
    names = userNames()
    if names.size == 0: return "no names defined yet"
    lines = names.map: n ->
        v = try(evalQuiet(n))
        r = try(repr(v)) or "?"
        line = "  " + n + " = " + r
        line[:100]
    lines.join("\n")

docCommand = arg ->
    if arg.size == 0: return "usage: /doc <name>, e.g. /doc String.split, /doc io, /doc map"
    loadDocs()
    dot = arg.find(".", backward=true)
    if dot:
        base = arg[:dot - 1]
        found = try(resolvePath(base))
        v = { isDefined(found) }: found
            {                  }: null
        return describe(arg, base, v, arg[dot + 1:], 1000)
    text = describe(arg, null, null, arg, 1000)
    if not text.endsWith("(no documentation)"): return text
    # search for methods with that name
    matches = completion.docKeys().filter(k -> k.endsWith(".$arg")).sort
    if matches.size == 0: return text
    "'$arg' is documented for:\n" + matches.map(k -> "  " + pad(k + completion.docSig(k), 30) + "  " + firstLine(k)).join("\n")

# do a command, returns the text to show, if any
commandText = line ->
    parts = line[2:].split(" ", limit=2)
    name = parts[1]
    arg = (parts[2] or "").trim
    { name == "help" or name == "h" or name == "?" }: helpText
    { name == "modules" or name == "m"              }: modulesText()
    { name == "doc" or name == "d"                  }: docCommand(arg)
    { name == "vars" or name == "v"                 }: varsText()
    { name == "quit" or name == "exit" or name == "q" }: $running = false; null
    {                                                }: "unknown command: /$name (try /help)"

runCommand = line ->
    out = (
        catch: e -> return "error: $(errorText(e))"
        commandText(line)
    )
    restoreTerminal()
    print ""
    if out: print out
    term.write(" ")
    rawTerminal()

# ---- history ----

older = List.mutable
newer = List.mutable
HIST = _io_getenv("HOME") + "/.tlhistory"
readSharedHistory = ->
    history = try(io.File(HIST).readString.split("\n", keepempty=false, trim=true))
    if not history: return
    older.clear
    older.cat(history)
addHistory = line ->
    readSharedHistory()
    newer.clear
    older.add(line.trim)
    history = older.toList[-100:]
    content = history.join("\n") + "\n"
    io.File(HIST).write(content)

# ---- line editor ----

editor = {
    setLine = line ->
        $left = line
        $right = ""
        $dirty = true
    moveup = ->
        if newer.size == 0: readSharedHistory()
        if older.size == 0: return
        newer.add($left + $right)
        this.setLine(older.remove(-1), $left.size)
    movedown = ->
        if newer.size == 0: return
        older.add($left + $right)
        this.setLine(newer.remove(-1), $left.size)

    moveleft = ->
        if $left.size == 0: return
        $right = $left[-1:] + $right
        $left = $left[:-2]
        $dirty = true
    moveright = ->
        if $right.size == 0: return
        $left = $left + $right[:1]
        $right = $right[2:]
        $dirty = true
    movelineend = ->
        $left = $left + $right
        $right = ""
        $dirty = true
    movelinestart = ->
        $right = $left + $right
        $left = ""
        $dirty = true
    deleteleft = ->
        if $left.size == 0: return
        $left = $left[:-2]
        $dirty = true
    deleteright = ->
        if $right.size == 0: return
        $right = $right[2:]
        $dirty = true
    input = str ->
        $left += str
        $dirty = true
    complete = ->
        writeLine(prompt, $left, $right) if $dirty
        completeLine()
    newline = ->
        line = $left + $right
        # shown as typed, with the cursor at its end
        if $dirty or $right.size > 0: writeLine prompt, line, ""
        if line.trim.size > 0: addHistory(line)
        { line.trim.startsWith("/") }: runCommand(line.trim)
        {                           }: runcode(line)
        $last = { cursor=0, lines=0 }
        if $running: this.setLine("")
}

writeLine(prompt, $left, $right) if interactive

# ---- input that is not typed ----

# run all of stdin as if it was typed, a statement at a time (one can have more lines, as a block
# does), without prompt, line editor and history. An error is printed and the rest still runs, but
# then tl exits with 1
piped = ->
    text = term.readString
    lines = text.split("\n", trim=false, keepempty=true)
    first = lines.find(l -> parsehint.isCode(l))
    if not first: return
    # indented as a whole: one piece, its first statement sets the column
    pieces = { parsehint.startsStatement(lines[first]) }: parsehint.statementsOf(text)
             {                                         }: [{from=first, text=lines[first:].join("\n")}]
    pieces.each: piece ->
        if not $running: break
        catch: e ->
            _set_exitcode(1)
            wrong = try(parsehint.explain(piece.text), null)
            msg = { wrong                               }: wrong.label
                  { isObject(e) and isDefined(e?msg) }: e.msg
                  {                                     }: e
            line = { wrong }: wrong.line
                   {       }: 1
            print "error: $msg\n  line $(piece.from + line - 1): $(piece.text.split("\n", trim=false, keepempty=true)[line].trim)"
            continue
        { piece.text.startsWith("/") }: out = commandText(piece.text.trim); print out if out
        {                            }: evalPrint(piece.text)
    null

# TODO make more generic, and have it work over telnet oid?
commandline = env ->
    externalenv = env or {}
    session = latelink.Session(externalenv)
    if not interactive: return piped()
    catch: e -> restoreTerminal(); throw e
    var $pasting = false
    var $rest = Bytes() # the start of a character or escape sequence, until its other bytes arrive
    while $running:
        inbuf = Buffer.new
        waiting = time()
        len = term.readInto(inbuf)
        if len == 0: break
        # the rest of an escape sequence arrives at once, so this was the escape key
        late = time() - waiting > 1
        if late and $rest.size > 0 and $rest[1] == 27 and not $pasting: $rest = Bytes()
        bytes = $rest + inbuf.read
        # all of a paste is read before its first line runs: the terminal drops what it still has then
        if $pasting and not late and not bytes.find(termkeys.PASTE_END):
            $rest = bytes
            continue
        var $at = 1
        while $running and $at <= bytes.size:
            key, after, text = termkeys.next(bytes, $at)
            if key == null: break
            $at = after
            if key == "paste":
                $pasting = true
                if not bytes[$at:].find(termkeys.PASTE_END): break
            { key == "text"      }: editor.input(text)
            { key == "enter"     }: editor.newline
            { key == "pasted"    }: $pasting = false
            { key == "tab" and $pasting }: editor.input("    ")
            { key == "tab"       }: editor.complete
            { key == "backspace" }: editor.deleteleft
            { key == "delete"    }: editor.deleteright
            { key == "left"      }: editor.moveleft
            { key == "right"     }: editor.moveright
            { key == "up"        }: editor.moveup
            { key == "down"      }: editor.movedown
            { key == "home"      }: editor.movelinestart
            { key == "end"       }: editor.movelineend
            { key == "quit"      }: $running = false
        $rest = bytes[$at:]
        writeLine(prompt, $left, $right) if $dirty

    restoreTerminal()
    term.write("\n")
    null
