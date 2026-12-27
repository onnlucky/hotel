# hotel live editor: runs a script top-level statement by statement, keeps the result of each,
# and serves a CodeMirror page (index.html) that shows those values next to the code.
#
# usage: tl --editor [script.tl] [port]       (or: tl modules/live/server.tl [script.tl] [port])
#        tl --editor dir [port]               the files in a directory
#        tl --editor 9000                     the scratch file on port 9000
# then open the url it prints. Without a script it edits a scratch file, ~/.tlscratch.tl, which
# is saved as you type and can be saved under a name with "Save as".
#
# Every statement runs in its own Task with a quota and a recursion limit, so endless loops and
# endless recursion are stopped and shown, instead of hanging the editor. The frame after each
# statement is cached; editing a statement re-runs it from the frame of the statement above.
# Each statement's Task has an undo journal (src/journal.rs) that records the var slots, MutableLists
# and MutableMaps it changes; before a statement runs again, the journals of it and the statements
# below it are undone, newest first, so `m[k] += 1` does not count twice.
#
# Inside functions and blocks, the value of each statement is traced: for every body the first
# three and the last three runs are kept (see "tracing" below), and the page picks which shows.

QUOTA = 15_000_000 # calls one statement may make before it is stopped
TIME = 0.5         # seconds one statement may run before it is stopped (waiting for io does not count)
EXTRA_TIME = 5     # extra seconds granted when the user clicks "add 5 seconds" (mode "moreQuota")
# the quota and time statements run with now (null quota means unlimited, time-only)
var $quota = QUOTA
var $time = TIME
DEPTH = 10_000    # how deep one statement may recurse
PREVIEW = 40      # max characters of a value preview
CHILDREN = 500    # max children listed when inspecting a value

# args: [file] [port]; a lone number is the port: tl --editor 9000
fileArg = args.get(1, null) and not Number(args[1]) and args[1]
portArg = { fileArg }: args.get(2, null)
          {         }: args.get(1, null)
port = (portArg and Number(portArg)) or 8017
var $port = port # the one it listens on, set at the end

# io.chdir is per task, and new tasks inherit it; it also makes the working directory absolute
io.chdir(".")
cwd = (
    dir = Task.locals.cwd
    { dir.endsWith("/.") }: dir[:-3]
    {                    }: dir
)
absolute = p -> { p.startsWith("/") }: filestore.clean(p)
                {                   }: filestore.clean("$cwd/$p")

# a path as the user would like to read it: relative to where tl was started, if inside it
shown = p ->
    if p.startsWith("$cwd/"): return p[cwd.size + 2:]
    return p

# directory of this file, to find index.html
here = (
    file, fn, line = Task.stacktrace.get(1)
    dirname(absolute(file))
)

# ---- splitting a script into top-level statements ----

# startsStatement, isCode and statementsOf are in modules/parsehint.tl
startsStatement = line -> parsehint.startsStatement(line)
isCode = line -> parsehint.isCode(line)
statementsOf = source -> parsehint.statementsOf(source)

# the index of the statement that contains line, or the one above it
statementAt = statements, line ->
    var $at = 0
    statements.each: s, n ->
        if s.from > line: break
        $at = n
    $at

# ---- previews and inspection of values ----
# A preview is a value on one line, written as hotel code where it can be, depth first: strings
# quoted, collections as their literals. A mutable collection starts with a *: *[1, 2] is a
# MutableList, *[|1|] a MutableSet, *[a=1] a MutableMap. What does not fit in PREVIEW characters
# is cut off with ..., and then the preview starts with the size of the value: (250) "Once upon
# a ..., (1000) *[1, 2, 3, ... A collection inside itself shows as <circular>. A traced mutable
# value shows its contents now; when it changed after it was traced, it starts with ~: ~*[1, 2].
# Objects that have a toString of their own show what it gives (see customText), functions their
# name and parameters.

TOSTRING_QUOTA = 20_000 # calls a toString may make for a preview

# natives of the vm the live editor needs; undefined when it is older
vmNative = name -> _env.get(name)
sameFn = vmNative("_same")
same = (a(=undefined), b(=undefined) ->
    { isDefined(sameFn) }: sameFn(a, b)
    {                    }: a == b)
# undefined cannot be stored: the editor keeps this in its place (a statement's value, a traced
# value), which shows as undefined
# or, when it is known why there is no value, one with that: msg `no index 0, a list starts at 1` and
# stack where it came from, as an error value has them (see isErrorValue)
NOVALUE_MARK = List.mutable # by identity: no value of a script has it
NOVALUE = {novalue=NOVALUE_MARK}
isNovalue = v(=undefined) -> isObject(v) and Object.has(v, "novalue") and same(Object.get(v, "novalue"), NOVALUE_MARK)
causeFn = vmNative("_undefined_cause")
storable = v(=undefined) ->
    if isDefined(v): return v
    if isUndefined(causeFn): return NOVALUE
    msg, stack = causeFn(v)
    { msg }: {novalue=NOVALUE_MARK, msg=msg, stack=stack}
    {     }: NOVALUE
unkept = v(=undefined) -> bool(isNovalue(v), undefined, v)
# why a kept value (see storable) is undefined, else null
causeOf = kept(=undefined) -> { isNovalue(kept) and Object.has(kept, "msg") }: kept.msg
                              {                                             }: null

versionFn = vmNative("_mutable_version")
mutableVersion = v(=undefined) -> { isDefined(versionFn) }: versionFn(v)
                                  {                       }: null
readOnlyFn = vmNative("_journal_readonly")
readOnlyNow = -> isDefined(readOnlyFn) and readOnlyFn()
READ_ONLY = isDefined(readOnlyFn)

isMutable = v(=undefined) -> isMutableList(v) or isMutableMap(v) or isMutableSet(v) or _type_name(v) == "Image" or _type_name(v) == "Canvas"
                              or _type_name(v) == "MutableBytes" or _type_name(v) == "WeakMap" or _type_name(v) == "WeakValueMap"
isBytesValue = v(=undefined) -> _type_name(v) == "Bytes" or _type_name(v) == "MutableBytes"
# an object of a mutable class shows with a *, like a mutable collection: *Counter(count=1)
isMutableObjectFn = vmNative("isMutableObject")
mutableMark = v(=undefined) -> { isDefined(isMutableObjectFn) and isMutableObjectFn(v) }: "*"
                               {                                                     }: ""

# a value another task holds the lock of (it is in a call on it, a method, a loop over it): any call
# on it would wait until that ends, so it shows as its kind with a lock, 🔒<MutableList>, without
# its contents and without calling it (a field read is a call too)
lockedFn = vmNative("_locked_by_other")
isLocked = v(=undefined) -> isDefined(lockedFn) and isDefined(v) and lockedFn(v)
# the editor's own tasks (answering the page, previews, inspecting, hovers) read a locked value
# without waiting (see _peek_locks): the tasks of the script holding it may be paused (at a
# breakpoint); it shows as 🔒*Fork(n=1, holder=1). A task that does not peek (a script's print)
# shows it as 🔒<*Fork>, without calling it
peekFn = vmNative("_peek_locks")
peek = -> if isDefined(peekFn): peekFn(true)
peeking = -> isDefined(peekFn) and (was = peekFn(true)
                                    peekFn(was)
                                    was)
blocked = v(=undefined) -> isLocked(v) and not peeking()
LOCK = "\u{1F512}\u{FE0E}"
lockedText = v -> "$LOCK<$(mutableMark(v) + _type_name(v))>"

keyText = k ->
    if isName(k): return k
    return preview(k, 20)

# [key, value] pairs inside a value, at most max, without calling any of its methods
children = v(=undefined), most ->
    max = most or CHILDREN
    res = List.mutable
    if blocked(v): return res
    { isList(v) or isMutableList(v) or isSet(v) or isMutableSet(v) }:
        v.each: x, n ->
            if n > max: break
            res.add([n, x])
    { isMap(v) or isMutableMap(v) }:
        v.each: k, x ->
            if res.size >= max: break
            res.add([k, x])
    { isObject(v) }:
        Object.each(v): k, x ->
            if res.size >= max: break
            if k != "class": res.add([k, x])
    {}:
        _fields_of(v).each: kv -> res.add(kv)
    res

# how a container is written: open, close, and if it shows keys
shapeOf = v(=undefined) ->
    { isList(v)          }: return "[", "]", false
    { isMutableList(v)   }: return "*[", "]", false
    { isSet(v)           }: return "[|", "|]", false
    { isMutableSet(v)    }: return "*[|", "|]", false
    { isMap(v)           }: return "[", "]", true
    { isMutableMap(v)    }: return "*[", "]", true
    { isObject(v)        }: return "{", "}", true
    { _fields_of(v).size > 0 }: return mutableMark(v) + _type_name(v) + "(", ")", true
    { }: return null

isContainer = v(=undefined) -> isDefined(v) and v != null and not isNovalue(v) and not blocked(v) and shapeOf(v) != null

# the size a cut preview starts with: of strings and collections
sizeOf = v(=undefined) ->
    if blocked(v): return null
    if isString(v) or isList(v) or isMutableList(v) or isSet(v) or isMutableSet(v): return v.size
    if isMap(v) or isMutableMap(v): return v.size
    if isBytesValue(v): return v.size
    null

# what toString of an object (or a value of a user class) gives, when it has one of its own, or
# null. It runs read-only (see _journal_new): it may only change values it makes itself, not print
# or do other effects, and gets TOSTRING_QUOTA calls; when it fails the preview shows the fields.
# Only its first line shows (Error has the stack after it)
hasOwnToString = v ->
    if try(_names_of(v).has("toString"), false): return true
    if not isObject(v): return false
    # not `.class`, which calls a class that has a call, like Error
    var $c = try(Object.get(v, "class"), null)
    var $d = 0
    while isObject($c) and $d < 5:
        if try(_names_of($c).has("toString"), false): return true
        $c = try(Object.get($c, "class"), null)
        $d += 1
    false

customText = v(=undefined) ->
    if not READ_ONLY or blocked(v): return null
    if not hasOwnToString(v): return null
    # not traced: its runs are not of the statement
    t = Task.new(TOSTRING_QUOTA, depth=200, journal=_env["_journal_new"](readonly=true), trace=null)
    t.run(-> peek(); v.toString)
    s = try(t.value, null)
    if not isString(s): return null
    at = s.find("\n")
    if at: return s[:at - 1]
    s

# a function: its name and parameters, add(a, b(=1)), or (x -> …) when it has no name
paramText = p ->
    name = { p.size > 2 and p[3] }: "&" + p[1]
           {                    }: p[1]
    { p.size > 3 and p[4]         }: "$name(=…)"   # undefined, or an expression the function evaluates
    { p.size > 1 and p[2] != null }: "$name(=$(preview(p[2], 20)))"
    {                             }: name

fnText = v(=undefined) ->
    if same(v, scriptPrint): return "print(…)"
    if same(v, scriptShow): return "show(…)"
    if _type_name(v) == "Native":
        r = repr(v)
        at = r.find(": ")
        if at: return r[at + 2:-2] + "(…)"
        return "<native>"
    params = try(v.args, []).map(paramText).join(", ")
    name = try(v.name, null)
    if name: return "$name($params)"
    "($params -> …)"

# <Kind@0x1234 more> as <Kind more>: the address says nothing to the script
withoutAddress = r ->
    if not r.startsWith("<"): return r
    at = r.find("@0x")
    if not at: return r
    var $end = at + 3
    while $end <= r.size and isHexChar(r[$end]): $end += 1
    rest = r[$end:]
    if rest.startsWith(": "): rest = " " + rest[3:]
    r[:at - 1] + rest

isHexChar = c -> (c >= '0' and c <= '9') or (c >= 'a' and c <= 'f')

# a value that is not a collection, as text
atomText = v(=undefined), limit ->
    { isUndefined(v) or isNovalue(v) }: return "undefined"
    { v == null      }: return "null"
    { isString(v)    }:
        # a long string is cut anyway, do not quote all of it
        { v.size > limit * 2 }: return repr(v[:limit * 2])[:-2]
        {                    }: return repr(v)
    { isNumber(v)    }: return repr(v)
    { isFunction(v) or _type_name(v) == "Native" }: return fnText(v)
    r = try(repr(v), "<$(_type_name(v))>")
    { r.startsWith("<Class@") }: return "class " + withoutAddress(r)[8:-2]
    { _type_name(v) == "Buffer" }: return "<Buffer $(v.size) bytes>"
    { _type_name(v) == "MutableBytes" }: return "*" + r
    {}: return withoutAddress(r)

# values that may have a toString of their own: objects and values of classes of the script (not
# built in values like Bool, they have a toString too)
userObjectFn = vmNative("_is_user_object")
mayHaveToString = x(=undefined) ->
    if isObject(x): return true
    isDefined(userObjectFn) and userObjectFn(x)

# a value on one line in at most PREVIEW (or max) characters (see above); changed: starts with ~
preview = v(=undefined), max(=null), changed(=null) ->
    if isNovalue(v): return "undefined"
    limit = max or PREVIEW
    out = List.mutable
    var $size = 0
    var $cut = false
    path = List.mutable # the collections being written, to tell one inside itself
    # add s if it fits; a string, or a value on its own, gets cut to what fits; false once full
    put = s, cuttable ->
        if $cut: return false
        if $size + s.size <= limit:
            out.add(s)
            $size += s.size
            return true
        room = limit - $size
        if (cuttable or out.isEmpty) and room > 0: out.add(s[:room])
        $cut = true
        false
    walk = x(=undefined) ->
        if $cut: return
        if isLocked(x):
            if not peeking(): return put(lockedText(x), false)
            if not put(LOCK, false): return
        if mayHaveToString(x):
            custom = customText(x)
            if custom: return put(custom, true)
        open, close, keyed = shapeOf(x)
        # a regex or a match cut to the room left (their toString(width)), on its own never to less
        # than 10 characters of its pattern or of what it matched, even past limit
        if _type_name(x) == "Match" or _type_name(x) == "Regex":
            s = x.toString(limit - $size)
            if out.isEmpty: out.add(s); $size += s.size; return true
            if not s.endsWith("...>"): return put(s, false)
            # inside a collection a cut one ends the preview, with one "..."
            put(s[:-5], true)
            $cut = true
            return false
        if not open: return put(atomText(x, limit), isString(x))
        if path.any(p -> same(p, x)): return put("<circular>", false)
        if not put(open, false): return
        path.add(x)
        kids = children(x, limit // 2 + 1)
        kids.each: kv, n ->
            if n > 1 and not put(", ", false): break
            if keyed and not put(keyText(kv[1]) + "=", false): break
            walk(kv[2])
            if $cut: break
        path.remove(path.size)
        # the empty map is [=]
        if kids.isEmpty and (isMap(x) or isMutableMap(x)) and not put("=", false): return
        put(close, false)
    walk(v)
    mark = { changed }: "~"
           {         }: ""
    if not $cut: return mark + out.join
    n = sizeOf(v)
    size = { isNumber(n) }: "($n) "
           {             }: ""
    size + mark + out.join + "..."

# an Image or Canvas, the page draws it; how many commands a Canvas had, by id
DRAWINGS = [|"Image", "Canvas"|]
isDrawing = v(=undefined) -> isDefined(v) and v != null and DRAWINGS.has(_type_name(v))
drawnUpto = Map.mutable

# values that can be inspected get an id, the page asks for their children by id
handles = Map.mutable
var $nextId = 0
register = v(=undefined) ->
    if not isContainer(v): return null
    $nextId += 1
    handles[$nextId] = v
    $nextId

# every value a statement produced gets an id too, so it can be copied; a Canvas also keeps how
# many commands it had then (version, else now), to draw it as it was (see drawing)
keep = v(=undefined), version ->
    $nextId += 1
    handles[$nextId] = storable(v)
    if isDrawing(v): drawnUpto[$nextId] = { isNumber(version) }: version
                                          {                   }: mutableVersion(v)
    $nextId

# the drawing of the value with req.id as json: an Image as it is now ({width, height, rgba}, see
# Image.toJSON), a Canvas as it was when it was kept (see keep), after upto commands: in the browser
# build the page draws it itself ({canvas, upto, width, height}, see hotel.js showCanvas), the native
# tl sends it as an Image
drawing = req ->
    v = unkept(handles.get(req?id))
    if not isDrawing(v): return json.toString({error="not a drawing"})
    if _type_name(v) == "Image": return v.toJSON
    upto = drawnUpto.get(req.id, null)
    if system.platform != "web": return _canvas_image(v, upto).toJSON
    json.toString({canvas=_canvas_handle(v), upto=upto, width=v.width, height=v.height})

# whether v is an Error / DeadlockError value carrying a StackTrace (caught or from task.result)
isErrorValue = v(=undefined) ->
    if not isObject(v): return false
    if isList(v?cycle) and v.cycle.size > 0: return true
    s = try(v?stack, null)
    if not s or not isNumber(try(s.size, null)) or s.size == 0: return false
    isString(v?msg)

inspect = req ->
    v = unkept(handles[req.id])
    if isUndefined(v): return {children=[]}
    # previews only call code of the script read-only (see customText), and can be many, so they get
    # a quota like any statement
    t = Task.new(QUOTA)
    t.run(-> peek(); children(v).map(kv -> {key=keyText(kv[1]), value=preview(kv[2]), id=register(kv[2]), errVal=isErrorValue(kv[2])}))
    {children=t.value}

# ---- copying values: as text, as hotel code, or as json ----

# what a name is made of
isWordChar = c -> (c >= 'a' and c <= 'z') or (c >= 'A' and c <= 'Z') or (c >= '0' and c <= '9') or c == '_' or c == '$'
isName = s ->
    if not isString(s) or s.size == 0: return false
    if s[1] >= '0' and s[1] <= '9': return false
    var $ok = true
    s.each: c -> if not isWordChar(c): $ok = false
    $ok

MAX_COPY_DEPTH = 100

# the [key, value] pairs of a map-like value, all of them
entries = v(=undefined) ->
    res = List.mutable
    { isObject(v) }: Object.each(v): k, x -> if k != "class": res.add([k, x])
    { isMap(v) or isMutableMap(v) }: v.each: k, x -> res.add([k, x])
    {}: _fields_of(v).each: kv -> res.add(kv)
    res.toList

# a value as hotel source code; maps with keys that are not strings become [key, value] pairs
hotelCode = v(=undefined), depth ->
    if depth > MAX_COPY_DEPTH: Error("value too deep to copy").throw
    code = x -> hotelCode(x, depth + 1)
    { isUndefined(v) }: return "undefined"
    { v == null      }: return "null"
    { isNumber(v)    }: return repr(v)
    { isList(v)      }: return "[" + v.map(code).join(", ") + "]"
    { isMutableList(v) }: return "[" + v.toList.map(code).join(", ") + "]"
    { isSet(v)       }: return "[|" + v.toList.map(code).join(", ") + "|]"
    { isObject(v)    }: return "{" + entries(v).map(kv -> kv[1] + "=" + code(kv[2])).join(", ") + "}"
    { isMap(v) or isMutableMap(v) }:
        es = entries(v)
        if es.size == 0: return "[=]"
        if es.find(kv -> not isString(kv[1])): return "[" + es.map(kv -> "[" + code(kv[1]) + ", " + code(kv[2]) + "]").join(", ") + "]"
        key = k -> { isName(k) }: k
                   {           }: repr(k)
        return "[" + es.map(kv -> key(kv[1]) + "=" + code(kv[2])).join(", ") + "]"
    { _fields_of(v).size > 0 }: return _type_name(v) + "(" + _fields_of(v).map(kv -> code(kv[2])).join(", ") + ")"
    {}: return repr(v)

# a value json can write: user objects become objects of their fields, keys become strings
jsonable = v(=undefined), depth ->
    if depth > MAX_COPY_DEPTH: Error("value too deep to copy").throw
    plain = x -> jsonable(x, depth + 1)
    { isUndefined(v) }: return null
    { v == null or isString(v) or isNumber(v) or isBool(v) }: return v
    { isList(v) or isMutableList(v) or isSet(v) or isMutableSet(v) }:
        items = List.mutable
        v.each: x -> items.add(plain(x))
        return items.toList
    { isObject(v) or isMap(v) or isMutableMap(v) or _fields_of(v).size > 0 }:
        res = Map.mutable
        entries(v).each: kv ->
            key = { isString(kv[1]) }: kv[1]
                  {                 }: toString(kv[1])
            res[key] = plain(kv[2])
        return res
    {}: return toString(v)

# req: {id, format}: format "text" (strings as they are, other values as hotel code), "hotel" or "json"
copy = req ->
    if not handles.has(req.id): return {error="that value is gone, it ran again since"}
    v = unkept(handles[req.id])
    t = Task.new(QUOTA, depth=DEPTH)
    t.run(->
        peek()
        text = { req?format == "json"  }: json.toString(jsonable(v, 0))
               { req?format == "hotel" }: hotelCode(v, 0)
               { isString(v)           }: v
               {                       }: hotelCode(v, 0)
        text
    )
    catch: e -> return {error=messageOf(e)}
    {text=t.value}

# ---- tracing: the values inside functions and blocks ----
# The compiler puts an OP_STMT before each statement, and a task with a trace (src/trace.rs) records
# the runs of the bodies registered with _code_trace: per statement the point its value shows at.
# analyze walks the parse tree of a statement for its bodies (functions, blocks, guards, ( ) scopes,
# classes), their statements and the points those show at; compileStatement registers the code of
# each body. A run keeps the values of its points and the runs of the bodies inside it; the first
# three and the last three runs of a body are kept, so a block inside a function shows what it did
# in that call of the function. Bodies and points are numbered across all statements; each
# statement keeps where its own are.

var $traceId = 0
newTraceId = -> $traceId += 1

# the points that only show an error: of a statement that has no value of its own (see addSite)
ERROR_ONLY = Map.mutable

# what the VM records of the value of a statement (see _code_trace)
TRACE_FIRST = 1
TRACE_VALUES = 2 # all values (`a, b = f()`, a body that ends in `f()` returning `1, 2`)
TRACE_RETURN = 3 # what a return in it returns

# the first position in a parse tree, looking inside everything
firstPos = t ->
    var $lo = null
    visit = t ->
        { isList(t) }: t.each: x -> visit(x)
        { isObject(t) }:
            if isNumber(t?pos) and ($lo == null or t.pos < $lo): $lo = t.pos
            Object.each(t): k, v -> visit(v)
        {}: null
    visit(t)
    $lo

# statements whose value is not traced: definitions, guards, loops and other calls with a block
# (the statements inside them are), multiple assignment (it would lose all but the first value)
# and the control flow names; and print, which shows what it printed instead (see printing)
NOT_TRACED = [|"break", "continue", "goto", "return", "print"|]

# an assert: `assert x` or `assert(x, "why")`; one that passes shows a check, as at the top level
isAssertCall = t -> isObject(t) and t?type == "call" and isObject(t?target) and t.target?type == "ref" and t.target?name == "assert"

# a call of the global print: `print x` or `print(x)`
isPrintCall = t -> isObject(t) and t?type == "call" and isObject(t?target) and t.target?type == "ref" and t.target?name == "print"

# whether the statement defines a name of its own called print (a parameter, an assignment), so
# its print calls are not those of the global print
definesPrint = t ->
    { isList(t) }: t.each: x -> if definesPrint(x): return true
    { isObject(t) }:
        if t?name == "print" and t?type != "ref": return true
        Object.each(t): k, v -> if (isList(v) or isObject(v)) and definesPrint(v): return true
    {}: null
    false

# whether frame has a name (a statement above defined it)
frameHas = frame, name ->
    if not isFrame(frame): return false
    var $i = 0
    while $i < frame.size:
        $i += 1
        v, n = frame.get($i)
        if n and toString(n) == name: return true
    false

# the names (fields, elements) that `[a, {{x}}, ..rest]` in the targets of an assignment or in the
# parameters of a function assign, in order, as the compiler has them (patternLeaves there)
leavesOf = ts(=null) ->
    out = List.mutable
    walk = t ->
        { isList(t) }: t.each: x -> walk(x)
        { not isObject(t) }: out.add(t)
        { t?type == "patternarg" }: walk(t.pattern)
        { t?type == "optional" }: walk(t.part)
        { t?type == "listpattern" }: walk(t.items)
        { t?type == "mappattern" }: t.map.each: e -> walk(e.v)
        { t?type == "objectpattern" }: t.fields.each: e -> walk(e?names or e.v)
        { t?type == "rest" and not t?name }: null
        {}: out.add(t)
    walk(ts or [])
    out.toList
isAssignedName = t -> isObject(t) and (t?type == "local" or t?type == "newvar" or t?type == "rest")

traceKind = stm ->
    if not isObject(stm): return "whole"
    t = stm?type
    { t == "assign" }:
        v = stm?value
        if v == null: return null
        if isObject(v) and (v?type == "function" or v?type == "block" or v?type == "class"): return null
        return "value"
    # all values of a multiple assignment are kept (TRACE_VALUES)
    { t == "multiassign" }: return "multi"
    { t == "guards" or t == "function" or t == "block" or t == "class" }: return null
    { t == "ref" and NOT_TRACED.has(stm.name) }: return null
    { t == "call" and stm.target?type == "ref" and NOT_TRACED.has(stm.target.name) }:
        if stm.target.name == "return" and (stm?args or []).size >= 1 and not stm.args.find(a -> a?n): return "return"
        return null
    { (t == "call" or t == "method" or t == "safemethod") and stm?block }: return null
    {}: return "whole"

# whether the value of an assignment is written out as it is: a literal, a name, a list, map or
# object of those, or a function, block or class (passive until called). Such an assignment shows
# no value of its own, only when hovered; one that calls something or has an operator does
passiveValue = t ->
    { isList(t) }: t.each: x -> if not passiveValue(x): return false
    { isObject(t) }:
        ty = t?type
        { ty == "string" or ty == "ref" or ty == "function" or ty == "block" or ty == "class" }: return true
        { not ty or ty == "list" or ty == "set" or ty == "map" or ty == "object" }: # an entry of a map has no type
            Object.each(t): k, v -> if not passiveValue(v): return false
        {}: return false
    {}: null
    true

# whether a statement is an assignment of a passive value (see passiveValue)
passiveAssign = stm -> isObject(stm) and stm?type == "assign" and stm?value != null and passiveValue(stm.value)

# analyze the parse tree of the statement text: returns the bodies (id -> {line, col, pos, inline,
# parent, names, stmts, params}) and points (id -> {line, col, end, name, hidden, param, passive,
# print, ret, multi, assert}) it has, the print site of the statement itself (when it ends in a
# print call, or null), the print sites of its top-level statements, and whether it shows all
# values of its last statement (`f()` returning `1, 2`). Lines are 1-based in text, cols 0-based, a
# point shows its value at the end of line `end`, pos is where the code of a body starts, parent
# is the enclosing body or 0. names are the names a body defines ([{name, line, col}], its
# parameters and assignments), for completion; a point that assigns a name has that name. stmts
# are the statements of a body as the compiler emits an OP_STMT for each: [value point, mode,
# error point, print site] (see _code_trace, 0 for none), params [[name, point]] its parameters
# (not `this.x` fields). Hidden points are not shown, they only keep the value of a name: a
# parameter, or a function or class assigned inside a body (its definition shows no value); those
# of parameters are marked param. A passive point is an assignment of a passive value
# (passiveAssign). A print site is a point of a print call, the first in a statement (not when
# print is a name of the script: prev is the frame of the statements above)
analyze = text, ast, prev ->
    trackPrint = not frameHas(prev, "print") and not definesPrint(ast)
    starts = List.mutable(0) # offset where each line starts
    text.each: c, n -> if c == '\n': starts.add(n)
    lineOf = pos ->
        var $line = 1
        while $line < starts.size and starts[$line + 1] <= pos: $line += 1
        $line
    bodies = Map.mutable
    points = Map.mutable
    var $parent = 0 # the body being analyzed
    textLines = text.split("\n", trim=false, keepempty=true)
    # the line and column of the guard whose body starts at pos, when the body is on lines of its
    # own (`{ c }:`, the body below it), else null: the position of a guard is where its body starts
    # (see the grammar), the guard is the line above it that is not blank or a comment
    guardHead = pos ->
        var $line = lineOf(pos)
        if text[starts[$line] + 1:pos].trim.size > 0: return null
        while $line > 1:
            $line -= 1
            l = textLines.get($line, "")
            if l.trim.size == 0 or l.trim.startsWith("#"): continue
            var $col = 0
            while $col < l.size and (l[$col + 1] == ' ' or l[$col + 1] == '\t'): $col += 1
            return [$line, $col]
        null

    # first and last position in a statement, not looking inside the bodies it contains
    span = stm ->
        var $lo = null
        var $hi = null
        visit = t ->
            { isList(t) }: t.each: x -> visit(x)
            { isObject(t) }:
                if isNumber(t?pos):
                    if $lo == null or t.pos < $lo: $lo = t.pos
                    if $hi == null or t.pos > $hi: $hi = t.pos
                ty = t?type
                if ty == "function" or ty == "block" or ty == "scope" or ty == "guards" or ty == "class": return
                Object.each(t): k, v -> visit(v)
            {}: null
        visit(stm)
        return $lo, $hi

    # a name the body being analyzed defines at pos
    addName = name, pos ->
        if $parent == 0 or not isString(name) or not isNumber(pos): return
        bodies[$parent].names.add({name=name, line=lineOf(pos), col=pos - starts[lineOf(pos)]})

    # a hidden point, keeping the value of a name
    hiddenPoint = name, pos, param ->
        id = newTraceId()
        points[id] = {line=lineOf(pos), col=pos - starts[lineOf(pos)], end=lineOf(pos), name=name, hidden=true, param=param or false}
        id

    # the name an assignment defines: `x = ..` and `var x = ..`, not `o.x = ..` or `x += ..`
    assignedName = stm ->
        if not isObject(stm) or stm?type != "assign": return null
        to = stm?to
        if isObject(to) and (to?type == "local" or to?type == "newvar"): return to
        null

    var walk = null
    var $site = null # the first print site of the statement being walked, not inside its bodies

    # whether a class body returns (outside the functions and classes in it): the compiler then runs
    # it in a ( ) scope of its own, which the inner classes do not see (see the compiler's class)
    hasReturn = node ->
        { isList(node)                                     }: node.any(n -> hasReturn(n))
        { not isObject(node)                               }: false
        { node?type == "function" or node?type == "class" }: false
        { node?type == "ref" and node?name == "return"     }: true
        {                                                  }: Object.values(node).any(n -> hasReturn(n))
    isCallTo = stm, name -> stm?type == "call" and isObject(stm?target) and stm.target?type == "ref" and stm.target?name == name
    # what a statement of a class body is, as the compiler splits it: "outer" a method or a static,
    # which do not run in the constructor and see the scope around the class; "inner" an inner
    # class; "extend"; "own" a function or class the constructor keeps (`var f = ->`, `local f =
    # ->`), not kept in a hidden point (reading a member that holds a function calls it); else null,
    # a statement of the constructor, traced as any other. Only "outer" and "inner" are no
    # statements of the constructor (they get no OP_STMT)
    classPart = stm ->
        if not isObject(stm): return null
        v = stm?value
        fn = isObject(v) and (v?type == "function" or v?type == "block" or v?type == "class")
        { stm?type == "assign" and stm.to?type == "local" and v?type == "function" }: "outer"
        { stm?type == "assign" and stm.to?type == "local" and v?type == "class"    }: "inner"
        { isCallTo(stm, "static") or isCallTo(stm, "class")                         }: "outer"
        { isCallTo(stm, "extend")                                                   }: "extend"
        { stm?type == "assign" and fn                                               }: "own"
        {                                                                           }: null

    # where an error that unwinds a run of the body shows: the statement it was in, at the point of
    # its value; a statement that has no value (a loop, a call with a block, a multiple assignment)
    # gets a point of its own, for errors only
    var $stmPoint = null # the point traceStatement made for the statement, if any
    addSite = stm, fallback ->
        at = firstPos(stm) or fallback
        if not isNumber(at): return 0
        if $stmPoint: return $stmPoint
        lo, hi = span(stm)
        from = lo or at
        point = newTraceId()
        points[point] = {line=lineOf(from), col=from - starts[lineOf(from)], end=lineOf(hi or from), name=null, hidden=false, errorOnly=true}
        ERROR_ONLY[point] = true
        point

    # the point of the value of a statement and what is recorded there: [point, mode], [0, 0] for none
    traceStatement = stm, fallback, all ->
        $stmPoint = null
        kind = traceKind(stm)
        to = assignedName(stm)
        if to: addName(to.name, to?pos)
        if isObject(stm) and stm?type == "multiassign":
            leavesOf(stm?multi).each: t -> if isAssignedName(t): addName(t.name, t?pos)
        if not kind:
            # a function or class defined in the body: its value kept in a hidden point
            if to and isNumber(to?pos) and stm?value != null: return [hiddenPoint(to.name, to.pos), TRACE_FIRST]
            return [0, 0]
        var lo, var hi = span(stm)
        if lo == null:
            if not fallback: return [0, 0]
            lo = fallback; hi = fallback
        id = newTraceId()
        name = { to and kind == "value" }: to.name
               {                       }: null
        line = lineOf(lo); col = lo - starts[lineOf(lo)]; end = lineOf(hi)
        points[id] = {line=line, col=col, end=end, name=name, hidden=false, passive=kind == "value" and passiveAssign(stm), assert=isAssertCall(stm)}
        $stmPoint = id
        # every value returned shows (see placeReturn)
        if kind == "return":
            points[id] = Object.set(points[id], {ret=stm.args.size})
            return [id, TRACE_RETURN]
        # `a, b = f()`: all values f gives, which pass on to the names (the names in multi, see place)
        if kind == "multi":
            points[id] = Object.set(points[id], {multi=leavesOf(stm?multi).map(t -> (isAssignedName(t) and t.name) or null).toList})
            return [id, TRACE_VALUES]
        if all: return [id, TRACE_VALUES]
        [id, TRACE_FIRST]

    # the body of a function, block, guard, ( ) scope or class: its statements (see analyze); those
    # in a guard often have no position (a plain string), they get the position of the guard. In a
    # class (cls) the body is the constructor, its methods and statics are bodies of the body around
    # the class, the scope they see
    traceBody = body, pos, guard, function, params, cls(=null) ->
        if not isList(body) or body.size == 0 or not isNumber(pos): return walk(body)
        id = newTraceId()
        firstLine = (
            lo, hi = span(body[1])
            { lo != null }: lineOf(lo)
            {           }: lineOf(pos)
        )
        # a guard with its body below it shows on the line of the guard, as a block does
        head = guard and guardHead(pos)
        bodies[id] = { head }: {line=head[1], col=head[2], pos=pos, function=false, inline=false, parent=$parent, names=List.mutable, stmts=List.mutable, params=List.mutable}
                     {      }: {line=lineOf(pos), col=pos - starts[lineOf(pos)], pos=pos, function=function or false, cls=cls or false, inline=firstLine == lineOf(pos), parent=$parent, names=List.mutable, stmts=List.mutable, params=List.mutable}
        outer = $parent
        $parent = id
        # the parameters (not `this.x` fields), kept in hidden points
        leavesOf(params).each: p ->
            if not isObject(p) or p?type == "field" or not isString(p?name) or not isNumber(p?pos): continue
            addName(p.name, p.pos)
            bodies[id].params.add([p.name, hiddenPoint(p.name, p.pos, true)])
        # an inner class sees the constructor's run, unless the constructor runs in a scope of its own
        innerParent = { cls and hasReturn(body) }: outer
                      {                         }: id
        site = $site
        body.each: stm, n ->
            $site = null
            part = cls and classPart(stm)
            { part }:
                # a part of a class that is no statement of the constructor: only what is inside it
                # is analyzed, with the parent of the scope it is compiled in
                $parent = { part == "outer" }: outer
                          { part == "inner" }: innerParent
                          {                 }: id
                walk(stm)
                $parent = id
                if part == "outer" or part == "inner": continue
                $stmPoint = null
                err = { part == "extend" }: addSite(stm, null)
                      {                  }: 0
                at = stmStart(stm, null)
                bodies[id].stmts.add([0, 0, err, $site or 0, at[1], at[2]])
            {}:
                # the value a body ends in is what it returns, maybe several values (a call of a
                # function that does `return 1, 2`): all are kept. A constructor returns its object
                last = not cls and n == body.size and traceKind(stm) == "whole"
                walk(stm)
                value = traceStatement(stm, guard and pos, last)
                # the last statement of a function: its value is what the function returns
                p = function and not cls and n == body.size and value[1] != 0 and points.get(value[1], null)
                if p and not p.hidden and not p?assert and not p?ret: points[value[1]] = Object.set(p, {returns=true})
                err = addSite(stm, guard and pos)
                at = stmStart(stm, guard and pos)
                # one with no value of its own (`xs.each: ...`, an `if` with a block): what the
                # function returns shows on the empty line below its body, if there is one
                below = function and not cls and n == body.size and value[1] == 0 and returnBelow(bodies[id], at[1])
                rec = { below }: [below, TRACE_VALUES]
                      {       }: value
                bodies[id].stmts.add([rec[1], rec[2], err, $site or 0, at[1], at[2]])
        # a constructor that does not run in a scope of its own has one more: where it seals the object
        if cls and not hasReturn(body): bodies[id].stmts.add([0, 0, 0, 0, null, null])
        $site = site
        $parent = outer
        null

    # a point on the empty line right below body b, the last statement of it starting on line
    # first, for what it returns (returns, after: see the page); null when the line there is not empty
    returnBelow = b, first ->
        if b.inline or not first: return null
        end = bodyEnd(textLines, b.line)
        if end < first or end >= textLines.size or textLines[end + 1].trim.size > 0: return null
        indent = indentOf(textLines[first])
        id = newTraceId()
        points[id] = {line=end + 1, col=indent, end=end + 1, name=null, hidden=false, returns=true, after=true}
        id

    # where a statement starts: [line, pos], [null, null] when it has no position
    stmStart = stm, fallback ->
        lo, _ = span(stm)
        at = lo or firstPos(stm) or fallback
        { isNumber(at) }: [lineOf(at), at]
        {              }: [null, null]

    # a print site: the point that shows what a print call printed (see printing)
    printSite = t ->
        pos = t.target?pos
        if not isNumber(pos): return null
        lo, hi = span(t)
        id = newTraceId()
        points[id] = {line=lineOf(pos), col=pos - starts[lineOf(pos)], end=lineOf(hi or pos), name=null, hidden=false, print=true}
        id

    # walk every field of t, but skip one
    walkFields = t, skip ->
        Object.each(t): k, v ->
            if k != skip and (isList(v) or isObject(v)): walk(v)

    walk = t ->
        if isList(t):
            t.each: x -> walk(x)
            return
        if not isObject(t): return
        ty = t?type
        if ty == "function" or ty == "block" or ty == "scope":
            walkFields(t, "body")
            return traceBody(t.body, t?pos, false, ty == "function", t?as)
        # the body of a class is its constructor, traced as a function (see traceBody)
        if ty == "class":
            walkFields(t, "body")
            return traceBody(t?body, t?pos, false, true, t?as, true)
        if ty == "guards":
            t.guards.each: g ->
                walkFields(g, "body")
                traceBody(g.body, g?pos, true, false, null)
            return
        if trackPrint and isPrintCall(t):
            site = printSite(t)
            if site and not $site: $site = site
        walkFields(t, null)

    # the statements of the statement itself: only their print sites; its value is what it returns
    top = List.mutable
    tops = List.mutable # where the statements of the statement itself start: [line, pos]
    ast.body.each: stm ->
        $site = null
        walk(stm)
        top.add($site or 0)
        tops.add(stmStart(stm, null))
    lastStm = ast.body.get(-1, null)
    statementSite = { trackPrint and isPrintCall(lastStm) and top.size > 0 and top[-1] != 0 }: top[-1]
    kind = traceKind(lastStm)
    all = (kind == "whole" or kind == "multi") and not (trackPrint and isPrintCall(lastStm))
    return bodies, points, statementSite, top.toList, all, tops.toList

# the args of a constructor run with a new object, to focus on a constructor (see focusRerun)
CONSTRUCTOR_ARGS = _env.get("_constructor_args", null)
traceSeqFn = _env["_trace_seq"]
traceValueFn = _env["_trace_value"]

# trace the code of each body of a compiled statement (see _code_trace), found by where it starts
# and how many statements it has (a class that returns has its statements in a scope of their own,
# where its constructor starts); the code of the statement itself only for its print sites
# Returns the code of each body: a MutableMap id -> code, 0 -> the code of the statement itself
registerCodes = module, bodies, top ->
    found = Map.mutable
    codes = _module_codes(module)
    codes.each: c ->
        if c[4] and top and c[3] == top.size:
            _code_trace(c[1], null, null, null, null, top, null)
            found[0] = c[1]
    bodies.each: id, b ->
        var $code = null
        codes.each: c -> if not c[4] and c[2] == b.pos and c[3] == b.stmts.size: $code = c[1]
        if not $code: continue
        s = b.stmts.toList
        # the statement analyze adds for the one before a constructor seals its object has no line
        quiet = List.mutable()
        s.each: x, i -> if x[5] == null: quiet.add(i)
        # stepping stops at the end of a function, before it returns (not of a block or class)
        ends = (b?function or false) and not (b?cls or false)
        if _code_trace($code, id, s.map(x -> x[1]).toList, s.map(x -> x[2]).toList, s.map(x -> x[3]).toList, s.map(x -> x[4]).toList, b.params.toList, quiet.toList, ends):
            found[id] = $code
    found

# undo journals: each statement records the var slots, MutableLists and MutableMaps it changes (see
# runStatement); a tl without them restarts the script instead (see runUpTo)
JOURNALS = isDefined(_env.get("_journal_new"))
JOURNAL_TASKS = isDefined(_env.get("_journal_tasks"))
JOURNAL_LIMIT_PAUSE = isDefined(_env.get("_journal_limit_pause"))
var $limitPaused = null
newJournal = -> { JOURNALS }: _env["_journal_new"]()
abortJournal = journal ->
    if not JOURNAL_TASKS or not journal: return 0
    _env["_journal_abort"](journal)
tasksOf = journal ->
    if not JOURNAL_TASKS or not journal: return null
    ts = _env["_journal_tasks"](journal)
    if ts.size <= 1: return null
    spawned = ts.size - 1
    running = ts[2:].count(t -> not t.isDone)
    {started=spawned, running=running}
undo = res ->
    if $limitPaused and res?journal and $limitPaused.journal == res.journal:
        _trace_stop($limitPaused.trace)
        $limitPaused = null
    if JOURNALS and res?journal:
        if abortJournal(res.journal) > 0:
            # let aborted tasks unwind and release any locks before undoing
            2.times: Task.yield
        _env["_journal_undo"](res.journal)
    if res?defined: LINKS.undo(res.defined, res.closed)
cancelLimitPaused = ->
    if not $limitPaused: return
    p = $limitPaused
    $limitPaused = null
    _trace_stop(p.trace)
    { cache.size > 0 and cache[-1]?journal == p.journal }: undo(cache.pop)
    {}: undo({journal=p.journal})

# outside effects (files, sockets, commands, time; see io.effect) are recorded on a tape, and a
# statement that runs again replays them instead of doing them again; random numbers are drawn
# again the same, as undoing a journal rewinds them. Restart starts a new tape, so it reads and
# draws fresh. The page marks statements whose values come from replayed io or random numbers.
TAPES = isDefined(_env.get("_tape_new"))
var $tape = { TAPES }: _env["_tape_new"]()
newTape = ->
    if not TAPES: return
    $tape = _env["_tape_new"]()
    _env["_random_seed"]()
# what a statement's values depend on from earlier runs: {replayed, random} or null; replayed
# effects, and random numbers when the statement ran before (since a restart), as they then are
# the numbers that earlier run drew
effectsOf = journal, rerun ->
    if not TAPES or not journal: return null
    e = _env["_journal_stats"](journal)
    random = { rerun }: e.random
             {       }: 0
    if e.replayed == 0 and random == 0: return null
    {replayed=e.replayed, random=random}

# loaded modules are not the script's to undo: undoing the statement that first used a module
# must not unload it
if JOURNALS:
    modules = _env.get("_modules")
    if isDefined(modules): _env["_journal_exempt"](modules)

# ---- printing: what the script prints is kept, not written to the terminal ----
# Each statement keeps what it printed, in order: a log of entries {seq, site, text}, one per call
# of print; seq numbers all entries in the order they were printed, site is the print point of the
# call (null for print passed as a value, `xs.each(print)`). Inside a function or block the entry
# is also the traced value of its site, so the site shows what it printed in the picked run.
# All logs, in the order of the statements, are the output of the script (/prints).
PRINT_HEAD = 5_000 # a statement keeps the first and last this many lines of what it printed
PRINT_SHOW = 2_000 # lines /prints sends, around the one asked for
# [log of the statement running now or null, last seq]; not journaled, undoing a statement
# drops its log instead
PRINTING = List.mutable(null, 0)

# sites: site -> [calls, first seq, last seq], of all calls, also those not kept
newPrintLog = ->
    log = {head=List.mutable, tail=List.mutable(List.mutable), dropped=List.mutable(0), sites=Map.mutable}
    if JOURNALS:
        exempt = _env["_journal_exempt"]
        exempt(log.head); exempt(log.tail); exempt(log.dropped); exempt(log.tail[1]); exempt(log.sites)
    log

addPrint = log, entry ->
    if entry.site:
        had = log.sites.get(entry.site, null)
        log.sites[entry.site] = { had }: [had[1] + 1, had[2], entry.seq]
                                {     }: [1, entry.seq, entry.seq]
    if log.head.size < PRINT_HEAD: return log.head.add(entry)
    tail = log.tail[1]
    tail.add(entry)
    # keep the last PRINT_HEAD; dropping half a full tail at once keeps adding cheap
    if tail.size >= PRINT_HEAD * 2:
        rest = tail.toList[PRINT_HEAD + 1:].mutable
        if JOURNALS: _env["_journal_exempt"](rest)
        log.tail[1] = rest
        log.dropped[1] += PRINT_HEAD

# the entries of a log: [entries, how many were dropped between the head and the tail]
printsOf = log ->
    if not log: return [], 0
    return log.head.toList + log.tail[1].toList, log.dropped[1]

# what print writes: its values as text, between sep, after begin, and end; like the native print,
# named options that are null or false write nothing
printText = values, named ->
    textOf = (v -> { v }: "$v"
                   {   }: "")
    sep = textOf(named.get("sep", " "))
    textOf(named.get("begin", "")) + values.map(v(=undefined) -> "$v").join(sep) + textOf(named.get("end", "\n"))

# print values; run is the traced run of the body the call is in, site its print point (or null),
# named the args of the call (for sep, begin and end)
printed = run, site, values, named ->
    # a toString run for a preview may not print (see customText)
    if readOnlyNow(): Error("cannot print while read-only").throw
    text = printText(values, named)
    log = PRINTING[1]
    # outside the run of a statement (a task it started, still running): the terminal
    if not log: return print(text, end="")
    PRINTING[2] += 1
    # one entry is one call, the trailing newline (of end) is not part of it
    line = { text.endsWith("\n") }: text[:-2]
           {                     }: text
    path, kept = keepRuns(run)
    entry = {seq=PRINTING[2], site=site, text=line, path=path, kept=kept}
    addPrint(log, entry)
    if run and site: traceValueFn(run, site, entry)
    null

# the runs a print ran in, so the page can show that run: keeps the run and the runs it is in
# (besides the first three and last three, see summarize). Returns the path, [[body, n]]
# from the top (n of a top body counts in this statement), and if all of it is kept
PRINT_RUNS = 200 # runs that printed kept per body (and per run of the body it is in)
# (all = true keeps them past that, for the frames of an error)
keepRuns = run, all ->
    path = List.mutable
    var $kept = true
    var $r = run
    while $r and isMutableList($r) and $r.size >= 6:
        r = $r
        path.add([r[5], r[3]])
        runs = r[6]
        if not runs[8]: runs[8] = Map.mutable
        { runs[8].has(r[3]) }: null
        { all or runs[8].size < PRINT_RUNS }: runs[8][r[3]] = r
        {}: $kept = false
        $r = r[4]
    return path.toList.reverse, $kept and path.size > 0

# a printed line as a value is shown: on one line, clipped
printPreview = text ->
    line = text.replace("\n", "⏎")
    { line.size <= PREVIEW }: line
    {                      }: line[:PREVIEW - 3] + "..."


# print in the script: the run the code calling it is in and the print site of the statement it is
# at, as the VM traces it (_trace_here; null at the top level, and for print passed as a value
# when that statement has no print call of its own)
# takes undefined, as print does: its arguments are only in args
scriptPrint = ->
    here = _trace_here()
    run = here and here[1]
    site = here and here[2]
    printed(run, site, args.slice, args)

# ---- show: open an inspector (or canvas graphic) for values shown in a statement ----
SHOW_MAX = 200
SHOWING = List.mutable(null)

newShowLog = ->
    log = {items=List.mutable, dropped=List.mutable(0)}
    if JOURNALS:
        exempt = _env["_journal_exempt"]
        exempt(log.items); exempt(log.dropped)
    log

scriptShow = ->
    if readOnlyNow(): Error("cannot show while read-only").throw
    log = SHOWING[1]
    if not log:
        text = printText(args.slice, args)
        return print(text, end="")
    if log.items.size >= SHOW_MAX:
        log.dropped[1] += 1
        return null
    n = args.size
    { n == 0 }:
        log.items.add({multi=false, val=storable(null), ver=null})
    { n == 1 }:
        v = args.get(1)
        log.items.add({multi=false, val=storable(v), ver=mutableVersion(v)})
    {}:
        vs = List.mutable
        var $i = 0
        while $i < n:
            $i += 1
            vs.add(storable(args.get($i)))
        log.items.add({multi=true, val=vs.toList, ver=null})
    null

summarizeShows = log ->
    if not log or log.items.size == 0: return null
    out = List.mutable
    log.items.each: e ->
        if e.multi:
            previews = e.val.map(x -> preview(unkept(x)))
            out.add({value=previews.join(", "), id=keep(e.val), open=true, errVal=false, drawing=false})
        else:
            v = unkept(e.val)
            out.add({value=preview(v), id=keep(v, e.ver), open=isContainer(v), errVal=isErrorValue(v), drawing=isDrawing(v)})
    {items=out.toList, dropped=log.dropped[1]}

TRACE_ENV = {print=scriptPrint, show=scriptShow}

# globals of the script are those of String.eval: the boot environment (_env), else a module,
# which evaluating its name loads; looked up once
moduleCache = Map.mutable
if JOURNALS: _env["_journal_exempt"](moduleCache)
resolveModule = name ->
    known = moduleCache.get(name)
    if isDefined(known): return known
    catch: e -> return undefined
    v = name.eval
    if isDefined(v): moduleCache[name] = v
    v

# ---- modules next to the script ----
# As with plain tl, an unknown name is first looked for as a file next to the script (or next to the module that
# uses it). These are apart from the modules the editor itself uses, so editing modules/json.tl does not change the
# json of the editor. They run as a statement does: in a task with a quota, with the tape. A file with changes that
# are not saved is loaded as it is in the editor ($unsaved). When one changed, all are loaded again, and all
# statements run again, with the same tape.
MODULE_TIME = 2 # seconds one may take to load
localModules = Map.mutable # path -> {source, value} or {source, error}, value null while it loads
if JOURNALS: _env["_journal_exempt"](localModules)
var $unsaved = [=] # path -> text
localSource = file ->
    { $unsaved.has(file)     }: $unsaved[file]
    { io.Path(file).isFile }: io.File(file).readString
    {                        }: null
# the file for a name, or null; not io, which every program has loaded, nor the script itself
localFile = name, dir ->
    file = "$dir/$name.tl"
    if name == "io" or file == $file: return null
    { $unsaved.has(file) or io.Path(file).isFile }: file
    {                                            }: null
loadLocal = name, file ->
    had = localModules.get(file, null)
    if had:
        if had?error: throw Error(had.error)
        if had.value == null: throw Error("module '$name' uses a module that uses '$name'")
        return unkept(had.value)
    text = localSource(file)
    localModules[file] = {source=text, value=null}
    dir = dirname(file)
    t = Task.new(QUOTA, depth=DEPTH, tape=$tape, time=MODULE_TIME)
    $current = t
    catch: e ->
        msg = messageOf(e)
        parsed = parseErrorAt(msg)
        said = "cannot load '$name': " + (
            { parsed }: "$(parsed[1]) on line $(parsed[2].line) of $(filename(file))"
            {        }: msg)
        # out of time, or aborted: the next time it can go better
        { isLimit(msg) }: localModules.del(file)
        {              }: localModules[file] = {source=text, error=said}
        throw Error(said)
    t.run(-> compiler.load(text, name=file, (n -> lookupFrom(n, dir))).run())
    v = t.value
    localModules[file] = {source=text, value=storable(v)}
    v
# a name for code in dir that nothing around it defines
lookupFrom = n, dir ->
    { isDefined(Object.get(TRACE_ENV, n)) }: return Object.get(TRACE_ENV, n)
    { isDefined(_env[n])                  }: return _env[n]
    {}: null
    file = localFile(n, dir)
    { file }: loadLocal(n, file)
    {      }: resolveModule(n)
localsChanged = -> localModules.any(file, m -> m.source != localSource(file))

# if analyzing fails, run the statement without tracing
tryAnalyze = text, ast, prev ->
    catch: e ->
        print "live: cannot trace this statement: $(messageOf(e))"
        return Map.mutable, Map.mutable, null, null, false, []
    analyze(text, ast, prev)

# the functions and classes that still see the names defined below them, as in a file (see
# modules/latelink.tl)
LINKS = latelink.Links(false)
if JOURNALS: [LINKS.open, LINKS.wanted].each: m -> _env["_journal_exempt"](m)

# add the result of the next statement to the cache, with defined and closed: what undoing it needs
addResult = res ->
    if not res.link:
        cache.add(res)
        return
    prev = { cache.size > 0 }: cache[-1].frame
           {                }: true
    closed = LINKS.use(res.link)
    # (one that failed has the frame before it)
    defined = LINKS.define(res.link, res.frame, prev)
    cache.add(Object.set(res, {defined=defined, closed=closed}))

# the names defined below statement n that it sees, for code compiled in its place (see focusRerun)
forwardOf = n ->
    if n > cache.size or not cache[n]?defined or not cache[n].defined.opened: return latelink.NO_NAMES
    id = cache[n].link.id
    names = Map.mutable
    var $n = n + 1
    while $n <= cache.size:
        res = cache[$n]
        $n += 1
        if not res?defined: continue
        replaced = res.defined.replaced
        if res.closed.any(d -> d.id == id) or (replaced and replaced.id == id): break
        res.defined.names.each: name, v -> names[name] = v
    names.toMap

# compile a statement with tracing, on top of frame prev: returns frame, bodies, points, the
# print site of the statement itself (see analyze), whether it is a passive assignment, the name of
# its module, the module and whether it shows all values of its last statement: each compiled
# statement is a module of its own, `<live:N>`, so the frames of an error tell which statement they
# are in (see errorFrames); place gets the parts of an error that names a line (see saidAt)
var $moduleId = 0
compileStatement = text, prev, forward(=latelink.NO_NAMES), place(=null) ->
    ast = compiler.parse(text)
    name = latelink.definedName(ast) # before analyze adds to it
    bodies, points, site, top, all, tops = tryAnalyze(text, ast, prev)
    $moduleId += 1
    module = "<live:$($moduleId)>"
    lookup = n ->
        { n == "test" and isTest(text) }: scriptTest
        {                              }: lookupFrom(n, dirOf())
    loaded, link = latelink.load(text, ast, name, prev, module, lookup, forward, place)
    codes = registerCodes(loaded.module, bodies, top)
    frame = loaded.frame(link=prev)
    return frame, bodies, points, site, ast.body.size == 1 and passiveAssign(ast.body[1]), module, loaded.module, all, codes, tops, link

# whether mutable value v changed since it had version (see _mutable_version)
changedSince = v(=undefined), version -> isNumber(version) and isMutable(v) and version != mutableVersion(v)

# the runs a statement recorded (MutableMap body -> runs), with previews:
# [{body, count, runs=[{n, values=[{point, value, id, open}], children=<the same, for the bodies inside>}]}]
# n is the run number: 1, 2, 3, count - 2, count - 1 and count, and those kept besides (keepRuns)
summarize = all ->
    if not all: return []
    res = List.mutable
    all.each: body, runs ->
        count = runs[1]
        kept = List.mutable
        # runs kept as they printed or threw (see keepRuns, tlTraceUnwind), or are on the stack of an error
        printed = runs.get(8, null)
        extra = (printed and printed.keys.sort.toList) or []
        wanted = [1, 2, 3, count - 2, count - 1, count] + extra
        wanted.each: n ->
            if n < 1 or n > count or kept.find(k -> k.n == n): continue
            run = { printed and printed.has(n) }: printed[n]
                  { n == count     }: runs[7]
                  { n == count - 1 }: runs[6]
                  { n == count - 2 }: runs[5]
                  { n <= 3         }: runs[n + 1]
                  {                }: null
            if not run: continue
            shown = List.mutable
            run[1].each: key, x ->
                # several values are kept as a list, with -point -> how many (see src/trace.rs)
                if key < 0 and isNumber(x): continue
                v = { key < 0 }: x[1]
                    {         }: x
                # a mutable value shows its contents now, marked when it changed after it was traced
                versions = run.get(8, null)
                recorded = (versions and key > 0 and versions.get(key, null)) or null
                { key > 0 and isNumber(run[1].get(-key, null)) }:
                    previews = x.map(e, n -> preview(e, null, changedSince(e, recorded and recorded[n])))
                    shown.add({point=key, value=previews.join(", "), values=previews, id=keep(x), open=true})
                {}: shown.add({point=key.abs, value=preview(v, null, changedSince(v, recorded)), id=keep(v, recorded), open=isContainer(v), errVal=isErrorValue(v), cause=causeOf(storable(v))})
            # the errors that unwound the run, at the statements that threw them (or passed them on),
            # [error, origin, only]: only for a statement without a value of its own (see addSite)
            errors = Map.mutable
            (run.get(9, null) or Map.mutable).each: point, entry ->
                errors[point] = [entry[1], entry[2], ERROR_ONLY.has(point)]
            # the run threw when an error stopped one of its statements (one that has a value caught
            # it: `try(f(), 0)`); a statement without a value of its own (a loop, `if`) shows it only
            # where it was thrown, else the block inside it shows it
            var $threw = false
            errors.each: point, e ->
                if run[1].has(point) or run[1].has(-point): continue
                $threw = true
                if e[3] and not e[2]: continue
                shown.add({point=point, value=errorText(e[1], e[2]), id=keep(e[1]), open=false, error=true, origin=e[2]})
            threw = $threw
            kept.add({n=n, seq=run.get(7, null), values=shown.toList, children=summarize(run[2]), threw=threw})
        res.add({body=body, count=count, runs=kept.toList})
    res.toList

# what a failing assert shows, `✗ 3 == 2`: the values its error has below the line with its code, then
# its message
explainAssert = msg ->
    lines = msg.split("\n", trim=true, keepempty=false)
    shown = { lines.size > 1                   }: lines[2:].join("  ")
            { lines[1].endsWith("(undefined)") }: "undefined"
            { lines[1].endsWith(")") and lines[1].find("(undefined: ") }: "undefined: " + lines[1].split("(undefined: ")[-1][:-2]
            {                                  }: "false"
    "✗ " + shown

# the text of an error, as a statement that failed shows it: its message, on one line; thrown: it is
# for the statement that threw it, so an assert shows its values only
errorText = e, thrown(=false) ->
    # a deadlock: a line for each task (the page shows the first, all of them when hovered)
    if isObject(e) and isList(e?cycle): return try(deadlockLines(e), e.msg)
    text = { isString(e)                        }: e
           { isObject(e) and isString(e?msg)    }: e.msg
           {                                    }: preview(e)
    isAssert = text.startsWith("Assertion Failed")
    line = { isAssert and thrown }: explainAssert(text)
           { isAssert            }: text.replace("\n", "")
           {                     }: text.replace("\n", "⏎")
    { line.size <= PREVIEW * 2 }: line
    {                          }: line[:PREVIEW * 2 - 3] + "..."

# ---- running statements ----

isLimit = msg -> msg == "Out of quota" or msg == "Out of time" or msg == "Out of recursion"

# ---- the frames of an error ----
# A statement that fails keeps the stack of where it threw (Task.errorStack of its task, for any
# value thrown): each frame with its locals as they were then, and the call it was at. The frames
# of traced functions and blocks have their run (frame.run), the run that was going on when it
# threw; keepRuns keeps those runs (and the runs around them), so the page can show them.
# Returns [{file, function, line, offset, locals, run, path, until}] from where it threw down to the
# statement itself, or [{gap}] for frames left out of a deep stack; frames that are not in a
# statement of the script (in a module, init.tl) have no run. Frames of the server itself (below the
# statement) and of natives are left out, as are frames that repeat the run of the one above them,
# and the frame of a call whose lazy argument (`while` its condition) the frame above evaluates.
# until is what had happened when the frame made its call: runs that started before run number
# until (see _trace_seq), the run of the frame above it; for the frame that threw, all runs so far.
isLive = file -> isString(file) and file.startsWith("<live:")
NEWLINE = "\n"[1]
# the object a frame of a method runs on (its implicit this), when it is of a class of the script
thisOf = f ->
    catch: e -> return null
    a = f.args
    t = a and a.this
    { _is_user_object(t) }: t
    {                    }: null

errorFrames = stack ->
    if not stack: return null
    frames = List.mutable
    var $i = 0
    var $last = 0 # the last frame in a statement, those below it are the server's
    var $lazy = false
    while $i < stack.size:
        $i += 1
        f = stack.frame($i)
        if f.file == "..." and f.function == "frames omitted":
            frames.add({gap=f.line})
            continue
        if not f.file or f.file == "": continue
        # the frame of the call a lazy argument (frame above) is of: that one has the better place
        if $lazy: $lazy = false; continue
        $lazy = f.lazy
        locals = f.locals
        run = f?run
        run2 = { isMutableList(run) and run.size >= 6 }: run
               {                                }: null
        before = frames.get(-1, null)
        if run2 and before and before?run == run2: continue
        path = { run2 }: keepRuns(run2, true)
               {      }: []
        frames.add({file=f.file, function=f.function, line=f.line, offset=f.offset, locals=locals, run=run2, path=path, this=thisOf(f)})
        if isLive(f.file): $last = frames.size
    if $last == 0: return null
    var $deeper = traceSeqFn() + 1
    frames.toList[:$last].map(f ->
        if f?gap: return f
        until = $deeper
        if f.run: $deeper = f.run.get(7, $deeper)
        Object.set(f, {until=until})
    ).toList

# the line (1 is the first) and column (0 is the first) of offset in text
lineCol = text, offset ->
    before = text[:offset]
    var $line = 1
    var $col = offset
    before.each: c, n ->
        if c == NEWLINE: $line += 1; $col = offset - n
    return $line, $col

# what the page gets of the frames of statement n (see errorFrames): [{n, line, col, file, function,
# body, path, locals}], numbered from the outermost frame in the script (1) to where it threw (the
# highest); frames outside the script (in a module) get no number and no line, a gap {gap}. path is
# [[body, n]] the runs to show, n counted over all statements as the runs are (see traced); locals
# [{name, value, id, open}] the locals of the frame when it threw; seq the number of the frame's run
# and until that of the run it called (see errorFrames): the runs that are part of the error at
# this frame started from the seq of the outermost frame up to until
stackFor = statements, n ->
    res = cache.get(n, null)
    frames = res and res?crash
    if not frames: return null
    framesOf(statements, n, frames, cache.toList)

# the frames of statement n for the page, entries the results of the statements up to n
framesOf = statements, n, frames, entries ->
    counts = Map.mutable(default=0)
    entries.each: r, i ->
        if i >= n: break
        r.traces.each: tr -> counts[tr.body] += tr.count
    modules = Map.mutable
    entries.each: r, i -> if r?module: modules[r.module] = i
    out = List.mutable
    frames.each: f ->
        if f?gap: out.add({gap=f.gap}); continue
        at = modules.get(f.file, null)
        if not at or not isNumber(f.offset):
            out.add({file=f.file, function=f.function, fline=f.line, inFile=false})
            continue
        st = statements[at]
        line, col = lineCol(st.text, f.offset)
        path = f.path.map(step, i ->
            { i == 1 }: [step[1], step[2] + counts[step[1]]]
            {        }: step).toList
        locals = List.mutable
        (f.locals or Map.mutable).each: name, v ->
            # hidden, or a parameter that is a pattern
            if [".", "[", "{"].any(c -> "$name".startsWith(c)): continue
            locals.add({name="$name", value=preview(v), id=keep(v), open=isContainer(v)})
        body = { f.run }: f.run[5]
               {       }: null
        seq = { f.run }: f.run.get(7, null)
              {       }: null
        # the fields of its this: a name of the class around the method is that field of this
        fields = List.mutable
        (f?this and _fields_of(f.this) or []).each: kv ->
            if isDefined(kv[2]): fields.add({name=kv[1], value=preview(kv[2]), id=keep(kv[2]), open=isContainer(kv[2])})
        out.add({line=st.from + line - 1, col=col, function=f.function, body=body, path=path, locals=locals.toList, this=fields.toList, inFile=true, seq=seq, until=f.until})
    # number the frames in the script from the outermost
    var $k = 0
    out.toList.reverse.map(f ->
        if not f?inFile: return f
        $k += 1
        Object.set(f, {n=$k})
    ).toList.reverse

# a DeadlockError (it has a cycle, see tlDeadlockErrorThrow): its first line, how many tasks wait
deadlockSummary = e ->
    n = e.cycle.size
    { n == 1 }: "deadlock: a task waits for its own result"
    {        }: "deadlock: $n tasks wait for each other"

# the tasks of a DeadlockError, or null: [{text, threw, at}], text what it waits for, threw whether
# it got the error, at {file, offset} of where it waits in the script (its innermost frame there)
deadlockOf = e ->
    if not isObject(e) or not isList(e?cycle): return null
    e.cycle.map(c ->
        stack = c.stack
        var $at = null
        var $i = 0
        while $i < stack.size and not $at:
            $i += 1
            f = stack.frame($i)
            if isLive(f.file) and isNumber(f.offset): $at = {file=f.file, offset=f.offset}
        {text=c.text, threw=c.threw, at=$at}
    ).toList

# a line of a task in a deadlock (see deadlockOf): `task 2 waits at line 15 for ...`
deadlockLine = t, line(=null) ->
    text = { line }: (
                 at = t.text.find(" waits ")
                 { at }: "$(t.text[:at + 5]) at line $line$(t.text[at + 6:])"
                 {    }: t.text)
           {      }: t.text
    { t.threw }: "$text (it got this error)"
    {         }: text

# a DeadlockError as the page shows it: the summary, then a line for each task in it (see deadlockOf)
deadlockLines = e -> ([deadlockSummary(e)] + deadlockOf(e).map(t -> deadlockLine(t)).toList).join(NEWLINE)

# the lines the page shows for a deadlock of a statement: as deadlockLines, each task with the line
# it waits at, entries the results of the statements (to find the line of a frame, see framesOf)
deadlockText = summary, tasks, statements, entries ->
    modules = Map.mutable
    entries.each: r, i -> if r?module: modules[r.module] = i
    lines = tasks.map(t ->
        at = t.at and modules.get(t.at.file, null)
        if not at: return deadlockLine(t)
        st = statements[at]
        line, col = lineCol(st.text, t.at.offset)
        deadlockLine(t, st.from + line - 1)
    )
    ([summary] + lines.toList).join(NEWLINE)

messageOf = e ->
    if isString(e): return e
    if isObject(e) and isString(e?msg): return e.msg
    return toString(e)

# parse error hints: parseErrorAt, repairHint and unfinishedAt are in modules/parsehint.tl
parseErrorAt = msg -> parsehint.parseErrorAt(msg)
repairHint = text, at, msg -> parsehint.repairHint(text, at, msg)
unfinishedAt = text, at -> parsehint.unfinishedAt(text, at)

# a top-level assert shows a check when it passes (it has no value); failing, it throws
isAssert = text -> text.startsWith("assert ") or text.startsWith("assert(")

# a statement that is a test, `test "name": ...`: it shows whether it passed, and where it failed
isTest = text -> text.startsWith('test "') or text.startsWith("test '") or text.startsWith("test(")
# the `test` those call: it throws, instead of printing the error
scriptTest = -> args.block

var $current = null # the task running a statement, aborted when a newer request comes in

# finalize a statement task t once it has finished: handles errors, assert explanation,
# multiple values and top-level returns
finishTask = statement, prev, trace, shape, frame, all, t ->
    catch: e ->
        _trace_stop(trace)
        msg = messageOf(e)
        if isAssert(statement.text) and msg.startsWith("Assertion Failed"):
            return {source=statement.text, frame=prev, status="fail", value=explainAssert(msg), id=null}
        if isTest(statement.text) and msg.startsWith("Assertion Failed"):
            return {source=statement.text, frame=prev, status="fail", value=explainAssert(msg), id=null, crash=try(errorFrames(t.errorStack), null), task=t}
        status = { isLimit(msg) }: "limit"
                 {              }: "error"
        crash = try(errorFrames(t.errorStack), null)
        deadlock = try(deadlockOf(e), null)
        shown = { deadlock }: deadlockSummary(e)
                {          }: msg
        return {source=statement.text, frame=prev, status=status, value=shown, id=null, crash=crash, task=t, deadlock=deadlock}
    res = t.value
    _trace_stop(trace)
    # a return from the script: the statement it is in ends the run, as the script ends there (see stopsRun)
    returned = _trace_returned(trace)
    if isAssert(statement.text) or isTest(statement.text): return {source=statement.text, frame=frame, status="pass", value="✓", id=null}
    # a statement that ends in several values (a call of a function that returns `1, 2`) shows them all
    if all and res[3].size > 1:
        vs = res[3]
        previews = vs.map(e(=undefined) -> preview(e))
        return {source=statement.text, frame=frame, status="ok", value=previews.join(", "), values=previews, id=keep(vs), open=true, returned=returned}
    {source=statement.text, frame=frame, status="ok", value=res[2], id=keep(res[1]), open=isContainer(res[1]), errVal=isErrorValue(res[1]), cause=causeOf(res[1]), returned=returned}

# attach trace summaries, prints, shows and metadata to a statement result; stopTrace is false
# when the statement paused on a limit so tracing continues seamlessly on resume
wrapStatement = res, rerun, trace, shape, journal, log, showLog, stopTrace ->
    if stopTrace: _trace_stop(trace)
    runs = _trace_runs(trace)
    # the values of the runs, also when the statement failed halfway; not journaled, keep writes
    # to handles, which undoing must not put back (previews never call code of the script)
    t = Task.new(QUOTA, depth=DEPTH)
    $current = t
    t.run(-> peek(); [summarize(runs), summarizeShows(showLog)])
    sumPair = try(t.value, [[], null])
    $current = null
    traces = sumPair[1]
    shows = sumPair[2]
    isPassive = shape.get("passive", false) or (res.status == "ok" and res.value == "null" and shows != null)
    res = Object.set(res, {bodies=shape.get("bodies", Map.mutable), points=shape.get("points", Map.mutable), traces=traces, rawRuns=runs, journal=journal, effects=effectsOf(journal, rerun), prints=log, shows=shows, passive=isPassive, module=shape.get("module", null), mod=shape.get("mod", null), link=shape.get("link", null), quota=$quota, time=$time})
    # a statement that ends in a print shows what that printed last; one that has no value (null)
    # what it printed last
    if res.status != "ok": return res
    site = shape.get("site", null)
    entries, dropped = printsOf(log)
    var $last = null
    { site }: entries.each: e -> if e.site == site: $last = e
    { res.value == "null" and entries.size > 0 }: $last = entries[-1]
    {}: null
    if not $last: return res
    Object.set(res, {value=printPreview($last.text), id=keep($last.text), open=false, print={site=$last.site, seq=$last.seq}})

# compile error / parse error result for a statement that failed before running; said: see saidAt
compileErrorResult = statement, prev, e, said(=null) ->
    msg = messageOf(e)
    parsed = parseErrorAt(msg)
    if parsed:
        hint = try(repairHint(statement.text, parsed[2], msg), null)
        unfinished = not hint and try(unfinishedAt(statement.text, parsed[2]), null)
        shown = { hint       }: "parse error: $(hint.label)"
                { unfinished }: "parse error: missing $(parsed[1]["parse error: ".size + 1:])"
                {            }: "parse error: $(parsehint.inWords(parsed[1], statement.text, parsed[2]))"
        at = unfinished or parsed[2]
        return {source=statement.text, frame=prev, status="error", value=shown, id=null, errorAt=at, hint=hint}
    {source=statement.text, frame=prev, status="error", value=msg, id=null, said=said}

# what compiling added to place, when its error names a line
partsOf = place -> { place.size == 3 }: place.toList
                   {                 }: null

# an error of the compiler names a line (`cannot change 'n' on line 4`), counted in the statement:
# said has its parts [before, line, after], to say it with the line in the script, as a kept result
# moves when lines above it come or go. from is the line the statement starts on now
saidAt = res, from ->
    s = res?said
    s and [s[1], s[2] + from - 1, s[3]]
messageAt = res, from ->
    s = saidAt(res, from)
    { s }: s.join
    {   }: res.value

# run one statement on top of the frame of the statement before it; shape gets the bodies and
# points of its code, runs what its run recorded (see traceEnter), journal what it changed;
# prepare, if given, is called with the bodies of its code before it runs (see focusEnter)
runStatement = statement, prev, rerun, prepare(=null) ->
    # the statements the runner of a break runs stop at its breakpoints, no others
    trace = _trace_new(LIVE[1] != null)
    shape = Map.mutable
    LIVE[2] = trace
    LIVE[3] = shape
    log = newPrintLog()
    showLog = newShowLog()
    journal = newJournal()
    shape["journal"] = journal
    PRINTING[1] = log
    SHOWING[1] = showLog
    place = List.mutable
    compileWrap = ->
        catch: e -> return null, e
        frame, bodies, points, site, passive, module, mod, all, codes, tops, link = compileStatement(statement.text, prev, latelink.NO_NAMES, place)
        shape["link"] = link
        return [frame, bodies, points, site, passive, module, mod, all, codes, tops], null
    comp, compileErr = compileWrap()
    if not comp:
        PRINTING[1] = null
        SHOWING[1] = null
        LIVE[2] = null
        LIVE[3] = null
        return wrapStatement(compileErrorResult(statement, prev, compileErr, partsOf(place)), rerun, trace, shape, journal, log, showLog, true)
    frame = comp[1]; bodies = comp[2]; points = comp[3]; site = comp[4]; passive = comp[5]
    module = comp[6]; mod = comp[7]; all = comp[8]; codes = comp[9]; tops = comp[10]
    shape["tops"] = tops
    shape["mod"] = mod
    if prepare: prepare(bodies, points, codes, tops)
    shape["bodies"] = bodies
    shape["points"] = points
    shape["module"] = module
    if site: shape["site"] = site
    if passive: shape["passive"] = true
    t = Task.new($quota, depth=DEPTH, journal=journal, tape=$tape, time=$time, trace=trace)
    shape["task"] = t
    $current = t
    # (a test that is stopped stops only itself, see stopsRun)
    canPause = JOURNAL_LIMIT_PAUSE and LIVE[1] == null and prepare == null and not isTest(statement.text)
    if canPause: _env["_journal_limit_pause"](journal, true)
    t.run(->
        vs = _values_of(frame.run)
        v = vs.get(1, null)
        [storable(v), preview(v), vs]
    )
    if canPause:
        what = _env["_journal_wait"](journal, t)
        PRINTING[1] = null
        SHOWING[1] = null
        LIVE[2] = null
        LIVE[3] = null
        $current = null
        if what == "quota" or what == "time":
            $limitPaused = {statement=statement, prev=prev, rerun=rerun, frame=frame, all=all, task=t, journal=journal, trace=trace, shape=shape, log=log, showLog=showLog, quota=$quota, time=$time, what=what}
            msg = { what == "time" }: "Out of time"
                  {                }: "Out of quota"
            base = {source=statement.text, frame=prev, status="limit", value=msg, id=null, resumable=true}
            return wrapStatement(base, rerun, trace, shape, journal, log, showLog, false)
        _env["_journal_limit_pause"](journal, false)
        base = finishTask(statement, prev, trace, shape, frame, all, t)
        return wrapStatement(base, rerun, trace, shape, journal, log, showLog, true)
    base = finishTask(statement, prev, trace, shape, frame, all, t)
    PRINTING[1] = null
    SHOWING[1] = null
    $current = null
    wrapStatement(base, rerun, trace, shape, journal, log, showLog, true)

canResumeLimit = statements ->
    if not $limitPaused or cache.size == 0 or cache.size > statements.size: return false
    if cache[-1]?journal != $limitPaused.journal: return false
    var i = 1
    while i <= cache.size:
        if cache[i].source != statements[i].text: return false
        i += 1
    true

resumeLimitPaused = version ->
    p = $limitPaused
    $limitPaused = null
    newTime = p.time + EXTRA_TIME
    LIVE[2] = p.trace
    LIVE[3] = p.shape
    PRINTING[1] = p.log
    SHOWING[1] = p.showLog
    $current = p.task
    # null calls removes the call quota so once granted more time, only the time limit applies
    _env["_journal_grant"](p.journal, null, EXTRA_TIME)
    what = _env["_journal_wait"](p.journal, p.task)
    PRINTING[1] = null
    SHOWING[1] = null
    LIVE[2] = null
    LIVE[3] = null
    $current = null
    if version != $version:
        _trace_stop(p.trace)
        undo(cache.pop)
        return false
    if what == "quota" or what == "time":
        $limitPaused = Object.set(p, {quota=null, time=newTime, what=what})
        msg = { what == "time" }: "Out of time"
              {                }: "Out of quota"
        base = {source=p.statement.text, frame=p.prev, status="limit", value=msg, id=null, resumable=true}
        cache.pop
        addResult(Object.set(wrapStatement(base, p.rerun, p.trace, p.shape, p.journal, p.log, p.showLog, false), {quota=null, time=newTime}))
        return true
    _env["_journal_limit_pause"](p.journal, false)
    base = finishTask(p.statement, p.prev, p.trace, p.shape, p.frame, p.all, p.task)
    cache.pop
    addResult(Object.set(wrapStatement(base, p.rerun, p.trace, p.shape, p.journal, p.log, p.showLog, true), {quota=null, time=newTime}))
    true

# results of statements run since the last restart, in order: {source, frame, status, value, id,
# journal}
cache = List.mutable
var $ranTo = 0   # highest statement that ran on the cached frames
var $version = 0 # bumped by each request, older requests stop when they see it changed
var $busy = false
var $more = false   # the last runUpTo stopped at its deadline, with statements left to run

# the ids of values of earlier runs the page wants to keep (req.keep of a run)
var $keepIds = []

restart = ->
    # read, run and draw random numbers for real again (the tape after undoing: that rewinds the old one)
    forgetRuns()
    newTape()
# as if nothing ran; what was read is still on the tape
forgetRuns = ->
    # also put back what the script changed outside its own values (in modules, say)
    while cache.size > 0: undo(cache.pop)
    localModules.clear
    cache.clear
    # but the values the page still knows types by (see scopeOf)
    kept = $keepIds.map(id -> [id, handles.get(id, null)]).filter(x -> x[2] != null)
    handles.clear
    kept.each: x -> handles[x[1]] = x[2]
    drawnUpto.clear
    $ranTo = 0

# a statement that ran out of quota or time stops the run: the statements below it do not run,
# each could take as long again (a loop that never ends, say), and they would mostly fail on what it
# did not define. The page offers to run it again with twice the quota and time (mode "moreQuota").
outOfQuota = res -> res.status == "limit" and (res.value == "Out of quota" or res.value == "Out of time")
# one that ran out of less than there is now runs again
hadLess = res -> outOfQuota(res) and (res.time < $time or (not $quota and res.quota != null) or ($quota and res.quota != null and res.quota < $quota))

# the statements below one that ran out of quota or returned from the script (see _trace_returned) do not run
# (a test that did says so, and the next one runs)
stopsRun = res -> (outOfQuota(res) and not isTest(res.source)) or (res?returned or false)

# ---- what runs without being asked ----
# The page runs a script as it opens and on every edit (req.auto of a run). Such a run may read, but not change
# anything outside: it is stopped before it writes a file, starts a program or opens a socket (_tape_guard; http.get
# may go on). Then all of it is undone, and the page stops running this script by itself ("outside" in the answer).
# With req.tests only the tests run, the asserts, and what defines something for them. Those are not guarded: who
# writes a test takes care of what it does; only what comes before the first test is.
var $guarded = false
var $tests = false
GUARDS = isDefined(_env.get("_tape_guard"))
guard = on -> if GUARDS: _env["_tape_guard"]($tape, on)
# what a guarded run was about to do outside, or null
outside = -> { GUARDS }: _env["_tape_outside"]($tape)
             {        }: null
# undoes all, for a run that was stopped so: what it was about to do, and in which statement, if that is known
stoppedOutside = line ->
    what = outside()
    restart()
    {outside={what=what, line=line}, results=[], total=0, traced=null, names=[], quotaStop=null, returned=null}

DEFINES = [|"assign", "multiassign", "assignop"|]
definesOnly = text ->
    ast = try(compiler.parse(text), null)
    # (one that does not parse shows why)
    ast == null or ast.body.all(b -> isObject(b) and DEFINES.has(b?type))
skips = text -> $tests and not isTest(text) and not isAssert(text) and not definesOnly(text)
skipped = text, prev -> {source=text, frame=prev, status="skipped", value="", id=null, link=null, bodies=[=], points=[=], traces=[], rawRuns=null}

# up to statement target; with a deadline (a time()), it stops after the first statement that ends
# past it, with $more set when statements were left (the page shows what ran, and asks for the rest)
runUpTo = statements, target, version, deadline(=null) ->
    $more = false
    # how many statements at the top are unchanged since they ran (one that ran out of a smaller
    # quota than there is now runs again)
    var $same = 0
    while $same < cache.size and $same < statements.size and cache[$same + 1].source == statements[$same + 1].text and not hadLess(cache[$same + 1]) and (cache[$same + 1].status == "skipped") == skips(statements[$same + 1].text):
        $same += 1
    firstTest = { $tests }: statements.find(s -> isTest(s.text)) or statements.size + 1
                {        }: statements.size + 1
    # put back what the statements that will run again changed, newest first
    while cache.size > $same: undo(cache.pop)

    # without journals, the frame we continue from was changed by statements that ran after it:
    # start over
    if not JOURNALS and target > $same and $ranTo > $same + 1:
        restart()

    while cache.size < target and not (cache.size > 0 and stopsRun(cache[-1])):
        prev = { cache.size > 0 }: cache[-1].frame
               {                }: true
        text = statements[cache.size + 1].text
        if skips(text):
            cache.add(skipped(text, prev))
            continue
        guard($guarded and cache.size + 1 < firstTest)
        res = runStatement(statements[cache.size + 1], prev, cache.size + 1 <= $ranTo)
        if version != $version:
            undo(res)
            return false
        addResult(res)
        $ranTo = max($ranTo, cache.size)
        if outside(): return true
        if deadline and cache.size < target and time() > deadline and not stopsRun(res):
            $more = true
            return true
    true

# Stopping at an error (mode "error"): the statements below the one that failed are undone, so the
# values the script changes are as they were when it threw, and the tasks of all statements are
# paused (see _journal_pause); the next run of another mode resumes them, and runs those below again
# (io replayed from the tape).
PAUSED = List.mutable
pauseAll = ->
    if not JOURNALS or not isDefined(_env.get("_journal_pause")): return
    cache.each: r ->
        if r?journal: _env["_journal_pause"](r.journal); PAUSED.add(r.journal)
resumeAll = ->
    while PAUSED.size > 0: _env["_journal_resume"](PAUSED.pop)

# ---- focus: re-running one run of a function or block ----
# Focusing on a run of a body (from a frame of an error, or picked on the page) replays the
# statement it ran in, with the code it ran with and the io of the tape, up to where that run
# starts (_trace_trap): the state is then what it was when the call started, and the call itself,
# its function and arguments, is kept. On every edit after, the body is compiled again and called
# again with those arguments, under a journal of its own that is undone right after: the page shows
# that run in place of the old one. The statements below are undone and all tasks paused, as when
# stopped at an error. Any other run ends it: the statement runs again from the top.
# $focus: {S, S0, old, replay, fn, args, parent, path, body, oldText, h0, e0, col, result}: S the
# statement the run is in, S0 the one the body is in (S0 <= S, a function defined above), old the
# result of S before the replay (what shows for it), replay that of the replay, fn and args the call
# (fn in a list: a function in a field is called when read),
# parent the run it is in (null at the top), path [[body, n]] to it as the page has it, body its id;
# oldText the text of S0 when focused, h0 the line the body starts on in it, e0 its last line, col
# where on h0 it starts; result what the last re-run gave (see focusRerun)
var $focus = null

indentOf = l ->
    var $i = 0
    while $i < l.size and (l[$i + 1] == ' ' or l[$i + 1] == '\t'): $i += 1
    $i

# the last line of the body starting on line h of lines: the lines after it indented deeper
bodyEnd = lines, h ->
    ind = indentOf(lines[h])
    var $end = h
    var $i = h + 1
    while $i <= lines.size:
        l = lines[$i]
        if l.trim.size > 0:
            if indentOf(l) <= ind: break
            $end = $i
        $i += 1
    $end

linesOf = text -> text.split("\n", trim=false, keepempty=true)

# focus on the run at req.path (body ids and numbers as the page has them), of the body req.body
# that starts at req.line, req.col; the statements ran up to the last. Returns null, or why not
focusEnter = req, statements ->
    path = req.path
    if not isList(path) or path.size == 0: return "no run to focus on"
    b1 = path[1][1]
    n1 = path[1][2]
    # the statement the run is in: where the top body ran its n1-th time
    var $seen = 0
    var $at = 0
    cache.each: res, n ->
        var $c = 0
        res.traces.each: tr -> if tr.body == b1: $c = tr.count
        if $seen + $c >= n1:
            $at = n
            break
        $seen += $c
    if $at == 0: return "that run is not there anymore"
    S0 = statementAt(statements, req.line)
    if S0 < 1 or S0 > $at: return "cannot find where that function starts"
    old = cache[$at]
    # the bodies of statement S get new ids when it is compiled again: the same by place
    prepare = bodies ->
        mapped = Map.mutable
        old.bodies.each: id, b ->
            bodies.each: nid, nb -> if nb.line == b.line and nb.col == b.col: mapped[id] = nid
        trap = path.map(step, i ->
            body = mapped.get(step[1], step[1])
            { i == 1 }: [body, step[2] - $seen]
            {        }: [body, step[2]]
        ).toList
        _env["_trace_trap"](trap)
    while cache.size >= $at: undo(cache.pop)
    prev = { cache.size > 0 }: cache[-1].frame
           {                }: true
    res = runStatement(statements[$at], prev, true, prepare)
    hit = _env["_trace_trapped"]()
    _env["_trace_trap"](null)
    if not hit:
        undo(res)
        return "replaying did not reach that run again"
    stack = res.task.errorStack
    var $call = null
    var $i = 0
    while $i < stack.size and not $call:
        $i += 1
        f = stack.frame($i)
        # (reading f.fn would call the function)
        if f and isFunction(Object.get(f, "fn")): $call = f
    if not $call:
        undo(res)
        return "cannot find the call of that run"
    text = statements[S0].text
    h0 = req.line - statements[S0].from + 1
    pauseAll()
    if JOURNALS and res?journal:
        _env["_journal_pause"](res.journal)
        PAUSED.add(res.journal)
    $focus = {S=$at, S0=S0, old=old, replay=res, fn=[Object.get($call, "fn")], args=$call.args, parent=hit[4], path=path,
              body=req.body, oldText=text, h0=h0, e0=bodyEnd(linesOf(text), h0), col=req.col, result=null,
              oldSource=req.source, oldStatements=statements}
    null

# end focusing: the replay is undone, the statements from S run again (see runUpTo)
leaveFocus = ->
    if not $focus: return
    undo($focus.replay)
    $focus = null

# CodeMirror's ChangeSet as JSON, the changes since focusing (the page sends them): a number keeps
# that many characters, [n, line, ...] replaces n characters with the lines (joined by new lines).
# Gives per line of oldText the line it is on in newText: a line start where text was inserted moves
# after it; a line in text that was replaced is on the line of the new text that is the same, else
# on one that defines the same name (`name =`), else where the new text starts if it started there;
# else (deleted) null
lineMap = changes, oldText, newText ->
    olds = linesOf(oldText)
    news = linesOf(newText)
    res = List.mutable
    var $i = 1
    var $pos = 0
    var $a = 0
    var $b = 0
    var $line = 1
    var $start = 0
    lineAt = off ->
        while $line < news.size and $start + news[$line].size + 1 <= off:
            $start += news[$line].size + 1
            $line += 1
        $line
    # as [kept, deleted, inserted text], replacements next to each other as one
    parts = List.mutable
    ((changes or []) + [1_000_000_000]).each: part ->
        { isNumber(part) }: parts.add([true, part, null])
        {                }:
            text = part[2:].join("\n")
            { parts.size > 0 and not parts[-1][1] }: parts[-1] = [false, parts[-1][2] + part[1], parts[-1][3] + text]
            {                                     }: parts.add([false, part[1], text])
    nameOf = l ->
        m = Regex('^[ \t]*([A-Za-z_$][A-Za-z0-9_$]*)[ \t]*=[^=]').match(l)
        m and m[1]
    parts.each: part ->
        kept = part[1]
        del = part[2]
        ins = { kept }: del
              {      }: part[3].size
        # the inserted lines that start a line, and the line they are on
        # (lineAt only goes forward: the line the new text starts on first)
        first = lineAt($b)
        starts = List.mutable
        if not kept:
            var $o = $b
            part[3].split("\n", trim=false, keepempty=true).each: l, k ->
                ln = lineAt($o)
                if k > 1 or $start == $o: starts.add([l, ln])
                $o += l.size + 1
        while $i <= olds.size and ($pos < $a + del or ($pos == $a and not kept)):
            old = olds[$i]
            same = (not kept) and starts.find(s -> s[1] == old)
            name = (not kept) and nameOf(old)
            named = name and starts.find(s -> nameOf(s[1]) == name)
            off = { kept                    }: $b + $pos - $a
                  { $pos == $a and del == 0 }: $b + ins
                  {                         }: null
            to = { off != null              }: lineAt(off)
                 { same                     }: starts[same][2]
                 { named                    }: starts[named][2]
                 { $pos == $a and ins > 0 and $pos + old.size + 1 > $a + del }: first
                 {                          }: null
            res.add(to)
            $pos += olds[$i].size + 1
            $i += 1
        $a += del
        $b += ins
    res.toList

# the line ranges [h, e] (in the statement, from 1) of the outermost functions and blocks of a
# statement: a body's first line and the lines indented below it; bodies on one line share one
regionsOf = bodies, lines ->
    rs = bodies.values.map(b -> [b.line, bodyEnd(lines, min(b.line, lines.size))]).toList
    out = List.mutable
    rs.sort((x, y -> x[1] < y[1] or (x[1] == y[1] and x[2] > y[2]))).each: g ->
        if out.size == 0 or g[1] > out[-1][2]: out.add(g)
    out.toList

# what calling a function that was deleted while focused throws: what using its name would
unknownMsg = text ->
    m = Regex('^[ \t]*([A-Za-z_$][A-Za-z0-9_$]*)[ \t]*=').match(text)
    { m }: "'$(m[1])' is not known"
    {   }: "that function is not there anymore"

# the bodies of a statement on its line l, in order (by column)
bodiesOn = bodies, l -> bodies.filter(id, b -> b.line == l).toList.sort((x, y -> x[2].col < y[2].col)).map(x -> x[1]).toList

# Call the focused function or block again, with the code as written now (source, line and col where
# the focused body starts now, changes those since focusing: see lineMap), from the state its call
# started in and with the arguments it got. Nothing else runs: in the statements up to the one the
# call ran in, each outermost function or block that changed (and the focused body, but not the
# functions around it: its callers) is put as written now into the text of its statement as it was,
# which is compiled again (the scope stays laid out as it ran); the call runs with the old code of
# those swapped for the new (Task.new(swap), also for a recursive call, and a function called that
# was made earlier), a function that does not compile now for one that gives undefined, one that is
# gone for one that throws as its name would. Gives $focus.result: {status, value, id, open, newId,
# line, col, lmap, regions, run, callees}: lmap the line map, regions the changed ones {n, h0, e0
# (old lines in statement n), hh (where in the statement compiled now), newAbs (the line it starts
# on now), len, focus, shown (it ran), bodies, points}, run the runs of the body (the call first,
# then its recursive calls), callees those of the functions it called that are not inside it
focusRerun = statements, line, col, source, changes ->
    f = $focus
    lmap = lineMap(changes, f.oldSource, source)
    failed = msg, said(=null) -> Object.set(focusFailed(msg), {lmap=lmap, said=said})
    olds = f.oldStatements
    news = linesOf(source)
    newOf = abs -> lmap.get(abs, null)
    # the lines (absolute, now) of the function that starts on line h now
    extentAt = h ->
        m = statementAt(statements, h)
        if m < 1: return null
        ls = linesOf(statements[m].text)
        rel = h - statements[m].from + 1
        if rel < 1 or rel > ls.size: return null
        [h, h + bodyEnd(ls, rel) - rel]
    swaps = List.mutable
    regions = List.mutable
    var $focusId = null
    var $focusCode = null
    var $focusCls = false
    1.to(f.S): n ->
        # the bodies as shown (what ran), and the code as it runs (statement S ran again to focus)
        shown = { n == f.S }: f.old
                {          }: cache[n]
        ran = { n == f.S }: f.replay
              {          }: cache[n]
        ols = linesOf(olds[n].text)
        oldCode = b -> ran?mod and _env["_module_code_at"](ran.mod, b.pos)
        gone = h0, e0, why ->
            ran.bodies.each: id, b ->
                if b.line < h0 or b.line > e0: continue
                c = oldCode(b)
                if c: swaps.add([c, why])
        var $rs = regionsOf(shown.bodies, ols)
        isFocus = n == f.S0
        if isFocus: $rs = $rs.filter(g -> not (g[1] <= f.h0 and g[2] >= f.e0)).toList + [[f.h0, f.e0]]
        changed = List.mutable
        $rs.each: g ->
            foc = isFocus and g[1] == f.h0 and g[2] == f.e0
            h = { foc }: line
                {     }: newOf(olds[n].from + g[1] - 1)
            ext = h and extentAt(h)
            if not ext:
                if foc: return failed("the focused function is gone")
                gone(g[1], g[2], unknownMsg(ols[g[1]]))
                continue
            nl = news[ext[1]:ext[2]]
            if not foc and nl == ols[g[1]:g[2]]: continue
            changed.add({h0=g[1], e0=g[2], newAbs=ext[1], lines=nl, focus=foc})
        if changed.size == 0: continue
        # the statement as it was, with the changed functions as written now
        hybrid = List.mutable
        placed = List.mutable
        var $i = 1
        changed.toList.sort((x, y -> x.h0 < y.h0)).each: c ->
            while $i < c.h0:
                hybrid.add(ols[$i])
                $i += 1
            placed.add(Object.set(c, {hh=hybrid.size + 1, len=c.lines.size - 1}))
            c.lines.each: l -> hybrid.add(l)
            $i = c.e0 + 1
        while $i <= ols.size:
            hybrid.add(ols[$i])
            $i += 1
        prev = { n > 1 }: cache[n - 1].frame
               {       }: true
        code = hybrid.toList.join("\n")
        place = List.mutable
        compiled = (
            catch: err -> return {failed=compileErrorResult({text=code}, prev, err, partsOf(place))}
            frame, bodies, points, site, passive, name, module = compileStatement(code, prev, forwardOf(n), place)
            {bodies=bodies, points=points, module=module}
        )
        if compiled?failed:
            placed.each: c ->
                at = c.newAbs - c.hh + 1
                if c.focus: return failed(messageAt(compiled.failed, at), saidAt(compiled.failed, at))
            # until it compiles again, what changed gives undefined
            placed.each: c -> gone(c.h0, c.e0, undefined)
            continue
        newCode = b -> _env["_module_code_at"](compiled.module, b.pos)
        placed.each: c ->
            # an old body and its new one: on the line it moved to, the same in order on that line
            ran.bodies.each: id, b ->
                if b.line < c.h0 or b.line > c.e0: continue
                old = oldCode(b)
                if not old: continue
                at = { c.focus and b.line == c.h0 }: line
                     {                           }: newOf(olds[n].from + b.line - 1)
                k = bodiesOn(ran.bodies, b.line).indexOf(id)
                ids = at and bodiesOn(compiled.bodies, c.hh + at - c.newAbs)
                nid = ids and k and ids.get(k, null)
                to = nid and newCode(compiled.bodies[nid])
                { to }: swaps.add([old, to])
                {    }: swaps.add([old, unknownMsg(ols[b.line])])
            if c.focus:
                ids = bodiesOn(compiled.bodies, c.hh)
                var $id = ids.filter(x -> compiled.bodies[x].col == col).toList.get(1, null)
                if not $id:
                    k = bodiesOn(f.old.bodies, f.h0).indexOf(f.body)
                    $id = k and ids.get(k, null)
                if $id:
                    $focusId = $id
                    $focusCode = newCode(compiled.bodies[$id])
                    $focusCls = compiled.bodies[$id]?cls or false
            ids = Set.mutable
            compiled.bodies.each: id, b -> if b.line >= c.hh and b.line <= c.hh + c.len: ids.add(id)
            regions.add({n=n, h0=c.h0, e0=c.e0, hh=c.hh, newAbs=c.newAbs, len=c.len, focus=c.focus, col=col, ids=ids.toSet, bodies=compiled.bodies, points=compiled.points})
    if not $focusId or not $focusCode: return failed("cannot find the focused function in what is written")
    journal = newJournal()
    trace = _trace_new()
    PRINTING[1] = newPrintLog()
    SHOWING[1] = newShowLog()
    pairs = [[f.fn[1], $focusCode]] + swaps.toList
    t = Task.new($quota, depth=DEPTH, journal=journal, tape=$tape, time=$time, trace=trace, swap=pairs)
    $current = t
    # a constructor runs again on a new object (the one it built is sealed, see _constructor_args)
    callArgs = { $focusCls and CONSTRUCTOR_ARGS }: CONSTRUCTOR_ARGS(f.args)
               {                              }: f.args
    t.run(->
        v = _env["_call_with_args"](f.fn[1], callArgs)
        [v, preview(v)]
    )
    out = focusValue(t)
    PRINTING[1] = null
    SHOWING[1] = null
    _trace_stop(trace)
    runs = _trace_runs(trace)
    id = $focusId
    # the runs, before undoing what the call changed (the run it is in gets it as a child)
    container = { f.parent }: f.parent[2]
                {          }: runs
    mine = Map.mutable
    if container and container.get(id, null): mine[id] = container[id]
    others = Map.mutable
    runs.each: b, r -> if b != id and b != f.body: others[b] = r
    s = Task.new(QUOTA, depth=DEPTH)
    s.run(-> peek(); [summarize(mine), summarize(others)])
    sums = try(s.value, [[], []])
    if JOURNALS: _env["_journal_undo"](journal)
    # a changed function shows as written now when it ran in this call, else as it ran before
    shownRegions = regions.map(g -> Object.set(g, {shown=g.focus or g.ids.any(x -> runs.has(x)), ids=null})).toList
    Object.set(out, {newId=id, line=line, col=col, lmap=lmap, regions=shownRegions, run=sums[1], callees=sums[2]})

# a re-run that could not run (what is written does not compile, say): the old run keeps showing
focusFailed = msg -> {status="error", value=msg, id=null, open=false}

focusValue = t ->
    catch: err ->
        msg = messageOf(err)
        status = { isLimit(msg) }: "limit"
                 {              }: "error"
        return {status=status, value=msg, id=null, open=false}
    res = t.value
    {status="ok", value=res[2], id=keep(res[1]), open=isContainer(res[1])}

# what the page gets in focus: the statements up to S (S as it was), and the re-run in its place
focusResponse = statements, error ->
    f = $focus
    entries = cache.toList + [f.old]
    # the statements as when focused, on the lines they are on now (see lineMap)
    lmap = f.result and f.result?lmap
    fromOf = st -> (lmap and lmap.get(st.from, null)) or st.from
    results = entries.map(res, n ->
        old = f.oldStatements[n]
        st = {from=fromOf(old), line=fromOf(old) + old.line - old.from}
        {from=st.from, line=st.line, status=res.status, value=messageAt(res, st.from), said=saidAt(res, st.from), id=res.id, open=res?open or false, effects=res?effects or null, print=res?print or null, passive=res?passive or false, values=res?values or null, stack=null}
    ).toList
    r = f.result
    focus = {path=f.path, body=f.body, status=r and r.status, value=r and r.value, said=(r and r?said) or null, id=(r and r?id) or null, open=(r and r?open) or false,
             error=error or null, statement=fromOf(f.oldStatements[f.S])}
    {results=results, total=statements.size, traced=traced(statements, entries, f), names=topNames(), focus=focus}

# ---- breakpoints: running up to a line, then stepping ----
# Mode "break" runs the script up to req.line: the statements above the statement the line is in as
# always, then from that statement on in a task of their own (the runner), with a breakpoint in
# front of the statements on that line (see _code_break in src/trace.rs): the task that gets there
# first stops in front of it, and the page gets what ran so far, traced as always, with the stack
# where it stopped (as for an error, see errorFrames). A line where a function or block starts (its
# statements below it) stops in front of its first statement, when a call of it starts; a line in a
# function defined above stops in a call of it from a statement below. A line without statements
# stops at the first line below it that has some, in the same statement.
# Mode "step" (req.how: "in", "over", "out", "continue") lets it run on to the next stop: in, the next
# statement anywhere (a call that starts); over, the next statement of this run or of one it returns
# to (also the next top-level statement); out, the next after this run returned; continue, the
# breakpoint again. Any other run ends it: the stopped task is aborted, what its statement did
# undone, and the run goes on as always (focus from a frame then replays to that run, see focusEnter).
LIVE = List.mutable(null, null, null) # the statement running: [n (when the runner runs it), trace, shape]
# $brk: {line, target, S, at, end}: the line asked for, where its statement starts (or the line),
# the statement it is in, the line of it with the breakpoint (from 1 in the statement); end
# [line, indent] when it is below the last statement of a function or block, at its end (see
# endLineOf), the last line of the statement and how far the line asked for is indented (or null)
var $brk = null
var $runner = null
var $stepping = false

# the statements to stop in front of for line (from 1 in the statement): MutableMap body id -> [numbers
# of its statements], 0 for the statements of the statement itself (tops, see analyze)
breakTargets = bodies, tops, line ->
    res = Map.mutable
    add = id, n -> (res[id] = res.get(id, []) + [n])
    # a function or block whose statements start below this line: its first statement
    bodies.each: id, b ->
        if b.line == line and not b.inline and b.stmts.size > 0 and b.stmts[1][5]: add(id, 1)
    if res.size > 0: return res
    bodies.each: id, b -> b.stmts.each: st, n -> if st[5] == line: add(id, n)
    tops.each: st, n -> if st[1] == line: add(0, n)
    res

# the line (from 1 in the statement) at or below line that has statements to stop in front of
breakLine = bodies, tops, line ->
    var $best = null
    consider = l -> if l and l >= line and (not $best or l < $best): $best = l
    bodies.each: id, b ->
        if not b.inline: consider(b.line)
        b.stmts.each: st -> consider(st[5])
    tops.each: st -> consider(st[1])
    $best

# the body that a line below the last statement of statement st (blank, a comment) ends: the line
# with its last statement is indented deeper than the statement starts; [line in st, indent of the
# line asked for] or null
endLineOf = st, line, source ->
    lines = linesOf(st.text)
    last = st.line - st.from + 1
    if last < 2 or last > lines.size: return null
    if indentOf(lines[last]) <= indentOf(lines[1]): return null
    asked = linesOf(source).get(line, "")
    indent = { asked.trim.size > 0 }: indentOf(asked)
             {                    }: null
    [last, indent]

# deadlock: no breakpoint, the statement on line runs until a task in it finds a deadlock, and
# stops there as at a breakpoint (see tlBreakAtDeadlock), so all is as it was when it happened
breakStart = statements, line, version, source, deadlock(=false) ->
    var $S = statementAt(statements, line)
    var $target = line
    var $end = null
    # a line below a statement (blank, a comment): the end of the function or block its last line
    # is in, else the statement below it
    if $S >= 1 and line > statements[$S].line: $end = endLineOf(statements[$S], line, source)
    if not $end and $S < statements.size and line > statements[$S].line:
        $S += 1
        $target = statements[$S].from
    if line < 1 or statements.size == 0: $S = 0
    S = $S
    if S < 1: $busy = false; return allResults(statements)
    done = runUpTo(statements, S - 1, version)
    if not done: $busy = false; return {stale=true}
    while cache.size >= S: undo(cache.pop)
    if cache.size < S - 1:
        # a statement above stopped the run (out of quota, returned): not there
        $busy = false
        return allResults(statements)
    $brk = {line=line, target=$target, S=S, at=null, end=$end, deadlock=deadlock}
    resumeAll()
    _break_set(0)
    $runner = Task.new
    $runner.run(-> breakRunner(statements, version))
    _break_wait()
    breakResponse(statements)

# puts the breakpoints in statement S as compiled (see breakTargets); they are taken out again
# when the break ends (the statement stays in the cache)
BREAK_CODES = List.mutable()
breakArm = bodies, points, codes, tops ->
    if $brk.deadlock: return
    if $brk.end: return breakArmEnd(bodies, codes)
    rel = $brk.target - statements0().from + 1
    at = breakLine(bodies, tops, rel)
    $brk = Object.set($brk, {at=at})
    if not at: return
    breakTargets(bodies, tops, at).each: id, ns ->
        code = codes.get(id, null)
        if not code: continue
        _code_break(code, ns)
        BREAK_CODES.add(code)
# a breakpoint at the end of the innermost function (else block) that the last line of the
# statement is in, and that a comment asked for is in (indented deeper than its first line)
breakArmEnd = bodies, codes ->
    last = $brk.end[1]
    indent = $brk.end[2]
    lines = linesOf(statements0().text)
    var $best = null
    bodies.each: id, b ->
        if b.inline or b.stmts.size == 0 or b.line >= last or bodyEnd(lines, b.line) < last: continue
        if indent != null and indent <= indentOf(lines[b.line]): continue
        fn = b?function or false
        better = { not $best                                }: true
                 { fn != $best[3]                           }: fn
                 { b.line != $best[2].line                  }: b.line > $best[2].line
                 {                                          }: b.col > $best[2].col
        if better: $best = [id, b, fn]
    # none (the last line of a list, not of a body): in front of the statement below, if any
    code = $best and codes.get($best[1], null)
    if not code:
        S = $brk.S + 1
        if S <= BREAK_STATEMENTS[1].size: $brk = Object.set($brk, {S=S, target=BREAK_STATEMENTS[1][S].from, end=null})
        return
    $brk = Object.set($brk, {at=last})
    _code_break(code, [$best[2].stmts.size + 1])
    BREAK_CODES.add(code)

breakDisarm = ->
    BREAK_CODES.each: code -> _code_break(code, null)
    BREAK_CODES.clear

# the statements of the break: set by breakRunner
BREAK_STATEMENTS = List.mutable(null)
statements0 = -> BREAK_STATEMENTS[1][$brk.S]

# runs the statements from S on, as runUpTo does
breakRunner = statements, version ->
    BREAK_STATEMENTS[1] = statements
    catch: e -> breakDone(); throw e
    while cache.size < statements.size and not (cache.size > 0 and stopsRun(cache[-1])):
        if version != $version: break
        n = cache.size + 1
        prev = { cache.size > 0 }: cache[-1].frame
               {                }: true
        # (breakArmEnd can move the breakpoint to the statement below)
        prepare = { $brk and n == $brk.S }: breakArm
                  {                     }: null
        LIVE[1] = n
        res = runStatement(statements[n], prev, n <= $ranTo, prepare)
        LIVE[1] = null
        if version != $version:
            undo(res)
            break
        addResult(res)
        $ranTo = max($ranTo, cache.size)
    breakDone()

breakDone = ->
    LIVE[1] = null
    _break_set()
    breakDisarm()
    $runner = null
    $busy = false
    _break_signal()

# end a break: the stopped task aborted, the runner undoes its statement and ends
breakCancel = ->
    r = $runner
    if not r: return
    _break_set()
    at = _break_stopped()
    breakUnpause()
    if at and not _same(at[1], r): at[1].abort
    if LIVE[2]: _trace_stop(LIVE[2])
    _break_resume()
    try(r.value, null)
    breakDisarm()
    $brk = null

# while a task is stopped at a breakpoint, the other tasks of its statement are paused too (parked
# where they would next run, see _journal_pause), so what shows does not change while it is looked
# at; they run on with the stopped one, when stepping
var $brkPaused = null
# a task that stops pauses the tasks of its journal (the statement's), where they next run (see
# break_stop in src/trace.rs); they go on when it does
breakPause = ->
    j = LIVE[3] and LIVE[3].get("journal", null)
    if not j or not JOURNALS or not isDefined(_env.get("_journal_pause")): return
    _env["_journal_pause"](j)
    $brkPaused = j
breakUnpause = ->
    j = $brkPaused or (LIVE[3] and LIVE[3].get("journal", null))
    $brkPaused = null
    if not j or not JOURNALS or not isDefined(_env.get("_journal_resume")): return
    _env["_journal_resume"](j)

breakStep = req, statements ->
    at = _break_stopped()
    if $stepping or not $runner or not at: return {stale=true}
    $stepping = true
    how = req?how
    { how == "in"   }: _break_set(1)
    { how == "over" }: _break_set(2, at[5])
    { how == "out"  }: _break_set(3, at[5])
    {               }: _break_set(0)
    breakUnpause()
    _break_resume()
    _break_wait()
    $stepping = false
    breakResponse(statements)

# what the page gets when stopped (or done): allResults, and brk {line, col, kind, statement, from,
# depth, asked}: where it stopped (in front of the statement on line, col), the statement that has
# the stack (from, its first line); asked the line asked for. Done: brk null
breakResponse = statements ->
    at = _break_stopped()
    n = LIVE[1]
    if not at or not n:
        $brk = null
        return Object.set(allResults(statements), {brk=null})
    breakPause()
    trace = LIVE[2]
    shape = LIVE[3]
    t = Task.new(QUOTA, depth=DEPTH)
    t.run(-> peek(); summarize(_trace_runs(trace)))
    traces = try(t.value, [])
    partial = {source=statements[n].text, frame=null, status="paused", value="paused", id=null, bodies=shape.get("bodies", Map.mutable),
               points=shape.get("points", Map.mutable), traces=traces, module=shape.get("module", null)}
    entries = cache.toList + [partial]
    # where it stopped: the statement of a body (in the statement that defines it) or of statement n;
    # at the end of a body (kind "end"), its last statement with a line
    kind = at.get(6, null)
    var $where = null
    { at[3] }:
        entries.each: res, i ->
            b = (res?bodies or Map.mutable).get(at[3], null)
            if b:
                var $k = min(at[4], b.stmts.size)
                while $k > 1 and not b.stmts[$k][5]: $k -= 1
                st = b.stmts.get($k, null)
                if st and st[5]: $where = [i, st[5], st[6]]
                break
    {}:
        st = shape.get("tops", []).get(at[4], null)
        if st and st[1]: $where = [n, st[1], st[2]]
    var $line = statements[n].from
    var $col = 0
    if $where:
        $line = statements[$where[1]].from + $where[2] - 1
        _, c = lineCol(statements[$where[1]].text, $where[3])
        $col = c
    line = $line
    col = $col
    # the stack: it keeps the runs on it (see keepRuns); the frame that stopped has no call yet, its
    # place is the statement
    frames = try(errorFrames(_break_stack()), null) or []
    frames2 = { $where and frames.size > 0 and not frames[1]?gap }: [Object.set(frames[1], {offset=$where[3]})] + frames[2:]
              {                                                  }: frames
    stack = framesOf(statements, n, frames2, entries)
    # stopped where a deadlock happens: the error, a line for each task (see deadlockText)
    dl = { kind == "deadlock" }: (at.get(7, null) or [null])[1]
         {                    }: null
    # at the end of a function or a return: what it returns
    returns = { kind and not dl }: (at.get(7, null) or []).map(v -> preview(v)).join(", ")
              {                 }: null
    paused = { dl   }: try(deadlockText(deadlockSummary(dl), deadlockOf(dl), statements, entries), dl.msg)
             { kind }: "paused at line "
             {      }: "paused before line "
    said = { dl   }: null
           { kind }: [paused, line - statements[n].from + 1, ", returning $returns"]
           {      }: [paused, line - statements[n].from + 1, ""]
    res = allResults(statements, Object.set(partial, {stack=stack, value=paused, said=said}))
    Object.set(res, {brk={line=line, col=col, kind=kind or "statement", returns=returns, statement=n, from=statements[n].from, depth=at[5], asked=$brk.line, atEnd=false}})

# req: {source, line, mode, budget}; mode "break" runs to the line and pauses there (from scratch with
# req.fresh, see breakStart), "step" steps on from there (req.how), "edit" runs up to the statement on line, "all" runs
# everything, "restart" runs everything from scratch, "moreQuota" doubles the quota and time and
# runs everything (see outOfQuota), "error" stops at the statement on line (see pauseAll), "focus"
# focuses on a run (req.path, req.body, req.line, req.col: see focusEnter) and
# "focusEdit" calls it again as now written (req.line, req.col: where it starts now; focusRerun).
# With req.budget (ms), "all", "restart" and "moreQuota" answer once that much time has passed with
# what ran so far and more=true; the page then asks again ("all"), which goes on from there (the
# statements that ran are unchanged, so they are kept)
run = req ->
    statements = statementsOf(req.source or "")
    if req?mode == "step": return breakStep(req, statements)
    target = { req?mode == "edit" or req?mode == "error" }: statementAt(statements, req.line)
             {                                         }: statements.size

    $version += 1
    version = $version
    if $current: $current.abort
    if LIVE[3] and LIVE[3].get("journal", null): abortJournal(LIVE[3]["journal"])
    breakCancel()
    while $busy: Task.yield
    if version != $version: return {stale=true}

    $busy = true
    catch: e -> $busy = false; throw e
    if isList(req?keep): $keepIds = req.keep
    useFile(req)
    if req?mode == "focusEdit" and $focus:
        $focus = Object.set($focus, {result=focusRerun(statements, req.line, req.col, req.source, req?changes)})
        $busy = false
        return focusResponse(statements, null)
    resumeAll()
    leaveFocus()
    # a break with fresh runs from scratch too (Re-run with a breakpoint)
    if req?mode == "restart" or (req?mode == "break" and req?fresh): restart()
    else if localsChanged(): forgetRuns()
    $guarded = req?auto or false
    $tests = req?tests or false
    # a task that an earlier run left behind can have been stopped since
    if outside():
        res = stoppedOutside(null)
        if $guarded:
            $busy = false
            return res
    if req?mode == "break" or req?mode == "focus" or req?mode == "error": cancelLimitPaused()
    if req?mode == "moreQuota":
        resuming = canResumeLimit(statements)
        { resuming }:
            if not resumeLimitPaused(version):
                $busy = false
                return {stale=true}
        {}:
            cancelLimitPaused()
            $quota = null
            $time += EXTRA_TIME
    if req?mode == "break":
        return breakStart(statements, req.line, version, req.source or "", req?deadlock or false)
    if req?mode == "focus":
        if runUpTo(statements, statements.size, version):
            why = focusEnter(req, statements)
            if not why:
                $focus = Object.set($focus, {result=focusRerun(statements, req.line, req.col, req.source, req?changes)})
                $busy = false
                return focusResponse(statements, null)
            target = statements.size
            # not focused: run as before, and say why
            done = runUpTo(statements, target, version)
            $busy = false
            if not done: return {stale=true}
            return Object.set(allResults(statements), {focusError=why})
    budgeted = req?budget and (req?mode == "all" or req?mode == "restart" or req?mode == "moreQuota")
    deadline = { budgeted }: time() + req.budget / 1000
               {          }: null
    done = runUpTo(statements, target, version, deadline)
    if done and outside():
        line = { cache.size > 0 }: statements[cache.size].from
               {                }: null
        res = stoppedOutside(line)
        $busy = false
        return res
    rememberTops()
    if done and req?mode == "error":
        while cache.size > target: undo(cache.pop)
        pauseAll()
    $busy = false
    if not done: return {stale=true}
    if $more: return Object.set(allResults(statements), {more=true})
    allResults(statements)

# what the page gets after a run: the results of the statements that ran, and their runs
allResults = statements, extra(=null) ->
    entries = { extra }: cache.toList + [extra]
              {       }: cache.toList
    results = List.mutable
    entries.each: res, n ->
        stack = { res.status == "paused"                         }: res.stack
                { res.status == "error" or res.status == "limit" or (res.status == "fail" and isTest(res.source)) }: try(stackFor(statements, n), null)
                {                                                }: null
        # where a parse error is, in the document: {line, col}, col from 1
        at = res?errorAt
        errorAt = at and {line=statements[n].from + at.line - 1, col=at.col}
        h = res?hint
        hint = h and {line=statements[n].from + h.line - 1, col=h.col, insert=h.insert}
        # a deadlock: the summary, then a line for each task in it
        value = { res?deadlock }: try(deadlockText(res.value, res.deadlock, statements, entries), res.value)
                {              }: messageAt(res, statements[n].from)
        results.add({deadlock=(res?deadlock and true) or false, from=statements[n].from, line=statements[n].line, status=res.status, value=value, said=saidAt(res, statements[n].from), id=res.id, open=res?open or false, test=isTest(res.source), errVal=res?errVal or false, cause=res?cause or null, effects=res?effects or null, tasks=tasksOf(res?journal), print=res?print or null, shows=res?shows or null, passive=res?passive or false, values=res?values or null, stack=stack, errorAt=errorAt or null, hint=hint or null})
    # stopped at a statement that ran out of quota: where, and the quota it had
    what = { cache.size > 0 and cache[-1].value == "Out of time" }: "time"
           {                                                    }: "quota"
    quotaStop = { cache.size > 0 and outOfQuota(cache[-1]) and stopsRun(cache[-1]) }: {from=statements[cache.size].from, line=statements[cache.size].line, quota=cache[-1].quota, time=cache[-1].time, extra=EXTRA_TIME, what=what, resumable=(cache[-1]?resumable or false)}
                {                                          }: null
    # the script returned in the last statement that ran: where
    returned = { cache.size > 0 and (cache[-1]?returned or false) }: {from=statements[cache.size].from, line=statements[cache.size].line}
               {                                                 }: null
    {results=results.toList, total=statements.size, traced=traced(statements, entries, null), names=topNames(), quotaStop=quotaStop, returned=returned}

# the print sites that ran, so each can open the print log, also when the run that shows did not
# print there: [{site, line, col, end, count, first, last}], first and last the seq of its first
# and last line, summed over all statements (a function defined above prints in those below)
printSites = cache, points ->
    calls = Map.mutable
    cache.each: res ->
        sites = res?prints?sites
        if not sites: continue
        sites.each: site, c ->
            had = calls.get(site, null)
            calls[site] = { had }: [had[1] + c[1], had[2], c[3]]
                          {     }: c
    res = List.mutable
    calls.each: site, c ->
        p = points.get(site, null)
        if p and p.print: res.add({site=site, line=p.line, col=p.col, end=p.end, count=c[1], first=c[2], last=c[3]})
    res.toList

# what ran inside the statements that ran: {bodies, runs, prints}, prints as printSites. bodies are all functions, blocks,
# guards and scopes in them: [{id, line, col, inline, parent, names=[{name, line, col}]}] (parent 0
# when not inside another one, lines are lines of the document, names those the body defines). runs
# are those of the bodies not inside another one, counted over all statements (a function defined in
# one statement runs in the statements below it): [{body, count, runs=[{n, values=[{line, col, end,
# value, id, open, name, hidden, param, passive}], children}]}]; children are the runs of the bodies
# inside it, during that run, in the same form; name is the name a value is assigned to, hidden
# values (of parameters, marked param, and of functions defined in a body) are not shown after their
# line (the parameters show after the run pickers), passive ones only on hover
# entries are the results of the statements (cache); focus (see $focus) puts the re-run of the
# focused body in place of its run: the bodies and points inside it are those of the code as
# written now, the functions it called show their runs in it (marked rerun)
# the type of a traced value, for the page to remember which types a name had; null when it says nothing
typeOf = kept(=undefined) ->
    v = unkept(kept)
    { isUndefined(v) or v == null }: null
    {                             }: _type_name(v)
traced = statements, entries, focus ->
    bodies = List.mutable
    points = Map.mutable
    r = focus and focus.result
    rerun = r and r?newId
    # focused, the statements are as when focused, on the lines they are on now (r.lmap); the changed
    # functions that ran in the re-run (regions, see focusRerun) as compiled now
    lmap = r and r?lmap
    regions = (rerun and r.regions) or []
    # on the first line of the focused body, what is after where it starts is in it
    # (a point at where the body starts is a parameter of it, a body there the body itself)
    after = b, point, c -> b.col > c or (point and b.col == c)
    addBody = id, b, at, line, parent ->
        names = (b?names or []).map(x -> {name=x.name, line=x.line - b.line + line + at, col=x.col})
        bodies.add({id=id, line=line + at, col=b.col, inline=b.inline, fn=b?function or false, cls=b?cls or false, parent=parent, names=names.toList})
    addPoint = id, p, at, shift ->
        points[id] = {line=p.line + shift + at, col=p.col, end=p.end + shift + at, name=p?name, hidden=p?hidden or false, param=p?param or false, passive=p?passive or false, print=p?print or false, ret=p?ret or null, returns=p?returns or false, after=p?after or false, assert=p?assert or false, multi=p?multi or null}
    entries.each: res, n ->
        if not lmap:
            at = statements[n].from - 1
            res.bodies.each: id, b -> addBody(id, b, at, b.line, b.parent)
            res.points.each: id, p -> addPoint(id, p, at, 0)
            continue
        at0 = focus.oldStatements[n].from - 1
        newLine = l -> lmap.get(at0 + l, null)
        gs = regions.filter(g -> g.n == n and g.shown).toList
        inOld = g, b, point -> { g.focus }: (b.line > g.h0 and b.line <= g.e0) or (b.line == g.h0 and after(b, point, focus.col))
                               {         }: b.line >= g.h0 and b.line <= g.e0
        res.bodies.each: id, b ->
            if rerun and id == focus.body:
                addBody(id, Object.set(b, {col=r.col}), 0, r.line, b.parent)
                continue
            if gs.any(g -> inOld(g, b, false)): continue
            l = newLine(b.line)
            if l: addBody(id, b, 0, l, b.parent)
        res.points.each: id, p ->
            if gs.any(g -> inOld(g, p, true)): continue
            l = newLine(p.line)
            if l: addPoint(id, p, 0, l - p.line)
        gs.each: g ->
            inNew = b, point -> { g.focus }: (b.line > g.hh and b.line <= g.hh + g.len) or (b.line == g.hh and after(b, point, g.col))
                                {         }: b.line >= g.hh and b.line <= g.hh + g.len
            g.bodies.each: id, b ->
                if (g.focus and id == r.newId) or not inNew(b, false): continue
                parent = { g.focus and b.parent == r.newId }: focus.body
                         {                                }: b.parent
                addBody(id, b, 0, g.newAbs + b.line - g.hh, parent)
            g.points.each: id, p -> if inNew(p, true): addPoint(id, p, 0, g.newAbs - g.hh)
    # a return shows all values it returned, previews in values; its value (to hover) is the list
    # of them when there are several
    placeReturn = p, v ->
        previews = v?values or [v.value]
        {line=p.line, col=p.col, end=p.end, value=v.value, id=v.id, open=v.open, cause=v?cause or null, name=null, hidden=false, ret=true, values=previews}
    # the values of the names a multiple assignment assigned (`name, ins = parse(line)`), hidden: to
    # hover them, and to complete on them
    namesOf = run ->
        out = List.mutable
        run.values.each: v ->
            p = points.get(v.point, null)
            if not p or not p?multi or v?error: continue
            all = { v?values }: handles.get(v.id, [])
                  {          }: [handles.get(v.id, null)]
            p.multi.each: name, i ->
                if not name or i > all.size: continue
                x = all[i]
                out.add({type=typeOf(x), line=p.line, col=p.col, end=p.end, value=preview(x), id=keep(x), open=isContainer(x), name=name, hidden=true})
        out.toList
    place = run ->
        {n=run.n, seq=run?seq or null, rerun=run?rerun or false, threw=run?threw or false, values=run.values.map(v ->
                        p = points[v.point]
                        if not p: continue
                        # an error thrown there (origin), or passed on by a call that threw
                        if v?error: return {line=p.line, col=p.col, end=p.end, value=v.value, id=v.id, open=false, name=null, hidden=false, error=true, origin=v.origin}
                        # a print site shows what it printed in this run (its value is the entry)
                        e = { p.print }: handles.get(v.id, null)
                            {         }: null
                        { p.ret }: placeReturn(p, v)
                        { e and isObject(e) and isString(e?text) }:
                            {line=p.line, col=p.col, end=p.end, value=printPreview(e.text), id=keep(e.text), open=false, name=null, hidden=false, print={site=e.site, seq=e.seq}}
                        { p.assert }: {line=p.line, col=p.col, end=p.end, value="✓", id=null, open=false, name=null, hidden=false, assert=true}
                        # (returns: what a function returns, the value of its last statement)
                        {}: {type=p.name and typeOf(handles.get(v.id, NOVALUE)), line=p.line, col=p.col, end=p.end, value=v.value, id=v.id, open=v.open, cause=v?cause or null, name=p.name, hidden=p.hidden, param=p.param, passive=p.passive, values=v?values or null, ret=p?returns or false, after=p?after or false}
                    ).toList + namesOf(run), children=run.children.map(c -> {body=c.body, count=c.count, runs=c.runs.map(place)})}
    counts = Map.mutable(default=0)
    runs = Map.mutable: Map.mutable # body -> number -> run
    order = List.mutable
    entries.each: res ->
        res.traces.each: tr ->
            if counts[tr.body] == 0: order.add(tr.body)
            offset = counts[tr.body]
            tr.runs.each: run -> runs[tr.body][offset + run.n] = run
            counts[tr.body] += tr.count
    redone = Map.mutable
    if rerun:
        # the re-run in place of the run focused on, n as that run had: the call is the first run of
        # the body as compiled now (its ids are new each time), the runs after it are its recursive
        # calls (they run the new code too, see focusRerun), which show as the runs they replay
        path = focus.path
        again = r.run.get(1, null)
        at = again and again.runs.find(x -> x.n == 1)
        call = at and again.runs[at]
        first = runs[path[1][1]].get(path[1][2], null)
        if call and first:
            runs[path[1][1]][path[1][2]] = replaceRun(first, path, 2, Object.set(call, {n=path[-1][2], rerun=true}))
        # the functions it called, with their runs in it; but a function the focused run is in
        # (a block in a recursive function that calls it) keeps the run with the focused run in it
        onPath = Set.mutable
        path.each: step -> onPath.add(step[1])
        r.callees.each: c ->
            if onPath.has(c.body): continue
            if counts[c.body] == 0: order.add(c.body)
            m = Map.mutable
            c.runs.each: run -> m[run.n] = run
            runs[c.body] = m
            counts[c.body] = c.count
            redone[c.body] = true
    top = order.map(body ->
        count = counts[body]
        kept = List.mutable
        runs[body].keys.sort.each: n ->
            run = runs[body][n]
            kept.add(place(Object.set(run, {n=n})))
        {body=body, count=count, runs=kept.toList, rerun=redone.has(body)}
    )
    {bodies=bodies.toList, runs=top.toList, prints=printSites(entries, points)}

# run (as summarize gives it) with the run at path[i:] inside it replaced by replacement
replaceRun = run, path, i, replacement ->
    if i > path.size: return replacement
    step = path[i]
    children = run.children.map(tally ->
        if tally.body != step[1]: return tally
        Object.set(tally, {runs=tally.runs.map(r -> { r.n == step[2] }: replaceRun(r, path, i + 1, replacement)
                                                    {                }: r).toList})
    ).toList
    Object.set(run, {children=children})

# what the statements that ran printed, in order, as lines {seq, site, text}; where a statement
# printed too much to keep, a line {gap} says how many are left out. req: {seq}, the line to show:
# when there are too many lines, those around it. Returns {lines, before, after}, before and after
# the number of lines not sent
printLog = req ->
    lines = List.mutable
    var $at = 0
    # a top body counts its runs over all statements (see traced): a path starts in this statement
    counts = Map.mutable(default=0)
    cache.each: res ->
        entries, dropped = printsOf(res?prints)
        entries.each: e, n ->
            if n == PRINT_HEAD + 1 and dropped > 0: lines.add({gap=dropped})
            if e.seq == req?seq: $at = lines.size + 1
            path = (e?path or []).map(step, i ->
                { i == 1 }: [step[1], step[2] + counts[step[1]]]
                {        }: step)
            lines.add({seq=e.seq, site=e.site, text=e.text, path=path, kept=e?kept or false})
        res.traces.each: tr -> counts[tr.body] += tr.count
    if lines.size <= PRINT_SHOW: return {lines=lines.toList, before=0, after=0}
    center = { $at > 0 }: $at
             {         }: lines.size
    from = max(1, min(center - PRINT_SHOW // 2, lines.size - PRINT_SHOW + 1))
    to = from + PRINT_SHOW - 1
    {lines=lines.toList[from:to], before=from - 1, after=lines.size - to}

# ---- completion ----
# /complete answers what can be typed at the cursor: names (`Ha`), members (`m.`, `m["x"].`) or
# keys (`m["`). It never runs the script's code: the receiver is parsed and walked by `sample`,
# which only reads values (names, fields, indexes, first, last, keys, values) and knows what kind
# of value other methods give (`xs.filter(..)` is like xs but immutable, `s.split(..)` a list of
# strings).
# Names come from the locals the page sends (the function or block the cursor is in, from the run
# it shows), then the frame of the statements above the cursor, then the globals and modules.

COMPLETE_QUOTA = 200_000

# what a method gives when it cannot be read: "same" is like the receiver but immutable (a
# MutableList gives a List of the same things), "this" is the receiver itself, "item" is one of its
# items; otherwise a sample value of the type it gives
GIVES = Map.mutable
["filter", "sort", "reverse", "randomize", "slice", "union", "intersect", "difference"].each: n -> GIVES[n] = "same"
["filterInPlace", "sortInPlace", "reverseInPlace", "randomizeInPlace", "unionInPlace", "intersectInPlace", "differenceInPlace", "clone"].each: n -> GIVES[n] = "this"
["random", "min", "max", "pop", "remove", "median", "reduce"].each: n -> GIVES[n] = "item"
["map", "flatten", "keys", "values", "toList", "list"].each: n -> GIVES[n] = []
["split", "lines", "chars"].each: n -> GIVES[n] = [""]
GIVES["to"] = [1] # 1.to(5), without a block
["size", "sum", "count", "find", "mean", "indexOf", "abs", "floor", "ceil", "round", "hash", "sqrt", "time"].each: n -> GIVES[n] = 0
["join", "toString", "trim", "upper", "lower", "replace", "readString", "repr", "escape", "unescape", "times"].each: n -> GIVES[n] = ""
["has", "startsWith", "endsWith", "isEmpty", "exists"].each: n -> GIVES[n] = true
["toSet"].each: n -> GIVES[n] = [||]
["toMap"].each: n -> GIVES[n] = [a=1]
["toObject"].each: n -> GIVES[n] = {a=1}
["readBuffer", "toBuffer"].each: n -> GIVES[n] = Buffer.new

# what calling a global function gives, by its name
CALL_GIVES = Map.mutable
["repr", "toString", "String", "strftime"].each: n -> CALL_GIVES[n] = ""
["Number", "time", "random", "max", "min", "abs", "compare"].each: n -> CALL_GIVES[n] = 0
CALL_GIVES["Set"] = Set()
CALL_GIVES["Regex"] = Regex("x")

# classes are none of the other kinds of value; repr only for what is left, it can be slow
isClass = v(=undefined) ->
    if isUndefined(v) or v == null or isObject(v) or isFunction(v) or isString(v) or isNumber(v): return false
    if isList(v) or isMutableList(v) or isMap(v) or isMutableMap(v) or isSet(v) or isMutableSet(v): return false
    try(repr(v).startsWith("<Class@")) or false
isMapLike = v(=undefined) -> isMap(v) or isMutableMap(v)
isListLike = v(=undefined) -> isList(v) or isMutableList(v)

orNull = v(=undefined) ->
    if isUndefined(v): return null
    v

# a sample of what a receiver gives: {v, cls, base}, v the value (undefined when not known), cls
# set when it is an instance of that class we have no value of, base the text docs are found under
# (like "io.File"), or null
# (an object cannot hold undefined: it keeps value and has, and v gives undefined when not known;
# Object.get, as this.value would call a value that is a function)
sampleOf = value, has, cls, base -> {value=value, has=has, cls=cls, base=base or null, v=(-> bool(this.has, Object.get(this, "value"), undefined))}
known = v(=undefined), base -> sampleOf(orNull(v), isDefined(v), null, base)
UNKNOWN = sampleOf(null, false, null, null)
instanceOf = cls, base -> sampleOf(null, false, cls, base)

# one item of a list, set or map, to stand for all of them
anItem = v(=undefined) ->
    if isListLike(v): return v.get(1)
    if isMapLike(v): v.each: k, x -> return x
    if isSet(v) or isMutableSet(v): v.each: x -> return x
    undefined

# what a computing method (filter, sort, ...) gives of a mutable collection: the immutable kind;
# sort of a set gives a list, as of a Set
immutableOf = v(=undefined), name ->
    { isMutableList(v) }: v.toList
    { (isMutableSet(v) or isSet(v)) and name == "sort" }: v.toList
    { isMutableSet(v) }: v.toSet
    { isMutableMap(v) }: v.toMap
    {}: v

# the last value each name at the top had, also when the statement that defines it fails or did not
# run now: only used for its type
topSeen = Map.mutable
rememberTops = ->
    if cache.size == 0 or not isFrame(cache[-1].frame): return
    frame = cache[-1].frame
    var $i = 0
    while $i < frame.size:
        $i += 1
        v, name = frame.get($i)
        if name and isDefined(v) and v != null: topSeen[toString(name)] = v

# names in scope: locals (MutableMap name -> value), the frame, the names the script defines at the top
# that have no value now, the globals
lookup = scope, name ->
    if scope.locals.has(name):
        kept = scope.locals[name]
        if not isNovalue(kept): return known(unkept(kept), null)
        return lookupType(scope, name, scope.info[name])
    if scope.names.has(name): return known(unkept(scope.names[name]), null)
    if scope.found.tops.has(name): return lookupType(scope, name, null)
    g = _env.get(name)
    if isDefined(g): return known(g, name)
    m = try(lookupFrom(name, dirOf()), undefined)
    if isDefined(m): return known(m, name)
    UNKNOWN

# a sample for a name without a value in the run that shows, for its type: the value it had in
# another run (local.seen, see scopeOf, or topSeen), or what the code assigns to it now, whichever is the
# surest: a value seen, unless its line was edited since (local.changed). Names whose value is one seen are
# added to scope.old
lookupType = scope, name, local ->
    isKnown = r -> r.cls != null or (r.has and Object.get(r, "value") != null)
    seen = ->
        ids = { local }: local.seen
              {       }: []
        v = { local and ids.size > 0 }: unkept(handles.get(ids[min(scope.variant, ids.size)], NOVALUE))
            { local                  }: undefined
            {                        }: topSeen.get(name)
        if isUndefined(v): return UNKNOWN
        scope.old.add(name)
        asNow(v, scope)
    code = ->
        if scope.busy.has(name): return UNKNOWN # x = x + 1
        d = { local and isNumber(local.line) }: definitionAt(scope.found, local.line, name)
            { local                          }: null
            {                                }:
                n = scope.found.defs.find(d -> d.name == name and d.owner == null and scope.found.tops.has(name))
                n and scope.found.defs[n]
        if not d or d.kind != "value": return UNKNOWN
        ast = try(compiler.parse(d.value), null)
        if not ast or ast.body.size != 1: return UNKNOWN
        scope.busy.add(name)
        r = try(sample(ast.body[1], scope), UNKNOWN)
        scope.busy.del(name)
        r
    if local and not local.changed:
        r = seen()
        if isKnown(r): return r
    r = code()
    if isKnown(r): return r
    seen()

# a value of an earlier run: an object of a class of the script has the members its class has now
asNow = v, scope ->
    if _is_user_object(v):
        cls = unkept(scope.names.get(_type_name(v), NOVALUE))
        if isDefined(cls) and isUserClass(cls): return sampleOf(v, true, cls, null)
    known(v, null)

# the value of a literal in the parse tree, or undefined
literal = node ->
    { isNumber(node)      }: node
    { node == "true"      }: true
    { node == "false"     }: false
    { node == "null"      }: null
    { isObject(node) and node?type == "string" }: node.data
    { isObject(node) and node?type == "stringlist" }: ""
    {                     }: undefined

sample = node, scope ->
    lit = literal(node)
    if isDefined(lit): return known(lit, null)
    if isString(node): return lookup(scope, node)
    if not isObject(node): return UNKNOWN
    ty = node?type
    { ty == "ref" }: return lookup(scope, node.name)
    { ty == "list" }: return known(node.data.map(x -> orNull(sample(x, scope).v)), null)
    { ty == "set" }:
        set = try(node.data.map(x -> orNull(sample(x, scope).v)).toSet, null)
        if isSet(set): return known(set, null)
        return UNKNOWN
    { ty == "map" or ty == "object" }:
        m = Map.mutable
        node.data.each: e -> if isString(e?n) or isNumber(e?n): m[e.n] = orNull(sample(e.v, scope).v)
        { ty == "map" }: return known(m.toMap, null)
        {             }: return known(m.toObject, null)
    { ty == "method" or ty == "safemethod" }: return sampleMethod(node, scope)
    { ty == "call" }: return sampleCall(node, scope)
    { ty == "op" }:
        l = sample(node.lhs, scope).v
        { isNumber(l) }: return known(0, null)
        { isString(l) }: return known("", null)
        { isListLike(l) }: return known(l, null)
        {}: return UNKNOWN
    {}: return UNKNOWN

# the value of field `name` of v without calling anything, or undefined
fieldOf = v(=undefined), name ->
    { isObject(v) }:
        if Object.has(v, name): return Object.get(v, name)
        return undefined
    {}:
        _fields_of(v).each: kv -> if kv[1] == name: return kv[2]
        return undefined

sampleMethod = node, scope ->
    r = sample(node.target, scope)
    name = node.method
    args = (node?args or []).filter(a -> not a?n)
    v = r.v
    gives = GIVES.get(name)
    byName = ->
        { gives == "this" and (isDefined(v) or r.cls) }: return r
        { gives == "same" and isDefined(v) }: return known(immutableOf(v, name), r.base)
        { gives == "same" and r.cls }: return r
        { gives == "item" and isDefined(v) }: return known(anItem(v), null)
        { isDefined(gives) and gives != "same" and gives != "item" }: return known(gives, null)
        {}: return UNKNOWN
    if isUndefined(v): return byName()
    # a field (also of a module, like io.File)
    f = fieldOf(v, name)
    # a function in a field is called: it is not known what it gives
    if isDefined(f) and (_type_name(f) == "Function" or _type_name(f) == "Native"): return byName()
    if isDefined(f):
        base = { r.base and isObject(v) }: "$(r.base).$name"
               {                       }: null
        return known(f, base)
    # indexing reads the value; a missing key or index stands for any of them
    { name == "get" and args.size == 1 and (isListLike(v) or isMapLike(v) or isString(v)) }:
        key = sample(args[1].v, scope).v
        x = { isDefined(key) }: v.get(key)
            {                }: undefined
        if isDefined(x): return known(x, null)
        if isString(v): return known(' ', null)
        return known(anItem(v), null)
    { name == "slice" and (isListLike(v) or isString(v)) }: return r
    { name == "first" and isListLike(v) }: return known(v.get(1), null)
    { name == "last" and isListLike(v)  }: return known(v.get(-1), null)
    { (name == "keys" or name == "values") and isMapLike(v) }:
        { name == "keys" }: return known(v.keys, null)
        {                }: return known(v.values, null)
    # a new instance of a class
    { name == "new" and isClass(v) }: return instanceOf(v, r.base)
    {}: return byName()

sampleCall = node, scope ->
    target = node.target
    r = sample(target, scope)
    v = r.v
    # globals like repr and Number, unless the script redefined them
    if isObject(target) and target?type == "ref" and isDefined(CALL_GIVES.get(target.name)):
        if not scope.locals.has(target.name) and not scope.names.has(target.name): return known(CALL_GIVES[target.name], null)
    { isClass(v) }: return instanceOf(v, r.base)
    # objects used as classes, like io.File: an instance has the same methods
    { isObject(v) and Object.has(v, "class") }: return known(v, r.base)
    {}: return UNKNOWN

# the frame of the statements above the cursor: the statement the cursor is in, when it ran as it
# is now, or the one above it; or null
frameAt = source, line ->
    statements = statementsOf(source)
    at = statementAt(statements, line)
    entry = cache.get(at, null)
    above = min(at - 1, cache.size)
    usable = { entry and entry.source == statements.get(at, {text=null}).text }: entry
             { above >= 1                                                     }: cache.get(above, null)
             {                                                               }: null
    if not usable or not isFrame(usable.frame): return null
    usable.frame

# the names of the frame of the statements above the cursor: MutableMap name -> value
frameNames = source, line ->
    names = Map.mutable
    frame = frameAt(source, line)
    if not frame: return names
    var $i = 0
    while $i < frame.size:
        $i += 1
        v, name = frame.get($i)
        if name: names[toString(name)] = storable(v)
    names

# a completion option for the page: label, type (for its icon), detail, doc (a key of /docs), boost
kindOf = v(=undefined) ->
    { isClass(v)                              }: "class"
    { isFunction(v) or _type_name(v) == "Native" }: "function"
    { isObject(v) and Object.has(v, "class")  }: "class"
    { isObject(v) and Object.has(v, "call")   }: "class"
    {                                         }: "variable"

describeValue = v(=undefined) ->
    if kindOf(v) != "variable": return null
    preview(v, 30)

# (or, for what the script defines, the doc itself, see userDoc)
option = label, type, detail, doc, boost ->
    o = {label=label, type=type}
    o = { detail }: Object.set(o, "detail", detail)
        {        }: o
    o = { doc }: Object.set(o, "doc", doc)
        {     }: o
    Object.set(o, "boost", boost or 0)

nameOptions = scope ->
    seen = Map.mutable
    res = List.mutable
    add = name, type, detail, doc, boost ->
        if seen.has(name) or not completion.isIdent(name): return
        seen[name] = true
        res.add(option(name, type, detail, doc, boost))
    scope.order.each: name ->
        v = unkept(scope.locals[name])
        add(name, kindOf(v), describeValue(v), valueDoc(v, scope), 3)
    scope.names.each: name, kept ->
        v = unkept(kept)
        add(name, kindOf(v), describeValue(v), valueDoc(v, scope), 2)
    res.toList

# the globals, modules and keywords, which do not change; made once, and sent once (by /docs)
var $staticOptions = null
staticOptions = ->
    if $staticOptions: return $staticOptions
    seen = Map.mutable
    res = List.mutable
    add = name, type, detail, doc, boost ->
        if seen.has(name): return
        seen[name] = true
        res.add(option(name, type, detail, doc, boost))
    completion.globalNames().each: name -> add(name, kindOf(_env[name]), null, completion.findDoc([name]), 0)
    completion.moduleNames().each: name -> add(name, "namespace", "module", completion.findDoc([name]), 0)
    completion.keywords.each: name -> add(name, "keyword", null, null, -1)
    $staticOptions = res.toList

memberOptions = r, scope ->
    v = r.v
    target = { r.cls }: r.cls
             {      }: v
    if isUndefined(target): return []
    res = List.mutable
    completion.membersOf(target).each: name, kind ->
        if name == "call" or name == "class": continue
        # an instance of a class we have no value of has its methods and fields, not its statics
        if r.cls and kind == "static": continue
        doc = memberDoc(r, name, scope)
        { kind == "field" and isDefined(v) }:
            f = fieldOf(v, name)
            if isUndefined(f):
                res.add(option(name, "property", null, doc, 1))
                continue
            type = { kindOf(f) == "variable" }: "property"
                   {                         }: kindOf(f)
            # what a value of another run holds is not what it holds now
            detail = { scope.old.size == 0 }: describeValue(f)
                     {                     }: null
            res.add(option(name, type, detail, doc, 1))
        { kind == "field"  }: res.add(option(name, "property", null, doc, 1))
        { kind == "static" }: res.add(option(name, "function", null, doc, 0))
        {}: res.add(option(name, "method", null, doc, 0))
    res.toList

keyOptions = r, scope ->
    v = r.v
    res = List.mutable
    detailOf = x -> { scope.old.size == 0 }: preview(x, 30)
                    {                     }: null
    add = k, x -> if isString(k) and res.size < CHILDREN: res.add(option(k, "property", detailOf(x), null, 0))
    { isMapLike(v) }: v.each: k, x -> add(k, x)
    { isObject(v)  }: Object.each(v): k, x -> if k != "class": add(k, x)
    {}: null
    res.toList

# the names at the cursor: those of locals [{name, id}] the page sent, and of the statements above;
# found are the definitions in the source (scriptDefinitions). A local without a value in the run that
# shows has seen, ids of values it had in other runs, one of each type (at most 3): variant says
# which of them to use; changed when its line was edited since, line where it is defined
variantsOf = req -> max(1, (req?locals or []).map(l -> { l?id }: 0
                                                       {      }: (l?seen or []).size).toList.add(1).max)
scopeOf = req, found, variant ->
    info = Map.mutable
    locals = Map.mutable
    order = List.mutable
    (req?locals or []).each: l ->
        if not isString(l?name) or locals.has(l.name): continue
        locals[l.name] = { l?id }: handles.get(l.id, NOVALUE)
                         {       }: NOVALUE
        info[l.name] = {seen=l?seen or [], changed=l?changed or false, line=l?line or null}
        order.add(l.name)
    {info=info, variant=variant, old=Set.mutable, busy=Set.mutable, locals=locals, order=order, names=frameNames(req.source or "", req.line or 1), found=found, source=req.source or ""}

# req: {source, line, kind ("name", "member" or "key"), receiver (text), locals [{name, id}]}
complete = req ->
    found = scriptDefinitions(req.source or "")
    t = Task.new(COMPLETE_QUOTA, depth=DEPTH)
    t.run(->
        peek()
        if req.kind == "name": return nameOptions(scopeOf(req, found, 1))
        ast = compiler.parse(req.receiver)
        # the options for each type the receiver had
        labels = Set.mutable
        res = List.mutable
        1.to(variantsOf(req)): variant ->
            scope = scopeOf(req, found, variant)
            r = { ast.body.size == 1 }: sample(ast.body[1], scope)
                {                    }: UNKNOWN
            options = { req.kind == "key" }: keyOptions(r, scope)
                      {                   }: memberOptions(r, scope)
            options.each: o ->
                if labels.has(o.label): continue
                labels.add(o.label)
                res.add(o)
        res.toList
    )
    catch: e -> return {options=[], error=messageOf(e)}
    {options=t.value}

# ---- docs ----
# /doc gives the docs of a name or member: those of the doc index by its key ("List.map"), and for a
# function or class of the script (or of a file it loaded) its parameters and the comment above it,
# as {key, sig, text}. Which one it is follows from the value, as for completion, so nothing is run.

# the definitions in the source of the script (completion.definitions), for the last source asked
var $definitionsOf = null
var $definitions = null
scriptDefinitions = source ->
    if $definitionsOf != source:
        $definitions = completion.definitions(source)
        $definitionsOf = source
    $definitions

userDoc = d ->
    key = { d.owner }: "$(d.owner).$(d.name)"
          { d.kind == "class" }: "class $(d.name)"
          {         }: d.name
    {key=key, sig=d.sig, text=d.text.join("\n")}
indexDoc = key -> {key=key, sig=completion.docSig(key), text=completion.docText(key).join("\n")}

# the definitions in a file the script loaded, by its path; read again when it changed
fileDefinitions = Map.mutable
definitionsIn = path ->
    if not path.startsWith("/") or not path.endsWith(".tl"): return null
    mtime = try(_Path_stat(path).mtime, null)
    had = fileDefinitions.get(path, null)
    if had and had[1] == mtime: return had[2]
    found = try(completion.definitions(io.File(path).readString), null)
    if found: fileDefinitions[path] = [mtime, found]
    found

# the definition on a line, or null; name may be null (any)
definitionAt = found, line, name ->
    at = found.defs.find(d -> d.line == line and (name == null or d.name == name))
    { at }: found.defs[at]
    {    }: null

# the doc of a function or class by its value, when the script or a file it loaded defines it, or null
valueDoc = v(=undefined), scope ->
    { isUndefined(v) }: return null
    { isUserClass(v) }:
        name = _type_name(v)
        at = scope.found.defs.find(d -> d.kind == "class" and d.name == name)
        { at }: return userDoc(scope.found.defs[at])
        {    }: return null
    { _type_name(v) != "Function" }: return null
    {}: null
    file = closureFile(v)
    line = closureLine(v)
    if not isString(file) or not isNumber(line): return null
    var $n = null
    cache.each: r, i -> if r?module == file: $n = i
    d = { $n }:
            s = statementsOf(scope.source).get($n, null)
            # not when it was edited since it ran: its lines may be others now
            s and s.text == cache[$n].source and definitionAt(scope.found, s.from + line - 1, null)
        {    }:
            in = definitionsIn(file)
            in and definitionAt(in, line, null)
    { d }: userDoc(d)
    {   }: null
closureFile = f -> f.file
closureLine = f -> f.line

# the doc of member name of r (a sample): a key of the index, or the doc of what the script defines; or null
memberDoc = r, name, scope ->
    target = { r.cls }: r.cls
             {      }: r.v
    if isUndefined(target): return null
    if _is_user_object(target) or isUserClass(target):
        d = completion.memberDefinition(scope.found, _type_name(target), name)
        { d }: return userDoc(d)
        {   }: return null
    key = completion.findDoc(completion.docKeysFor(r.base or "?", target, name))
    if key: return key
    doc = valueDoc(fieldOf(target, name), scope)
    { doc and r.base }: Object.set(doc, "key", "$(r.base).$name")
    {                }: doc

# req: {source, line, locals, name, receiver, defLine}: name as written, after receiver (text) when it
# is a member (receiverId its value, when the page has it); defLine the line that defines it, when the page found one. Returns {docs, guess, old}: old
# when its type is from another run than the one that shows (more docs when it had several), guess
# when the value of the receiver is not known, docs are then of all members with that name
MAX_GUESSES = 6
COMMON_TYPES = ["String", "List", "Map", "Set", "Number"] # their docs come first in a guess
docOf = req ->
    found = scriptDefinitions(req.source or "")
    t = Task.new(COMPLETE_QUOTA, depth=DEPTH)
    t.run(->
        peek()
        all = List.mutable
        var $old = false
        1.to(variantsOf(req)): variant ->
            scope = scopeOf(req, found, variant)
            res = docIn(req, found, scope)
            if res.guess or res.docs.size == 0:
                if variant == 1 and variantsOf(req) == 1: return res
                continue
            if scope.old.size > 0: $old = true
            res.docs.each: d -> if not all.any(x -> x.key == d.key): all.add(d)
        if all.size == 0: return docIn(req, found, scopeOf(req, found, 1))
        {docs=all.toList, guess=false, old=$old}
    )
    catch: e -> return {docs=[], guess=false, error=messageOf(e)}
    t.value

docIn = req, found, scope ->
    name = req.name
    asDocs = doc -> { doc == null   }: {docs=[], guess=false}
                    { isString(doc) }: {docs=[indexDoc(doc)], guess=false}
                    {               }: {docs=[doc], guess=false}
    defined = { isNumber(req?defLine) }: definitionAt(found, req.defLine, name)
              {                       }: null
    if not isString(req?receiver):
        isLocal = scope.locals.has(name)
        if isLocal or scope.names.has(name):
            v = lookup(scope, name).v
            doc = valueDoc(v, scope)
            if doc: return asDocs(doc)
        # a value says nothing by its definition, but for the comment above it
        if defined and (defined.kind != "value" or defined.text.size > 0): return asDocs(userDoc(defined))
        if isLocal or defined or req?defLine or scope.names.has(name): return asDocs(null)
        return asDocs(completion.findDoc([name]))
    ast = try(compiler.parse(req.receiver), null)
    receiver = { req?receiverId }: unkept(handles.get(req.receiverId, NOVALUE))
               {                }: undefined
    r = { isDefined(receiver) }: known(receiver, null)
        { ast and ast.body.size == 1 }: sample(ast.body[1], scope)
        {                            }: UNKNOWN
    if isDefined(r.v) or r.cls: return asDocs(memberDoc(r, name, scope))
    keys = completion.docKeysNamed(name)
    common = COMMON_TYPES.map(t -> "$t.$name").filter(k -> keys.find(k))
    docs = found.defs.filter(d -> d.owner and d.name == name).map(userDoc) + (common + keys.filter(k -> not common.find(k))).map(indexDoc)
    {docs=docs[:MAX_GUESSES], guess=docs.size > 0, more=max(0, docs.size - MAX_GUESSES)}

# the value of a variable, for hovering it: req {id} a value traced in a run (a local of a function
# or block), or {name, source, line} a name of the statements above line. Returns {found, value,
# id, open}
valueOf = req ->
    t = Task.new(COMPLETE_QUOTA, depth=DEPTH)
    t.run(->
        peek()
        names = { req?id }: null
                {       }: frameNames(req.source or "", req.line or 1)
        if names and not names.has(req?name or ""): return {found=false}
        v = { req?id }: handles.get(req.id)
            {       }: names[req.name]
        {found=true, value=preview(v), id=keep(v), open=isContainer(v), errVal=isErrorValue(v), cause=causeOf(v)}
    )
    catch: e -> return {found=false, error=messageOf(e)}
    t.value

# the value of an expression the mouse is on (`l.size`, `m["x"].keys`), for hovering it: req {text,
# source, line, locals [{name, id}]}. Names are the locals (traced values of the run that shows), then
# those of the statements above line. It runs with a quota, an
# undo journal that puts back what it changed, and the tape, so io is replayed; print prints nothing.
# Returns {found, value, id, open, status}
evalHover = req ->
    while $busy: Task.yield
    $busy = true
    catch: e -> $busy = false; return {found=true, status="error", value=messageOf(e)}
    locals = Map.mutable
    (req?locals or []).each: l ->
        if not isString(l?name) or not l?id or locals.has(l.name): continue
        v = handles.get(l.id)
        if isDefined(v): locals[l.name] = v
    names = frameNames(req.source or "", req.line or 1)
    quiet = (-> null)
    env = name ->
        { locals.has(name) }: unkept(locals[name])
        { names.has(name)  }: unkept(names[name])
        { name == "print"  }: quiet
        {                  }: undefined
    journal = newJournal()
    t = Task.new(COMPLETE_QUOTA, depth=DEPTH, journal=journal, tape=$tape)
    t.run(->
        peek()
        v = (req.text or "").eval(env)
        [storable(v), preview(v)]
    )
    res = try(t.value, null)
    # the handler on its own line: `catch: e -> return x; t.value` would make t.value part of it
    err = { res }: null
          {     }: (catch: e -> return messageOf(e)
                    t.value)
    undo({{ journal }})
    $busy = false
    if err:
        status = { isLimit(err) }: "limit"
                 {              }: "error"
        return {found=true, status=status, value=err}
    {found=true, status="ok", value=res[2], id=keep(res[1]), open=isContainer(res[1]), errVal=isErrorValue(res[1]), cause=causeOf(res[1])}

# debug info for an Error / DeadlockError value (caught, or from task.result), or for an undefined with
# a cause, where that came from (undef):
# req: {id, source}; returns {value, stack, from, line, deadlock, undef, tasks, traced}
errorValue = req ->
    v = handles.get(req?id)
    if not isErrorValue(v): return {error="not an error with a stack"}
    statements = statementsOf(req.source or "")
    var $entries = cache.toList
    modules = Map.mutable
    $entries.each: r, i -> if r?module: modules[r.module] = i
    rebuilt = Set.mutable
    buildStack = st ->
        frames = try(errorFrames(st), null)
        if not frames or frames.size == 0: return null, null
        var $stmt = $entries.size
        frames.each: f ->
            if f?file and modules.has(f.file): $stmt = modules[f.file]
        if $stmt >= 1 and $stmt <= cache.size and not rebuilt.has($stmt):
            raw = cache[$stmt]?rawRuns
            if raw:
                t = Task.new(QUOTA, depth=DEPTH)
                t.run(-> peek(); summarize(raw))
                traces = try(t.value, null)
                if traces:
                    cache[$stmt] = Object.set(cache[$stmt], {traces=traces})
                    $entries = cache.toList
            rebuilt.add($stmt)
        return framesOf(statements, $stmt, frames, $entries), $stmt
    if isList(v?cycle):
        dl = try(deadlockOf(v), null)
        text = { dl }: try(deadlockText(deadlockSummary(v), dl, statements, $entries), messageOf(v))
               {    }: messageOf(v)
        tasks = List.mutable
        var $mainStack = null
        var $mainStmt = null
        v.cycle.each: c, idx ->
            st, at = buildStack(c.stack)
            d = dl and dl[idx]
            lineText = (
                if not d: return c.text
                modAt = d.at and modules.get(d.at.file, null)
                if not modAt: return deadlockLine(d)
                ln, _ = lineCol(statements[modAt].text, d.at.offset)
                deadlockLine(d, statements[modAt].from + ln - 1)
            )
            tasks.add({name=c?name or "task $idx", text=lineText, threw=c.threw, stack=st})
            if c.threw and st: $mainStack = st; $mainStmt = at
        if not $mainStack and v?stack:
            $mainStack, $mainStmt = buildStack(v.stack)
        if not $mainStack:
            tasks.each: tk, idx ->
                if not $mainStack and tk.stack:
                    $mainStack = tk.stack
                    _, $mainStmt = buildStack(v.cycle[idx].stack)
        if not $mainStack: return {error="this error has no frames in the script"}
        st = statements[$mainStmt]
        return {value=text, stack=$mainStack, from=st.from, line=st.line, deadlock=true, tasks=tasks.toList, traced=traced(statements, $entries, null)}
    stack, stmt = buildStack(v.stack)
    if not stack: return {error="this error has no frames in the script"}
    st = statements[stmt]
    text = { isNovalue(v) }: "undefined: " + v.msg
           {              }: messageOf(v)
    {value=text, stack=stack, from=st.from, line=st.line, deadlock=false, undef=isNovalue(v), tasks=null, traced=traced(statements, $entries, null)}

# the names the script defines at the top, those of the frame of the last statement that ran
topNames = ->
    if cache.size == 0 or not isFrame(cache[-1].frame): return []
    frame = cache[-1].frame
    names = List.mutable
    var $i = 0
    while $i < frame.size:
        $i += 1
        v, name = frame.get($i)
        if name: names.add(toString(name))
    names.toList

# what the page loads once: the doc index (key -> [signature, text]) and the options for the
# global names, modules and keywords (the names /complete gives are only those of the script)
docIndex = ->
    docs = Map.mutable
    completion.docKeys().each: k -> docs[k] = [completion.docSig(k), completion.docText(k).join("\n")]
    {docs=docs, globals=staticOptions()}

# ---- the file being edited ----

# the script that runs now, absolute, or null when that is the scratch file; the page says which with each run,
# as it has several files open
var $file = fileArg and not io.Path(absolute(fileArg)).isDir and absolute(fileArg) or null
SCRATCH = "$(io.getenv("HOME") or cwd)/.tlscratch.tl"

# scripts expect to find their input files next to them; the scratch file runs where tl started
dirOf = -> { $file }: dirname($file)
           {       }: cwd

# the files the page shows: those in the directory given, else where tl was started, or when the file is not in there,
# next to the file. Not in the browser build, which has no files of its own (the page can find a WebDAV server)
ROOT = { fileArg and not $file                     }: absolute(fileArg)
       { $file and not $file.startsWith("$cwd/") }: dirname($file)
       {                                         }: cwd
STORE = { system?platform != "web" }: filestore.Store(ROOT)
        {                          }: null

source = f(=null) ->
    f = f or $file or SCRATCH
    if not io.Path(f).exists: return ""
    io.File(f).readString

# file as the user reads it, path absolute (the scratch file's when there is no file); files: where the page can
# get at the others, start the path in there of the file tl was started with
# (started with a directory: the page shows the list of files)
OPEN = (fileArg and not $file) or false
fileInfo = -> {file=($file and shown($file)) or null, path=$file or SCRATCH, scratchPath=SCRATCH, scratch=not $file, cwd=cwd,
    files=(STORE and {root=ROOT, start=($file and STORE.relative($file)) or null, open=OPEN}) or null}

# the script to run from now on, req.path (absolute), and the texts of other files that are not saved (req.unsaved).
# What a script read stays on a tape of its own, so coming back to it does not do all that again; Re-run does
tapes = Map.mutable
useFile = req ->
    $unsaved = { isDefined(req?unsaved) and req?unsaved != null }: Object.toMap(req.unsaved)
               {                                               }: [=]
    if not isString(req?path): return
    file = { req.path == SCRATCH }: null
           {                     }: req.path
    if file == $file: return
    forgetRuns()
    if TAPES:
        tapes[$file or SCRATCH] = $tape
        $tape = tapes.get(req.path, null) or _env["_tape_new"]()
    $file = file
    try(io.chdir(dirOf()))

# save and reload (while working on the editor or tl itself): write the source, reply, then replace
# this process with a fresh `tl --editor` of the same binary, file and port. An exec keeps the pid,
# the terminal and Ctrl-C, and closes every fd above 2 (tl opens them close-on-exec), so the port is free
# for the new one at once (SO_REUSEADDR). The page polls /boot until the id changes, then reloads
BOOT = "$(io.pid())-$(time())"
reload = req ->
    exe = system?exe
    if not exe: return {error="cannot tell where the tl binary is"}
    if isString(req?scratch): io.File(SCRATCH).write(req.scratch)
    f = fileArg and absolute(fileArg)
    !(
        catch: e -> print "hotel live editor: reload failed: $(try(e.msg, e))"
        Task.sleep(0.2) # let the reply go out first
        print "hotel live editor: reloading $exe"
        io.chdir(cwd)
        { f }: _io_exec(exe, "--editor", f, "$($port)")
        {   }: _io_exec(exe, "--editor", "$($port)")
    )
    {reloading=true}

# a new build: the files this editor runs from are the tl binary, the modules (of the server and of
# the scripts) and the editor's own; the page asks every second which of them changed since this
# server started, and then offers to save and reload (above)
BUILD_EXT = [".tl", ".tlb", ".html", ".js", ".css"]
buildFiles = ->
    files = List.mutable
    if system?exe: files.add(system.exe)
    [dirname(here), here].each: d ->
        io.Dir(d).each: n -> if BUILD_EXT.any(e -> n.endsWith(e)): files.add("$d/$n")
    files
buildStamps = ->
    stamps = Map.mutable
    buildFiles().each: f -> stamps[f] = _Path_stat(f).mtime
    stamps
STARTED = buildStamps()
buildChanged = ->
    now = buildStamps()
    changed = List.mutable
    # the script being edited is not part of it, also when it is in there (example.tl)
    now.each: f, t -> if f != $file and STARTED.get(f, null) != t: changed.add(shown(f))
    STARTED.each: f, t -> if f != $file and not now.has(f): changed.add(shown(f))
    {changed=changed.sort}

# the scratch file keeps what was typed, it is saved on every run
autosave = req ->
    scratch = { isString(req?path) }: req.path == SCRATCH
              {                    }: not $file
    # (switch: the page only says which file it shows now)
    if scratch and isString(req?source) and not (req?switch or false): io.File(SCRATCH).write(req.source)

# ---- what the page asks ----

# a canvas shows what statements drew, also those undone since; after a run it shows what the
# statements that ran drew (see src/natives/canvas.rs). Not after a run up to an edit, or
# one that stopped at its deadline: the page runs the rest soon after, and what that draws again is
# not drawn twice.
settleFn = vmNative("_canvas_settle")
settleCanvases = req, res -> if isDefined(settleFn) and req?mode != "edit" and not res?more: settleFn()

JSON = "application/json; charset=utf-8"

# the answer to url as [content type, text], or null when there is none; body gives what the page
# sent with it (parsed json), the same for http and the browser (below)
handle = url, body ->
    peek()
    try(io.chdir(dirOf()))
    if STORE and url.startsWith("/files/"):
        res = filestore.answer(STORE, url[8:], body())
        return res and [JSON, json.toString(res)]
    { url == "/source"  }: return [JSON, json.toString(Object.set(fileInfo(), {source=source(), scratchSource=source(SCRATCH)}))]
    { url == "/run"     }: req = body(); autosave(req); res = run(req); settleCanvases(req, res); return [JSON, json.toString(res)]
    { url == "/prints"  }: return [JSON, json.toString(printLog(body()))]
    { url == "/inspect" }: return [JSON, json.toString(inspect(body()))]
    { url == "/error"   }: return [JSON, json.toString(errorValue(body()))]
    { url == "/drawing" }: return [JSON, drawing(body())]
    { url == "/copy"    }: return [JSON, json.toString(copy(body()))]
    { url == "/eval"    }: return [JSON, json.toString(evalHover(body()))]
    { url == "/value"   }: return [JSON, json.toString(valueOf(body()))]
    { url == "/complete" }: return [JSON, json.toString(complete(body()))]
    { url == "/doc"     }: return [JSON, json.toString(docOf(body()))]
    { url == "/docs"    }: return [JSON, json.toString(docIndex())]
    # the scratch file, when it does not run (it is saved as it runs)
    { url == "/scratch" }: autosave({path=SCRATCH, source=body().source}); return [JSON, "{}"]
    { url == "/outside" }: return [JSON, json.toString({outside=outside()})]
    { url == "/reload"  }: return [JSON, json.toString(reload(body()))]
    { url == "/boot"    }: return ["text/plain; charset=utf-8", BOOT]
    { url == "/build"   }: return [JSON, json.toString(buildChanged())]
    null

# in the browser (the Rust VM in wasm) the page asks through the host instead of http (see
# src/host.rs and web/hotel.js): each request in a task of its own, as http does
if system?platform == "web":
    loop:
        req = _host_request()
        !(
            text = (
                catch: e -> return json.toString({error=try(e.msg, toString(e))})
                res = handle(req[2], -> (req[3] and json.parse(req[3])) or null)
                { res }: res[2]
                {     }: json.toString({error="not found: $(req[2])"})
            )
            _host_reply(req[1], text)
        )

# ---- http ----

reply = conn, type, body ->
    conn.setContentType(type)
    conn.write(body)

# the first free port from the one asked for
listen = ->
    var $at = port
    loop:
        server = try(http.Server.new($at, host="127.0.0.1"))
        if server: return server, $at
        if $at >= port + 9: Error("no free port in $port..$($at)").throw
        $at += 1

server, actualPort = listen()
$port = actualPort
print "hotel live editor: http://localhost:$actualPort/"
{ $file   }: print "editing $(shown($file))"
{ fileArg }: print "editing the files in $ROOT"
{         }: print "editing the scratch file $SCRATCH"

# A page of another site must not get at the files here, nor run code: a request says which host it was sent to (a
# name that its owner made to point here is not ours, DNS rebinding) and which page it is from
LOCAL = Regex("^(https?://)?(localhost|127\\.0\\.0\\.1|\\[::1\\])(:[0-9]+)?$")
fromHere = headers ->
    var host = null
    var origin = null
    headers.each: k, v ->
        if k.lower == "host": host = v
        if k.lower == "origin": origin = v
    (host == null or LOCAL.match(host.lower)) and (origin == null or origin.lower == "http://$((host or "").lower)")

server.serve: conn ->
    url = try(conn.url.path)
    if not url: return # a connection without a request, like a port check
    if not fromHere(conn.headers):
        conn.status = 403
        return reply(conn, "text/plain", "this editor only answers pages of its own, on localhost")
    { url == "/"        }: return reply(conn, "text/html; charset=utf-8", io.File("$here/index.html").readString)
    { url == "/reference.html" }:
        ref = "$here/../../target/web/reference.html"
        if io.Path(ref).isFile: return reply(conn, "text/html; charset=utf-8", io.File(ref).readString)
        if io.Path("$here/reference.html").isFile: return reply(conn, "text/html; charset=utf-8", io.File("$here/reference.html").readString)
        return reply(conn, "text/plain", "reference.html not built yet (run ./tl web/site/build.tl)")
    { url == "/editor.css" }: return reply(conn, "text/css; charset=utf-8", io.File("$here/editor.css").readString)
    { url == "/editor.js" }: return reply(conn, "text/javascript; charset=utf-8", io.File("$here/editor.js").readString)
    { url == "/files.js" }: return reply(conn, "text/javascript; charset=utf-8", io.File("$here/files.js").readString)
    { url == "/edits.js" }: return reply(conn, "text/javascript; charset=utf-8", io.File("$here/edits.js").readString)
    res = handle(url, -> conn.body)
    { res }: reply(conn, res[1], res[2])
    {     }: conn.status = 404; reply(conn, "text/plain", "not found")
