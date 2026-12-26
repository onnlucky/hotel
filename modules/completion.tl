#. module: names, members and docs for completion, shared by the repl and the live editor
# Docs come from tldoc.txt, the index docindex.tl generates from the doc comments, as
# "@@ key\tsignature" lines followed by the lines of its text.

docSigs = Map.mutable
docLines = Map.mutable
var $docsLoaded = false

# loadDocs: read tldoc.txt from the module path, once
loadDocs = ->
    if $docsLoaded: return
    $docsLoaded = true
    file = fileFromModulePath("tldoc.txt")
    if not file: return
    content = try(io.File(file).readString)
    if not content: return
    var $key = null
    content.split("\n").each: line ->
        if line.startsWith("@@ "):
            parts = line[4:].split("\t", limit=2)
            $key = parts[1]
            docSigs[$key] = parts[2] or ""
            if not docLines[$key]: docLines[$key] = List.mutable
            continue
        if $key and line.size > 0: docLines[$key].add(line)

# docSig(key): the signature of a doc entry, like "(on, trim=true)", or ""
docSig = key ->
    loadDocs()
    docSigs.get(key, "")

# docText(key): the lines of a doc entry, as a #List
docText = key ->
    loadDocs()
    lines = docLines[key]
    { lines }: lines.toList
    {       }: []

# docKeys: all documented keys, like "String.split" and "io.run"
docKeys = ->
    loadDocs()
    docLines.keys

# where the methods of a type are documented when it has no doc of its own for them: those it shares
# with another type do the same
FALLBACK_TYPES = [
    Int=["Number"], Float=["Number"], Decimal=["Number"], Num=["Number"],
    MutableList=["List"], Set=["List"], MutableSet=["Set", "List"], MutableMap=["Map"],
    Bytes=["List"], MutableBytes=["Bytes", "List"], Args=["List"], IdentitySet=["Set", "List"],
    WeakValueMap=["WeakMap"],
    Path2D=["Canvas"], Native=["Function"]
]

# typeNames(v): the type names under which methods of v are documented, like ["Int", "Number"]
typeNames = v ->
    t = try(_type_name(v))
    { not t or t == "Object" or t == "Null" }: []
    {                                       }: [t] + FALLBACK_TYPES.get(t, [])

# findDoc(keys): the first documented key from a list of candidate keys, or null
findDoc = keys ->
    loadDocs()
    keys.each: k -> if docLines[k]: return k
    null

# docKeysFor(base, v, name): keys to look up docs for name, a member of v reached by the text base
docKeysFor = base, v, name ->
    keys = List.mutable
    if not base: return [name]
    keys.add("$base.$name")
    typeNames(v).each: t -> keys.add("$t.$name")
    keys.toList

var $byName = null
# docKeysNamed(name): the documented members with this name, of any type, like "String.size" and
# "List.size", as a #List; what a member may be when the value it is called on is not known
docKeysNamed = name ->
    if not $byName:
        $byName = Map.mutable
        docKeys().each: k ->
            at = k.split(".")
            if at.size < 2: continue
            if not $byName.has(at[-1]): $byName[at[-1]] = List.mutable
            $byName[at[-1]].add(k)
    $byName.get(name, []).toList

# ---- the functions and classes of a source text ----
# Found by their lines, not by the parser, so it also works on a script that is being typed.

DEF_CLASS = Regex("^class +([A-Za-z_\$][A-Za-z0-9_\$]*)(.*)\$")
DEF_NAME = Regex("^([A-Za-z_\$][A-Za-z0-9_\$]*) *= *([^=].*)\$")
DEF_EXTEND = Regex("^extend +([A-Za-z_\$][A-Za-z0-9_\$]*)")
ONE_PARAM = "((var|local) +|&|\\.\\.|this\\.)*[A-Za-z_\$][A-Za-z0-9_\$]*"
DEF_PARAMS = Regex("^($ONE_PARAM *(, *$ONE_PARAM *)*)?\$")

# a line of code without the words before what it defines (`static to = ..`, `mutable class P`)
NAME_HERE = Regex("^([A-Za-z0-9_\$]+)")
MODIFIERS = ["static ", "local ", "var ", "mutable "]
unmodified = code ->
    at = MODIFIERS.find(w -> code.startsWith(w))
    if not at: return code
    goto unmodified(code[MODIFIERS[at].size + 1:].trim)

# where text gets to a `->` outside brackets, and the text before it without what is in brackets
arrowAt = text ->
    var $depth = 0
    var $plain = ""
    var $i = 1
    while $i <= text.size:
        c = text[$i]
        if $depth == 0 and c == "-" and text[$i + 1] == ">": return $i, $plain
        if c == ")" or c == "]" or c == "}": $depth -= 1
        else if c == "(" or c == "[" or c == "{":
            # a pattern, `[a, b]`, counts as a name
            if $depth == 0 and c != "(": $plain = $plain + "_"
            $depth += 1
        else if $depth == 0: $plain = $plain + c
        if $depth < 0: return null
        $i += 1
    null

# the parameters of the function an assignment is of, like "(a, b(=2))", or null when it is no function
paramsOf = text ->
    if not text.find("->"): return null
    fn = { text.startsWith("(") }: text[2:]
         {                      }: text
    at, plain = arrowAt(fn)
    if not at or not DEF_PARAMS.match(plain.trim): return null
    params = { at == 1 }: ""
             {         }: fn[1:at - 1].trim
    { params == "" }: ""
    {              }: "($params)"

# the parameters of a class, from what follows its name
classParams = text ->
    if not text.startsWith("("): return ""
    var $depth = 0
    text.each: c, i ->
        if c == "(": $depth += 1
        if c == ")":
            $depth -= 1
            if $depth == 0: return text[1:i]
    ""

# the text of the comment lines that end just above line n, for name: `#. name(args): text` gives text
commentAbove = lines, n, name ->
    text = List.mutable
    var $at = n - 1
    while $at >= 1:
        l = lines[$at].trim
        if not l.startsWith("#") or l.startsWith("###"): break
        from = { l.startsWith("#.") }: 3
               {                    }: 2
        text.prepend(l[from:].trim)
        $at -= 1
    if text.size == 0: return []
    first = text[1]
    end = { first.startsWith("$name:") }: name.size + 1
          { first.startsWith("$name(") }: (first.find("):") or -1) + 1
          {                            }: 0
    [first[end + 1:].trim].cat(text[2:].toList)

# the names on the left of `=` in a line of code: `x = ..`, `a, b = ..`, `[a, {{x}}, ..rest] = ..`, not those
# of fields and elements; empty for what is no assignment
assignedNames = code ->
    names = List.mutable
    var $depth = 0
    # whether a name was just read: another one, or a bracket, after it is no assignment to it
    var $after = false
    var $i = 1
    while $i <= code.size:
        c = code[$i]
        if $after and (c == "[" or c == "{"): return []
        # a default, `b(=2)`
        if c == "(":
            if code[$i + 1] != "=": return []
            var $open = 1
            while $open > 0:
                $i += 1
                if $i > code.size: return []
                if code[$i] == "(": $open += 1
                if code[$i] == ")": $open -= 1
            $i += 1
            continue
        if c == "," or c == "=": $after = false
        { c == "[" or c == "{" }: $depth += 1; $i += 1
        { c == "]" or c == "}" }: $depth -= 1; $i += 1
        { c == "=" }:
            if $depth <= 0: return bool(code[$i + 1] == "=", [], names.toList)
            # the key of a part, `{x=a}`
            if names.size > 0: names.pop
            $i += 1
        { c == " " or c == "," or (c == "." and code[$i + 1] == ".") }: $i += bool(c == ".", 2, 1)
        { c == "\"" or c == "'" }:
            end = code.find(c, $i + 1)
            if not end: return []
            names.add(null)
            $i = end + 1
        { }:
            m = NAME_HERE.match(code[$i:])
            if not m: return []
            if $after: return []
            $i += m[1].size
            if m[1] != "var" and m[1] != "local":
                names.add(m[1])
                $after = true
    []

indentOf = line ->
    var $i = 1
    while line[$i] == " " or line[$i] == "\t": $i += 1
    $i - 1

# definitions(source): the names a source text defines, with what can be told about them: {defs, bases, tops};
# tops a #Set of the names assigned at the top (also `a, b = ..`), defs a #List of {name, line, owner,
# kind, sig, text, value}: value the code assigned to a name (what of it is on that line), owner the class a member is of (or null), kind
# "class", "function" or "value", sig its parameters, text the lines of the comment above it;
# bases a #Map from the name of a class to the names of those it extends
definitions = source ->
    lines = source.split("\n", trim=false, keepempty=true)
    defs = List.mutable
    bases = Map.mutable: List.mutable
    tops = Set.mutable
    classes = List.mutable # the classes around the line: [indent, name, the indent of its members]
    lines.each: line, n ->
        code = line.trim
        if code.size == 0 or code.startsWith("#"): continue
        indent = indentOf(line)
        while classes.size > 0 and classes[-1][1] >= indent: classes.pop
        if classes.size > 0 and classes[-1][3] == null: classes[-1] = [classes[-1][1], classes[-1][2], indent]
        owner = { classes.size > 0 and classes[-1][3] == indent }: classes[-1][2]
                {                                              }: null
        bare = unmodified(code)
        if indent == 0: tops.addAll(assignedNames(code).filter(h -> h and isIdent(h)))
        m = DEF_CLASS.match(bare)
        if m:
            defs.add({name=m[1], line=n, owner=owner, kind="class", sig=classParams(m[2]), value=null, text=commentAbove(lines, n, m[1])})
            classes.add([indent, m[1], null])
            continue
        base = owner and DEF_EXTEND.match(code)
        if base: bases[owner].add(base[1])
        d = DEF_NAME.match(bare)
        if not d: continue
        sig = paramsOf(d[2])
        kind = { sig == null }: "value"
               {             }: "function"
        defs.add({name=d[1], line=n, owner=owner, kind=kind, sig=sig or "", value=d[2], text=commentAbove(lines, n, d[1])})
    {defs=defs.toList, bases=bases.toMap, tops=tops.toSet}

# memberDefinition(found, class, name): the definition of member name of the class with that name, or
# of a class it extends, in what #definitions found; or null
memberDefinition = found, cls, name ->
    seen = Set.mutable
    todo = List.mutable(cls)
    while todo.size > 0:
        c = todo.remove(1)
        if seen.has(c): continue
        seen.add(c)
        at = found.defs.find(d -> d.owner == c and d.name == name)
        if at: return found.defs[at]
        todo.addAll(found.bases.get(c, []))
    null

# firstLine(key): the summary of a doc entry, its first line that is not an [option] or > example
firstLine = key ->
    if not key: return ""
    loadDocs()
    lines = docLines[key]
    if not lines or lines.size == 0: return ""
    lines.each: l -> if not (l.startsWith("[") or l.startsWith(">")): return l
    lines[1]

isIdentRe = Regex("^[A-Za-z_\$@][A-Za-z0-9_\$@]*\$")
# isIdent(s): true if s can be written as a name
isIdent = s -> isIdentRe.match(s) != null

# keywords: the words of the language, as a #List
keywords = ["if", "else", "var", "loop", "while", "return", "break", "continue", "goto",
    "catch", "throw", "try", "assert", "not", "and", "or", "xor", "isa", "true", "false",
    "null", "undefined", "extend", "class", "mutable", "super", "this", "args", "unless"]

# modules that are part of the runtime, not meant to be used directly
internalModules = ["init", "compiler", "commandline", "repl", "latelink", "httpparser", "openssl", "zlib", "completion", "termkeys"]

# moduleNames: the modules on the module path, like io, json and http, sorted
moduleNames = ->
    seen = Map.mutable
    addFile = n ->
        name = { n.endsWith(".tlb") or n.endsWith(".mod") }: n[:-5]
               { n.endsWith(".tl")                        }: n[:-4]
               {                                          }: null
        if name and isIdent(name) and not internalModules.find(name): seen[name] = true
    _module_paths.each: p -> try(io.Dir(p).each(addFile))
    seen.keys.sort

# globalNames: the names of the global environment, like print and MutableMap
globalNames = -> _env.keys.map(k -> toString(k)).filter(isIdent)

# membersOf(v): a MutableMap name -> kind ("field", "method", "static") of what can follow `v.`,
# without operators, and without calling anything
membersOf = v ->
    res = Map.mutable
    names = try(_names_of(v))
    if not names: return res
    names.each: k, kind ->
        name = toString(k)
        if isIdent(name): res[name] = kind
    res

# memberNames(v): the names that can follow `v.`, as a #List
memberNames = v -> membersOf(v).keys

{{ loadDocs, docSig, docText, docKeys, typeNames, findDoc, docKeysFor, firstLine, isIdent, keywords,
   moduleNames, globalNames, membersOf, memberNames, docKeysNamed, definitions, memberDefinition }}
