# module: hints for parse errors: where a parse error is, and what small fix makes the code parse
# (a missing `->`, `:`, `,` or closing bracket); used by the live editor and by `tl script.tl`

# ---- splitting a script into top-level statements ----

# `else`, not a name that starts with it as `elsewhere`
ELSE = Regex('^else([^$@a-zA-Z0-9_]|$)')

# a statement starts at a line that is not indented, not empty, not a comment, and does not
# close or continue the statement above it
startsStatement = line ->
    if line.size == 0: return false
    c = line[1]
    if c == ' ' or c == '\t' or c == '#': return false
    if c == ')' or c == ']' or c == '}': return false
    if ELSE.match(line): return false
    return true

isCode = line ->
    t = line.trim
    t.size > 0 and not t.startsWith("#")

# the quotes a line opens a text of several lines with: `"""` or `'''` at its end, or null
TEXT_OPEN = Regex("(\"\"\"|''')[ \t]*\$")
opensText = line ->
    if line.trim.startsWith("#"): return null
    m = TEXT_OPEN.match(line)
    m and m[1]

# whether line n starts a guard, `{ condition }:`: the bracket that closes its `{` (the condition may
# go on below, and have brackets and texts) has a `:` after it
CLOSES = ["{"="}", "("=")", "["="]", "\""="\"", "'"="'"]
startsGuard = lines, n ->
    if not lines[n].startsWith("{") or lines[n].startsWith("{{"): return false
    open = List.mutable                # what closes the brackets and texts that are open
    var $n = n
    while $n <= lines.size and ($n == n or not startsStatement(lines[$n])):
        l = lines[$n]
        var $i = 0
        while $i < l.size:
            $i += 1
            c = l[$i]
            inText = open.size > 0 and (open[-1] == "\"" or open[-1] == "'")
            { c == "\\" }: $i += 1
            { open.size > 0 and c == open[-1] }:
                open.pop
                if open.isEmpty: return l[$i + 1:].trim.startsWith(":")
            { inText }: if c == "(" and open[-1] == "\"" and l[$i - 1] == "$": open.add(")")
            { c == "#" }: break
            { CLOSES.has(c) }: open.add(CLOSES[c])
        $n += 1
    false

# returns a list of {from, line, text}: first line, last line with code (where the value is
# shown) and the source text, line numbers are 1-based; guards
# below each other are one statement; the lines of a `"""` or `'''` text, up to the line of its
# closing quotes, start nothing
statementsOf = source ->
    lines = source.split("\n", trim=false, keepempty=true)
    res = List.mutable
    var $from = 0
    var $last = 0
    var $inText = null
    var $guards = false # the statement is guards
    lines.each: l, n ->
        if $inText:
            if l.trim.startsWith($inText): $inText = null
            if $from > 0: $last = n
            continue
        $inText = opensText(l)
        guard = startsGuard(lines, n)
        if startsStatement(l) and not (guard and $guards):
            $guards = guard
            if $from > 0: res.add({from=$from, line=$last, text=lines[$from:n - 1].join("\n")})
            $from = n
        if $from > 0 and isCode(l): $last = n
    if $from > 0: res.add({from=$from, line=$last, text=lines[$from:].join("\n")})
    res.toList

# a parse error says where in the statement it is, `parse error: what at: line:col`: [message
# without the place, {line, col}] (line in the statement, col from 1), or null
PARSE_ERROR = Regex("^(parse error: .*) at: ([0-9]+):([0-9]+)\$")
parseErrorAt = msg ->
    m = isString(msg) and PARSE_ERROR.match(msg)
    if not m: return null
    [m[1], {line=Number(m[2]), col=Number(m[3])}]

# what someone who knows another language likely meant with what does not parse at that place, or null
SPREAD = Regex("([\\[(,{|=]|return)[ \t]*\$")
LIST_OF = Regex("[(]([A-Za-z_\$][A-Za-z0-9_\$]*( *, *[A-Za-z_\$][A-Za-z0-9_\$]*)+)[)] *(=[^=]|->)")
GIVEN = Regex("[\\[{,] *([A-Za-z_\$][A-Za-z0-9_\$]*) *= *([0-9.]+|\"[^\"]*\"|'[^']*'|true|false|null) *([\\],}]|->)")
fromElsewhere = text, at ->
    line = text.split("\n", trim=false, keepempty=true).get(at.line, null)
    if not line: return null
    before = line[:at.col - 1]
    rest = line[at.col:]
    # `f(...xs)`, `[a, *xs]`
    if Regex("^, *([.][.][.]|[*]+[A-Za-z_\$])").find(rest) or (SPREAD.find(before) and Regex("^([.][.][.]|[*]+[A-Za-z_\$])").find(rest)):
        return "did you mean `..`? It gives the elements of a list, or takes the rest"
    # `(a, b) = v`, `each: (a, b) -> ...`
    tuple = LIST_OF.find(line) and LIST_OF.match(line[LIST_OF.find(line):])
    if tuple: return "a pattern is written with `[ ]`: did you mean `[" + tuple[1] + "]`?"
    # `{a, b} = o`, the names come in `{{ }}`
    names = Regex("[{] *([A-Za-z_\$][A-Za-z0-9_\$]*( *, *[A-Za-z_\$][A-Za-z0-9_\$]*)*) *[}]").match(line)
    if names and not line.find("{{") and Regex("[}] *(=|->)").find(line): return "did you mean `{{" + names[1].trim + "}}`? The names of fields come in double braces"
    # `[a, b=2] = xs`, `f = a, b=2 -> ...`
    given = GIVEN.find(line) and GIVEN.match(line[GIVEN.find(line):])
    if given and Regex("([\\]}] *=[^=]|->)").find(line): return "a default is written `$(given[1])(=$(given[2].trim))`"
    # `x = 1, 2`
    if rest.trim.startsWith(",") and Regex("^[ \t]*(var +)?[A-Za-z_\$][A-Za-z0-9_\$]* *= *[^,]*\$").find(before.trim):
        return "one name takes one value: write `[ ]` around them for a list"
    null

# what the parser said (the message parseErrorAt gives) in words: "expected a value"
inWords = msg, text(=null), at(=null) ->
    meant = text and at and try(fromElsewhere(text, at), null)
    if meant: return meant
    said = msg["parse error: ".size + 1:]
    { said.startsWith("a ") or said.startsWith("an ") or said.startsWith("`==`") }: "expected $said"
    { said == "end of expression"                    }: "expected the end of the expression"
    {                                                }: said

# A parse error is often a missing `->`, `:`, `,` or closing bracket close to where the parser got
# stuck (a missing `->` after `f = a, b` stops it at the first comma). Each is tried there, and the
# first that makes the statement parse is the hint: {line, col, insert, label}, insert (with the
# space it needs, ` ->`) goes before
# column col of line (both from 1, in the statement; col past the end of the line is at its end)
CLOSING = Regex("a closing '(.)'")
# the start of a condition, before a `=` in it
CONDITION = Regex("(^|[^$$@a-zA-Z0-9_])(if|while|unless|assert|and|or|not) |[{]")
parses = text ->
    catch: e -> return false
    compiler.parse(text)
    true
repairHint = text, at, msg ->
    lines = text.split("\n", trim=false, keepempty=true)
    if at.line < 1 or at.line > lines.size: return null
    # the end of a line, before spaces after it
    lineEnd = n ->
        l = lines[n]
        var $c = l.size
        while $c > 0 and (l[$c] == ' ' or l[$c] == '\t'): $c -= 1
        $c + 1
    var $last = lines.size
    while $last > 1 and lines[$last].trim.size == 0: $last -= 1
    # an error with nothing before it on its line (an unclosed bracket, found where the next line
    # starts) is at the end of the line before it that is not blank
    var $eline = at.line
    var $ecol = at.col
    if lines[$eline][:$ecol - 1].trim.size == 0 and $eline > 1:
        $eline -= 1
        while $eline > 1 and lines[$eline].trim.size == 0: $eline -= 1
        $ecol = lineEnd($eline)
    line = lines[$eline]
    # the error position, back over the spaces before it: right after the token before it
    var $back = min($ecol, line.size + 1)
    while $back > 1 and (line[$back - 1] == ' ' or line[$back - 1] == '\t'): $back -= 1
    # after the token at the error position
    var $after = $ecol
    while $after <= line.size and line[$after] != ' ' and line[$after] != ',' and line[$after] != ')' and line[$after] != ']' and line[$after] != '}': $after += 1
    # a `=` in a condition, which compares: `if a and b = 3`
    if line[$ecol] == "=" and CONDITION.find(line[:$ecol - 1]):
        changed = lines.mutable
        changed[$eline] = line[:$ecol - 1] + "=" + line[$ecol:]
        if parses(changed.join("\n")): return {line=$eline, col=$ecol, insert="=", label="did you mean `==`?"}
    tries = List.mutable()
    m = isString(msg) and CLOSING.match(msg)
    want = { m                                           }: m[1]
           { isString(msg) and msg.find("a closing \"'\"") }: "'"
           {                                             }: null
    if want:
        tries.add([$eline, $ecol, want])
        tries.add([$eline, lineEnd($eline), want])
        tries.add([$last, lineEnd($last), want])
    # a `->` only for a line with an indented body below it (`1 + ->` parses too)
    indent = l ->
        var $i = 0
        while $i < l.size and (l[$i + 1] == ' ' or l[$i + 1] == '\t'): $i += 1
        $i
    var $next = $eline + 1
    while $next <= lines.size and lines[$next].trim.size == 0: $next += 1
    if $next <= lines.size and indent(lines[$next]) > indent(line): tries.add([$eline, lineEnd($eline), " ->"])
    tries.add([$eline, $back, ":"])
    tries.add([$eline, lineEnd($eline), ":"])
    tries.add([$eline, $after, ","])
    [")", "]", "}", "\""].each: c -> if c != want: tries.add([$last, lineEnd($last), c])
    tries.each: t ->
        n = t[1]
        c = t[2]
        ins = t[3]
        l = lines[n]
        changed = lines.mutable
        changed[n] = l[:c - 1] + ins + l[c:]
        fixed = changed.join("\n")
        if parses(fixed): return {line=n, col=c, insert=ins, label="missing `$(ins.trim)`?"}
    null

# A line that stops halfway (`z = 1 +`, or `seed +` in a body) gets its error where the value it
# wants would start (at `1`, or at the start of the function the body is in): if adding a value at
# the end of a line, from the error's line on, makes the statement parse, the error is at the end of
# that line instead: {line, col} in the statement, or null
unfinishedAt = text, at ->
    lines = text.split("\n", trim=false, keepempty=true)
    at.line.to(lines.size): n ->
        l = lines[n]
        var $c = l.size
        while $c > 0 and (l[$c] == ' ' or l[$c] == '\t'): $c -= 1
        if $c == 0: continue
        [" x", "x"].each: v ->
            changed = lines.mutable
            changed[n] = l[:$c] + v
            if parses(changed.join("\n")): return {line=n, col=$c + 1}
    null

# the message of the error parsing text gives, or null when it parses
parseError = text ->
    catch: e ->
        if isString(e): return e
        if isObject(e) and isString(e?msg): return e.msg
        return toString(e)
    compiler.parse(text)
    null

# the first top-level statement of text that does not parse, as the live editor shows it:
# {line, col, label} in text (from 1), label the fix that makes it parse (missing `)`?) or what the
# parser expected; null when every statement parses on its own
explain = text ->
    statementsOf(text).each: s ->
        msg = parseError(s.text)
        if not msg: continue
        at = parseErrorAt(msg)
        if not at: return null
        hint = try(repairHint(s.text, at[2], msg), null)
        place = { hint }: {line=hint.line, col=hint.col}
                {      }: try(unfinishedAt(s.text, at[2]), null) or at[2]
        label = { hint }: hint.label
                {      }: inWords(at[1], s.text, at[2])
        return {line=s.from - 1 + place.line, col=place.col, label=label}
    null

{{ startsStatement, isCode, statementsOf, parseErrorAt, repairHint, unfinishedAt, parseError, inWords, explain }}
