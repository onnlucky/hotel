#. module: names, members and docs for completion, shared by the repl and the live editor
# Docs come from tldoc.txt, the index docindex.tl generates from the doc comments, as
# "@@ key\tsignature" lines followed by the lines of its text.

docSigs = HashMap.new
docLines = HashMap.new
var $docsLoaded = false

#. loadDocs: read tldoc.txt from the module path, once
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
            if not docLines[$key]: docLines[$key] = Array.new
            continue
        if $key and line.size > 0: docLines[$key].add(line)

#. docSig(key): the signature of a doc entry, like "(on, trim=true)", or ""
docSig = key ->
    loadDocs()
    docSigs.get(key, "")

#. docText(key): the lines of a doc entry, as a #List
docText = key ->
    loadDocs()
    lines = docLines[key]
    { lines }: lines.toList
    {       }: []

#. docKeys: all documented keys, like "String.split" and "io.run"
docKeys = ->
    loadDocs()
    docLines.keys

#. typeNames(v): the type names under which methods of v are documented, like ["Int", "Number"]
typeNames = v ->
    t = try(_type_name(v))
    { not t                                          }: []
    { t == "Int" or t == "Float" or t == "Number"    }: [t, "Number"]
    { t == "MutableList"                             }: [t, "List"]
    { t == "MutableSet"                              }: [t, "Set"]
    { t == "MutableMap"                              }: [t, "Map"]
    { t == "Object" or t == "Null"                   }: []
    {                                                }: [t]

#. findDoc(keys): the first documented key from a list of candidate keys, or null
findDoc = keys ->
    loadDocs()
    keys.each: k -> if docLines[k]: return k
    null

#. docKeysFor(base, v, name): keys to look up docs for name, a member of v reached by the text base
docKeysFor = base, v, name ->
    keys = Array.new
    if not base: return [name]
    keys.add("$base.$name")
    typeNames(v).each: t -> keys.add("$t.$name")
    keys.toList

#. firstLine(key): the summary of a doc entry, its first line that is not an [option] or > example
firstLine = key ->
    if not key: return ""
    loadDocs()
    lines = docLines[key]
    if not lines or lines.size == 0: return ""
    lines.each: l -> if not (l.startsWith("[") or l.startsWith(">")): return l
    lines[1]

isIdentRe = Regex("^[A-Za-z_\$@][A-Za-z0-9_\$@]*\$")
#. isIdent(s): true if s can be written as a name
isIdent = s -> isIdentRe.match(s) != null

#. keywords: the words of the language, as a #List
keywords = ["if", "else", "var", "loop", "while", "return", "break", "continue", "goto",
    "catch", "throw", "try", "assert", "not", "and", "or", "xor", "isa", "true", "false",
    "null", "undefined", "extend", "class", "mutable", "super", "this", "args", "unless"]

# modules that are part of the runtime, not meant to be used directly
internalModules = ["init", "compiler", "commandline", "repl", "snippets", "httpparser", "openssl", "zlib", "completion"]

#. moduleNames: the modules on the module path, like io, json and http, sorted
moduleNames = ->
    seen = HashMap.new
    addFile = n ->
        name = { n.endsWith(".tlb") or n.endsWith(".mod") }: n[:-5]
               { n.endsWith(".tl")                        }: n[:-4]
               {                                          }: null
        if name and isIdent(name) and not internalModules.find(name): seen[name] = true
    _module_paths.each: p -> try(io.Dir(p).each(addFile))
    seen.keys.sort

#. globalNames: the names of the global environment, like print and HashMap
globalNames = -> _env.keys.map(k -> toString(k)).filter(isIdent)

#. membersOf(v): a #HashMap name -> kind ("field", "method", "static") of what can follow `v.`,
#. without operators, and without calling anything
membersOf = v ->
    res = HashMap.new
    names = try(_names_of(v))
    if not names: return res
    names.each: k, kind ->
        name = toString(k)
        if isIdent(name): res[name] = kind
    res

#. memberNames(v): the names that can follow `v.`, as a #List
memberNames = v -> membersOf(v).keys

{{ loadDocs, docSig, docText, docKeys, typeNames, findDoc, docKeysFor, firstLine, isIdent, keywords,
   moduleNames, globalNames, membersOf, memberNames }}
