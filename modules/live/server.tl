# hotel live editor: runs a script top-level statement by statement, keeps the result of each,
# and serves a CodeMirror page (index.html) that shows those values next to the code.
#
# usage: tl --editor [script.tl] [port]       (or: tl modules/live/server.tl [script.tl] [port])
#        tl --editor 9000                     the scratch file on port 9000
# then open the url it prints. Without a script it edits a scratch file, ~/.tlscratch.tl, which
# is saved as you type and can be saved under a name with "Save as".
#
# Every statement runs in its own Task with a quota and a recursion limit, so endless loops and
# endless recursion are stopped and shown, instead of hanging the editor. The frame after each
# statement is cached; editing a statement re-runs it from the frame of the statement above.
# Mutable values are not snapshotted yet, so re-running a statement that mutates something
# (`m[k] += 1`) repeats that mutation; the Restart button runs everything fresh.
#
# Inside functions and blocks, the value of each statement is traced: for every body the first,
# second, second last and last run are kept (see "tracing" below), and the page picks which shows.

QUOTA = 5_000_000 # calls one statement may make before it is stopped
DEPTH = 10_000    # how deep one statement may recurse
PREVIEW = 100     # max characters of a value preview
CHILDREN = 500    # max children listed when inspecting a value

# args: [file] [port]; a lone number is the port: tl --editor 9000
fileArg = args[1] and not Number(args[1]) and args[1]
portArg = { fileArg }: args[2]
          {         }: args[1]
port = (portArg and Number(portArg)) or 8017

# io.chdir is per task, and new tasks inherit it; it also makes the working directory absolute
io.chdir(".")
cwd = (
    dir = Task.locals.cwd
    { dir.endsWith("/.") }: dir[:-3]
    {                    }: dir
)
absolute = p ->
    if p.startsWith("/"): return p
    return "$cwd/$p"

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

# a statement starts at a line that is not indented, not empty, not a comment, and does not
# close or continue the statement above it
startsStatement = line ->
    if line.size == 0: return false
    c = line[1]
    if c == ' ' or c == '\t' or c == '#': return false
    if c == ')' or c == ']' or c == '}': return false
    if line.startsWith("else"): return false
    return true

isCode = line ->
    t = line.trim
    t.size > 0 and not t.startsWith("#")

# returns a list of {from, line, text}: first line, last line with code (where the value is
# shown) and the source text, line numbers are 1-based
statementsOf = source ->
    lines = source.split("\n", trim=false, keepempty=true)
    res = Array.new
    var $from = 0
    var $last = 0
    lines.each: l, n ->
        if startsStatement(l):
            if $from > 0: res.add({from=$from, line=$last, text=lines[$from:n - 1].join("\n")})
            $from = n
        if $from > 0 and isCode(l): $last = n
    if $from > 0: res.add({from=$from, line=$last, text=lines[$from:].join("\n")})
    res.toList

# the index of the statement that contains line, or the one above it
statementAt = statements, line ->
    var $at = 0
    statements.each: s, n ->
        if s.from > line: break
        $at = n
    $at

# ---- previews and inspection of values ----

clip = s ->
    if s.size <= PREVIEW: return s
    s[:PREVIEW - 3] + "..."

keyText = k ->
    if isString(k): return k
    return preview(k, 0)

# [key, value] pairs inside a value, without calling any of its methods
children = v ->
    res = Array.new
    { isList(v) or isArray(v) or isSet(v) }:
        v.each: x, n ->
            if n > CHILDREN: break
            res.add([n, x])
    { isMap(v) or isHashMap(v) }:
        v.each: k, x ->
            if res.size >= CHILDREN: break
            res.add([k, x])
    { isObject(v) }:
        Object.each(v): k, x ->
            if res.size >= CHILDREN: break
            if k != "class": res.add([k, x])
    {}:
        _fields_of(v).each: kv -> res.add(kv)
    res

# how a container is written: type name, open, close, and if it shows keys
shapeOf = v ->
    { isList(v)    }: return "", "[", "]", false
    { isArray(v)   }: return "Array", "[", "]", false
    { isSet(v)     }: return "Set", "(", ")", false
    { isMap(v)     }: return "", "[", "]", true
    { isHashMap(v) }: return "HashMap", "[", "]", true
    { isObject(v)  }: return "", "{", "}", true
    { _fields_of(v).size > 0 }: return _type_name(v), "(", ")", true
    { }: return null

isContainer = v -> isDefined(v) and v != null and shapeOf(v) != null

# a one line description of a value, nested containers are shown depth levels deep
preview = v, depth ->
    if isUndefined(v): return "undefined"
    if not isContainer(v): return clip(repr(v))
    name, open, close, keyed = shapeOf(v)
    if depth <= 0: return name + open + "..." + close
    kids = children(v)
    parts = Array.new
    var $len = 0
    kids.each: kv ->
        if $len > PREVIEW: break
        s = { keyed }: keyText(kv[1]) + "=" + preview(kv[2], depth - 1)
            {       }: preview(kv[2], depth - 1)
        parts.add(s)
        $len += s.size + 2
    more = { parts.size < kids.size or kids.size >= CHILDREN }: ", ..."
           {                                                 }: ""
    clip(name + open + parts.join(", ") + more + close)

# values that can be inspected get an id, the page asks for their children by id
handles = HashMap.new
var $nextId = 0
register = v ->
    if not isContainer(v): return null
    $nextId += 1
    handles[$nextId] = v
    $nextId

# every value a statement produced gets an id too, so it can be copied
keep = v ->
    $nextId += 1
    handles[$nextId] = v
    $nextId

inspect = req ->
    v = handles[req.id]
    if isUndefined(v): return {children=[]}
    # previews never call user code, but are big, so give them a quota like any statement
    t = Task.new(QUOTA)
    t.run(-> children(v).map(kv -> {key=keyText(kv[1]), value=preview(kv[2], 1), id=register(kv[2])}))
    {children=t.value}

# ---- copying values: as text, as hotel code, or as json ----

isName = s ->
    if not isString(s) or s.size == 0: return false
    if s[1] >= '0' and s[1] <= '9': return false
    var $ok = true
    s.each: c -> if not isWordChar(c): $ok = false
    $ok

MAX_COPY_DEPTH = 100

# the [key, value] pairs of a map-like value, all of them
entries = v ->
    res = Array.new
    { isObject(v) }: Object.each(v): k, x -> if k != "class": res.add([k, x])
    { isMap(v) or isHashMap(v) }: v.each: k, x -> res.add([k, x])
    {}: _fields_of(v).each: kv -> res.add(kv)
    res.toList

# a value as hotel source code; maps with keys that are not strings become [key, value] pairs
hotelCode = v, depth ->
    if depth > MAX_COPY_DEPTH: Error("value too deep to copy").throw
    code = x -> hotelCode(x, depth + 1)
    { isUndefined(v) }: return "undefined"
    { v == null      }: return "null"
    { isNumber(v)    }: return toString(v)
    { isList(v)      }: return "[" + v.map(code).join(", ") + "]"
    { isArray(v)     }: return "[" + v.toList.map(code).join(", ") + "]"
    { isSet(v)       }:
        items = Array.new
        v.each: x -> items.add(code(x))
        return "Set(" + items.join(", ") + ")"
    { isObject(v)    }: return "{" + entries(v).map(kv -> kv[1] + "=" + code(kv[2])).join(", ") + "}"
    { isMap(v) or isHashMap(v) }:
        es = entries(v)
        if es.size == 0: return "[=]"
        if es.find(kv -> not isString(kv[1])): return "[" + es.map(kv -> "[" + code(kv[1]) + ", " + code(kv[2]) + "]").join(", ") + "]"
        key = k -> { isName(k) }: k
                   {           }: repr(k)
        return "[" + es.map(kv -> key(kv[1]) + "=" + code(kv[2])).join(", ") + "]"
    { _fields_of(v).size > 0 }: return _type_name(v) + "(" + _fields_of(v).map(kv -> code(kv[2])).join(", ") + ")"
    {}: return repr(v)

# a value json can write: user objects become objects of their fields, keys become strings
jsonable = v, depth ->
    if depth > MAX_COPY_DEPTH: Error("value too deep to copy").throw
    plain = x -> jsonable(x, depth + 1)
    { isUndefined(v) }: return null
    { v == null or isString(v) or isNumber(v) or isBool(v) }: return v
    { isList(v) or isArray(v) or isSet(v) }:
        items = Array.new
        v.each: x -> items.add(plain(x))
        return items.toList
    { isObject(v) or isMap(v) or isHashMap(v) or _fields_of(v).size > 0 }:
        res = HashMap.new
        entries(v).each: kv ->
            key = { isString(kv[1]) }: kv[1]
                  {                 }: toString(kv[1])
            res[key] = plain(kv[2])
        return res
    {}: return toString(v)

# req: {id, format}: format "text" (strings as they are, other values as hotel code), "hotel" or "json"
copy = req ->
    v = handles[req.id]
    if isUndefined(v): return {error="that value is gone, it ran again since"}
    t = Task.new(QUOTA, depth=DEPTH)
    t.run(->
        text = { req?format == "json"  }: json.toString(jsonable(v, 0))
               { req?format == "hotel" }: hotelCode(v, 0)
               { isString(v)           }: v
               {                       }: hotelCode(v, 0)
        text
    )
    catch: e -> return {error=messageOf(e)}
    {text=t.value}

# ---- tracing: the values inside functions and blocks ----
# A statement is compiled from its parse tree after rewriting the body of every function, block,
# guard and ( ) scope in it: the body starts with `.t = __enter(parent, body)`, and its statements
# become `__trace(.t, point, statement)` (assignments trace their value, `return x` traces x).
# __enter counts the runs of a body and keeps the first, second, second last and last run: the
# values of its points and the runs of the bodies inside it, so a block inside a function shows
# what it did in that call of the function. parent is the .t of the enclosing body, or __state.
# Bodies and points are numbered across all statements; each statement keeps where its own are.

var $traceId = 0
newTraceId = -> $traceId += 1

# statements whose value is not traced: definitions, guards, loops and other calls with a block
# (the statements inside them are), multiple assignment (it would lose all but the first value)
# and the control flow names
NOT_TRACED = Set("break", "continue", "goto", "return")

traceKind = stm ->
    if not isObject(stm): return "whole"
    t = stm?type
    { t == "assign" }:
        v = stm?value
        if v == null: return null
        # guards compile inline, they cannot be passed to __trace (their branches are traced)
        if isObject(v) and (v?type == "function" or v?type == "block" or v?type == "class" or v?type == "guards"): return null
        return "value"
    { t == "multiassign" or t == "guards" or t == "function" or t == "block" or t == "class" }: return null
    { t == "ref" and NOT_TRACED.has(stm.name) }: return null
    { t == "assignop" }: return "after"
    { t == "call" and stm.target?type == "ref" and NOT_TRACED.has(stm.target.name) }:
        if stm.target.name == "return" and (stm?args or []).size == 1 and not stm.args[1]?n: return "return"
        return null
    { (t == "call" or t == "method" or t == "safemethod") and stm?block }: return null
    {}: return "whole"

# rewrite the parse tree of the statement text: returns the new tree, the bodies (id -> {line, col,
# inline, parent}) and points (id -> {line, col, end}) it added; lines are 1-based in text, cols
# 0-based, a point shows its value at the end of line `end`, parent is the enclosing body or 0
instrument = text, ast ->
    starts = Array.new([0]) # offset where each line starts
    text.each: c, n -> if c == '\n': starts.add(n)
    lineOf = pos ->
        var $line = 1
        while $line < starts.size and starts[$line + 1] <= pos: $line += 1
        $line
    bodies = HashMap.new
    points = HashMap.new
    var $parent = 0 # the body being rewritten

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

    ref = name, pos -> {type="ref", name=name, pos=pos}

    var walk = null

    # rewrite every field of t, but skip one
    walkFields = t, skip ->
        var $res = t
        Object.each(t): k, v ->
            if k != skip and (isList(v) or isObject(v)): $res = Object.set($res, k, walk(v))
        $res

    # a body that starts with `.t = __enter(parent, id)`, and traces its statements; statements in
    # a guard often have no position (a plain string), they get the position of the guard
    traceBody = body, pos, guard, function ->
        if not isList(body) or body.size == 0 or not isNumber(pos): return walk(body)
        id = newTraceId()
        firstLine = (
            lo, hi = span(body[1])
            { lo != null }: lineOf(lo)
            {           }: lineOf(pos)
        )
        bodies[id] = {line=lineOf(pos), col=pos - starts[lineOf(pos)], inline=firstLine == lineOf(pos), parent=$parent}
        parent = { $parent > 0 }: ref(".t", pos)
                 {             }: ref("__state", pos)
        enter = {type="assign", to={type="local", name=".t", pos=pos},
                 value={type="call", target=ref("__enter", pos), args=[{v=parent}, {v=id}], pos=pos}}
        outer = $parent
        $parent = id
        traced = body.map(stm, n ->
            # a function returns all values of a call at its end (`return 1, 2` in it); passed
            # through __trace only the first would be left, so it is not traced
            if function and n == body.size and isObject(stm) and (stm?type == "call" or stm?type == "method" or stm?type == "safemethod"):
                if traceKind(stm) == "whole": return [walk(stm)]
            traceStatement(stm, walk(stm), guard and pos)
        ).flatten
        $parent = outer
        [enter] + traced

    # the statement as a list of statements, usually just the one
    traceStatement = stm, walked, fallback ->
        kind = traceKind(stm)
        if not kind: return [walked]
        var lo, var hi = span(stm)
        if lo == null:
            if not fallback: return [walked]
            lo = fallback; hi = fallback
        id = newTraceId()
        points[id] = {line=lineOf(lo), col=lo - starts[lineOf(lo)], end=lineOf(hi)}
        wrap = v -> {type="call", target=ref("__trace", lo), args=[{v=ref(".t", lo)}, {v=id}, {v=v}], pos=lo}
        { kind == "value"  }: [Object.set(walked, "value", wrap(walked.value))]
        { kind == "return" }: [Object.set(walked, "args", [{v=wrap(walked.args[1].v)}])]
        # `n += 1` leaves no value to pass on, so trace n after it
        { kind == "after"  }: [walked, wrap(ref(stm.to, lo))]
        {                  }: [wrap(walked)]

    walk = t ->
        if isList(t): return t.map(x -> walk(x))
        if not isObject(t): return t
        ty = t?type
        { ty == "function" or ty == "block" or ty == "scope" }:
            return Object.set(walkFields(t, "body"), "body", traceBody(t.body, t?pos, false, ty == "function"))
        { ty == "guards" }:
            guards = t.guards.map(g -> Object.set(walkFields(g, "body"), "body", traceBody(g.body, g?pos, true, false)))
            return Object.set(t, "guards", guards)
        {}: return walkFields(t, null)

    # the statement itself is traced as a top-level statement, only what is inside it is rewritten
    tree = Object.set(ast, "body", ast.body.map(stm -> walk(stm)))
    return tree, bodies, points

# TRACE_STATE is [null, runs]: runs a HashMap body -> runs of the statement running now, null
# when not tracing; it is the parent of the bodies that are not inside another one
TRACE_STATE = Array.new([null, null])

# hotel versions of the natives _trace_enter and _trace_value (in vm/object.c, see there), for a
# tl without them; the natives are much cheaper, these run for every call of every traced body
traceEnter = parent, body ->
    if not parent: return null
    var children = parent[2]
    if not children:
        if not parent[1]: return null # the state, not tracing
        children = HashMap.new
        parent[2] = children
    var runs = children[body]
    if not runs: runs = Array.new([0, null, null, null, null]); children[body] = runs
    count = runs[1] + 1
    runs[1] = count
    run = Array.new([HashMap.new, null])
    if count == 1: runs[2] = run
    if count == 2: runs[3] = run
    runs[4] = runs[5]
    runs[5] = run
    run

traceValue = run, point, v ->
    if run:
        { isDefined(v) }: run[1][point] = v
        {              }: run[1][-point] = true # a HashMap does not keep undefined
    v

TRACE_ENV = { isDefined(_env.get("_trace_enter", undefined)) }:
                {__state=TRACE_STATE, __enter=_env["_trace_enter"], __trace=_env["_trace_value"]}
            {}: {__state=TRACE_STATE, __enter=traceEnter, __trace=traceValue}

# globals of the script are those of String.eval: the boot environment (_env), else a module,
# which evaluating its name loads; looked up once
moduleCache = HashMap.new
resolveModule = name ->
    known = moduleCache.get(name, undefined)
    if isDefined(known): return known
    catch: e -> return undefined
    v = name.eval
    if isDefined(v): moduleCache[name] = v
    v

# if rewriting fails, run the statement without tracing
tryInstrument = text, ast ->
    catch: e ->
        print "live: cannot trace this statement: $(messageOf(e))"
        return ast, HashMap.new, HashMap.new
    instrument(text, ast)

# compile a statement with tracing, on top of frame prev: returns frame, bodies, points
compileStatement = text, prev ->
    ast = compiler.parse(text)
    tree, bodies, points = tryInstrument(text, ast)
    buf = compiler.compile(text, tree, buffer=true, link=prev)
    frame = compiler.load(buf, name="<eval>", link=prev, TRACE_ENV, _env, resolveModule).frame(link=prev)
    return frame, bodies, points

# the runs a statement recorded (HashMap body -> runs), with previews:
# [{body, count, runs=[{n, values=[{point, value, id, open}], children=<the same, for the bodies inside>}]}]
# n is the run number: 1, 2, count - 1 and count
summarize = all ->
    if not all: return []
    res = Array.new
    all.each: body, runs ->
        count = runs[1]
        kept = Array.new
        [1, 2, count - 1, count].each: n ->
            if n < 1 or n > count or kept.find(k -> k.n == n): continue
            run = { n == count     }: runs[5]
                  { n == count - 1 }: runs[4]
                  { n == 1         }: runs[2]
                  {                }: runs[3]
            shown = Array.new
            run[1].each: key, x ->
                v = { key < 0 }: undefined
                    {         }: x
                shown.add({point=key.abs, value=preview(v, 1), id=keep(v), open=isContainer(v)})
            kept.add({n=n, values=shown.toList, children=summarize(run[2])})
        res.add({body=body, count=count, runs=kept.toList})
    res.toList

# ---- running statements ----

isLimit = msg -> msg == "Out of quota" or msg == "Out of recursion" or msg == "Out of C stack"

messageOf = e ->
    if isString(e): return e
    if isObject(e) and isString(e?msg): return e.msg
    return toString(e)

# a top-level assert shows a check when it passes (it has no value); failing, it throws
isAssert = text -> text.startsWith("assert ") or text.startsWith("assert(")

var $current = null # the task running a statement, aborted when a newer request comes in

# ---- explaining a failing assert ----
# `assert 1 + x == 2` is split at its loosest top-level operator into `1 + x` and `2`; each part
# is evaluated again (in the frame before the assert) and shown as `✗ 3 == 2`.

# binary operators, longest first, with how loosely they bind (0 is loosest)
SYMBOLS = [[">>>", 3], ["**", 6], ["//", 5], ["/.", 5], ["==", 2], ["!=", 2], ["<=", 2], [">=", 2],
           ["<<", 3], [">>", 3], ["+", 4], ["-", 4], ["*", 5], ["/", 5], ["%", 5], ["<", 2], [">", 2],
           ["&", 3], ["|", 3], ["^", 3]]
WORDS = HashMap.new
WORDS["or"] = 0; WORDS["xor"] = 0; WORDS["and"] = 1; WORDS["isa"] = 2
DQUOTE = "\""[1]
QUOTE = "'"[1]
BACKSLASH = "\\"[1]

isWordChar = c -> (c >= 'a' and c <= 'z') or (c >= 'A' and c <= 'Z') or (c >= '0' and c <= '9') or c == '_' or c == '$'

# index of the quote that closes the string or char starting at i
skipQuoted = text, i, quote ->
    var $j = i + 1
    while $j <= text.size and text[$j] != quote:
        if text[$j] == BACKSLASH: $j += 1
        $j += 1
    $j

# the binary operators outside brackets and strings, as [at, op, level], and where the
# expression ends (a top-level comma starts the assert's message)
topOperators = text ->
    ops = Array.new
    var $depth = 0
    var $i = 1
    var $operand = false # an operand ended just before, so + and - are binary here
    while $i <= text.size:
        c = text[$i]
        if c == DQUOTE or c == QUOTE:
            $i = skipQuoted(text, $i, c) + 1
            $operand = true
            continue
        if c == '#': break
        if $depth == 0 and c == ',': break
        if c == '(' or c == '[' or c == '{':
            $depth += 1
            $i += 1
            $operand = false
            continue
        if c == ')' or c == ']' or c == '}':
            $depth -= 1
            $i += 1
            $operand = true
            continue
        if isWordChar(c):
            var $j = $i
            while $j <= text.size and isWordChar(text[$j]): $j += 1
            word = text[$i:$j - 1]
            level = WORDS[word]
            if $depth == 0 and $operand and isDefined(level): ops.add([$i, word, level])
            $operand = isUndefined(level) and word != "not"
            $i = $j
            continue
        if text[$i:$i + 1] == "->":
            $i += 2
            $operand = false
            continue
        found = SYMBOLS.find(s -> text[$i:$i + s[1].size - 1] == s[1]) # an index
        if found:
            sym = SYMBOLS[found]
            if $depth == 0 and $operand: ops.add([$i, sym[1], sym[2]])
            $i += sym[1].size
            $operand = false
            continue
        $i += 1
    return ops.toList, $i

# split an expression at its loosest top-level operators: [parts, operators]
splitExpression = text ->
    ops, stop = topOperators(text)
    if ops.size == 0: return [text[:stop - 1].trim], []
    loosest = ops.map(o -> o[3]).min
    cuts = ops.filter(o -> o[3] == loosest)
    parts = Array.new
    var $from = 1
    cuts.each: o ->
        parts.add(text[$from:o[1] - 1].trim)
        $from = o[1] + o[2].size
    parts.add(text[$from:stop - 1].trim)
    return parts.toList, cuts.map(o -> o[2])

# `✗ 3 == 2`: the parts of a failing assert, each evaluated on top of the frame before it
explainAssert = text, prev ->
    parts, ops = splitExpression(text.trim[7:])
    t = Task.new(QUOTA, depth=DEPTH)
    $current = t
    t.run(-> parts.map(p -> try(preview(p.eval(frame=prev, {}).run, 1), "?")))
    values = t.value
    shown = Array.new
    values.each: v, n ->
        if n > 1: shown.add(ops[n - 1])
        shown.add(v)
    "✗ " + shown.join(" ")

# run one statement on top of the frame of the statement before it; shape gets the bodies and
# points of its code, runs what its run recorded (see traceEnter)
evalStatement = statement, prev, runs, shape ->
    catch: e ->
        TRACE_STATE[2] = null
        msg = messageOf(e)
        if isAssert(statement.text) and msg.startsWith("Assertion Failed"):
            explained = try(explainAssert(statement.text, prev), "✗ " + msg)
            return {source=statement.text, frame=prev, status="fail", value=explained, id=null}
        status = { isLimit(msg) }: "limit"
                 {              }: "error"
        return {source=statement.text, frame=prev, status=status, value=msg, id=null}
    frame, bodies, points = compileStatement(statement.text, prev)
    shape["bodies"] = bodies
    shape["points"] = points
    t = Task.new(QUOTA, depth=DEPTH)
    $current = t
    TRACE_STATE[2] = runs
    t.run(->
        v = frame.run
        [v, preview(v, 2)]
    )
    res = t.value
    TRACE_STATE[2] = null
    if isAssert(statement.text): return {source=statement.text, frame=frame, status="pass", value="✓", id=null}
    {source=statement.text, frame=frame, status="ok", value=res[2], id=keep(res[1]), open=isContainer(res[1])}

runStatement = statement, prev ->
    runs = HashMap.new
    shape = HashMap.new
    res = evalStatement(statement, prev, runs, shape)
    TRACE_STATE[2] = null
    # the values of the runs, also when the statement failed halfway
    t = Task.new(QUOTA, depth=DEPTH)
    $current = t
    t.run(-> summarize(runs))
    traces = try(t.value, [])
    Object.set(res, {bodies=shape.get("bodies", HashMap.new), points=shape.get("points", HashMap.new), traces=traces})

# results of statements run since the last restart, in order: {source, frame, status, value, id}
cache = Array.new
var $ranTo = 0   # highest statement that ran on the cached frames
var $version = 0 # bumped by each request, older requests stop when they see it changed
var $busy = false

restart = ->
    cache.clear
    handles.clear
    $ranTo = 0

runUpTo = statements, target, version ->
    # how many statements at the top are unchanged since they ran
    var $same = 0
    while $same < cache.size and $same < statements.size and cache[$same + 1].source == statements[$same + 1].text:
        $same += 1
    while cache.size > $same: cache.pop

    # the frame we continue from was changed by statements that ran after it: start over
    if target > $same and $ranTo > $same + 1:
        restart()

    while cache.size < target:
        prev = { cache.size > 0 }: cache[-1].frame
               {                }: true
        res = runStatement(statements[cache.size + 1], prev)
        if version != $version: return false
        cache.add(res)
        $ranTo = max($ranTo, cache.size)
    true

# req: {source, line, mode}; mode "edit" runs up to the statement on line, "all" runs
# everything, "restart" runs everything from scratch
run = req ->
    statements = statementsOf(req.source or "")
    target = { req?mode == "edit" }: statementAt(statements, req.line)
             {                    }: statements.size

    $version += 1
    version = $version
    if $current: $current.abort
    while $busy: Task.yield
    if version != $version: return {stale=true}

    $busy = true
    catch: e -> $busy = false; throw e
    if req?mode == "restart": restart()
    done = runUpTo(statements, target, version)
    $busy = false
    if not done: return {stale=true}

    results = Array.new
    cache.each: res, n ->
        results.add({from=statements[n].from, line=statements[n].line, status=res.status, value=res.value, id=res.id, open=res?open or false})
    {results=results.toList, total=statements.size, traced=traced(statements)}

# what ran inside the statements that ran: {bodies, runs}. bodies are all functions, blocks,
# guards and scopes in them: [{id, line, col, inline, parent}] (parent 0 when not inside another
# one, lines are lines of the document). runs are those of the bodies not inside another one,
# counted over all statements (a function defined in one statement runs in the statements below
# it): [{body, count, runs=[{n, values=[{line, col, end, value, id, open}], children}]}]; children
# are the runs of the bodies inside it, during that run, in the same form
traced = statements ->
    bodies = Array.new
    points = HashMap.new
    cache.each: res, n ->
        at = statements[n].from - 1
        res.bodies.each: id, b -> bodies.add({id=id, line=b.line + at, col=b.col, inline=b.inline, parent=b.parent})
        res.points.each: id, p -> points[id] = {line=p.line + at, col=p.col, end=p.end + at}
    place = run -> {n=run.n, values=run.values.map(v ->
                        p = points[v.point]
                        if not p: continue
                        {line=p.line, col=p.col, end=p.end, value=v.value, id=v.id, open=v.open}
                    ), children=run.children.map(c -> {body=c.body, count=c.count, runs=c.runs.map(place)})}
    counts = HashMap.new(default=0)
    runs = HashMap.new: HashMap.new # body -> number -> run
    order = Array.new
    cache.each: res ->
        res.traces.each: tr ->
            if counts[tr.body] == 0: order.add(tr.body)
            offset = counts[tr.body]
            tr.runs.each: r -> runs[tr.body][offset + r.n] = r
            counts[tr.body] += tr.count
    top = order.map(body ->
        count = counts[body]
        kept = Array.new
        [1, 2, count - 1, count].each: n ->
            if n < 1 or kept.find(k -> k.n == n): continue
            r = runs[body].get(n, null)
            if r: kept.add(place(Object.set(r, {n=n})))
        {body=body, count=count, runs=kept.toList}
    )
    {bodies=bodies.toList, runs=top.toList}

# ---- the file being edited ----

# the file being edited, absolute, or null when editing the scratch file
var $file = fileArg and absolute(fileArg)
SCRATCH = "$(io.getenv("HOME") or cwd)/.tlscratch.tl"

# scripts expect to find their input files next to them; the scratch file runs where tl started
dirOf = -> { $file }: dirname($file)
           {       }: cwd

exists = p -> io.Path(p).exists

source = ->
    f = $file or SCRATCH
    if not exists(f): return ""
    io.File(f).readString

fileInfo = -> {file=($file and shown($file)) or null, scratch=not $file, cwd=cwd}

save = req ->
    if not $file: return {error="this is the scratch file, use Save as"}
    io.File($file).write(req.source)
    {saved=shown($file)}

# save under a new name, relative to where tl was started; after this, that file is edited
saveAs = req ->
    name = (req?name or "").trim
    if name.size == 0: return {error="no file name"}
    target = absolute(name)
    if exists(target) and not req?overwrite: return {exists=shown(target)}
    io.File(target).write(req.source)
    $file = target
    {saved=shown(target), file=shown(target), scratch=false}

# the scratch file keeps what was typed, it is saved on every run
autosave = req ->
    if not $file and isString(req?source): io.File(SCRATCH).write(req.source)

# ---- http ----

JSON = "application/json; charset=utf-8"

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
print "hotel live editor: http://localhost:$actualPort/"
{ $file }: print "editing $(shown($file))"
{       }: print "editing the scratch file $SCRATCH"

server.serve: conn ->
    io.chdir(dirOf())
    url = try(conn.url.path)
    if not url: return # a connection without a request, like a port check
    { url == "/"        }: reply(conn, "text/html; charset=utf-8", io.File("$here/index.html").readString)
    { url == "/source"  }: reply(conn, JSON, json.toString(Object.set(fileInfo(), {source=source()})))
    { url == "/run"     }: req = conn.body; autosave(req); reply(conn, JSON, json.toString(run(req)))
    { url == "/inspect" }: reply(conn, JSON, json.toString(inspect(conn.body)))
    { url == "/copy"    }: reply(conn, JSON, json.toString(copy(conn.body)))
    { url == "/save"    }: reply(conn, JSON, json.toString(save(conn.body)))
    { url == "/saveas"  }: reply(conn, JSON, json.toString(saveAs(conn.body)))
    {                   }: conn.status = 404; reply(conn, "text/plain", "not found")
