# docindex.tl: collect the `//.` (Rust) and `#.` (hotel) doc comments into a doc index
# usage: tl docindex.tl <out-file> <source files...>
#
# The output is read by the repl (modules/commandline.tl) for /doc and completion:
#   @@ <key><TAB><signature>
#   <doc line>*
# keys look like "String.split", "List.map" or "io.Stream.readLine"

out = args[1]
files = args[2:]

order = List.mutable
sigs = Map.mutable
docs = Map.mutable

var $module = ""
var $object = ""
var $current = null
var $inblock = false

join = parts -> parts.filter(p -> p and p.size > 0).join(".")

entry = key, sig ->
    if not docs[key]:
        order.add(key)
        docs[key] = List.mutable
        sigs[key] = ""
    if sig and sig.size > 0 and sigs[key].size == 0: sigs[key] = sig
    $current = key
    key

addLine = key, line ->
    if not key: return
    if not docs[key]: entry(key, "")
    if line.size > 0: docs[key].add(line)

docText = line ->
    t = line.trim
    { t.startsWith("//.") }: t[4:].trim
    { t.startsWith("#.")  }: t[3:].trim
    {                     }: null

isNameChar = c ->
    (c >= 'a' and c <= 'z') or (c >= 'A' and c <= 'Z') or (c >= '0' and c <= '9') or c == '_' or c == '.'

# parse "name(args): text" or "name: text", returns name, signature, text or null
parseHead = text ->
    var i = 1
    while i <= text.size and isNameChar(text[i]): i += 1
    if i == 1: return null
    name = text[1:i - 1]
    if name[1] == '.' or name[-1] == '.': return null
    if name[1] >= '0' and name[1] <= '9': return null
    var sig = ""
    if text[i] == '(':
        var depth = 0
        var j = i
        loop:
            if j > text.size: return null
            c = text[j]
            if c == '(': depth += 1
            if c == ')': depth -= 1
            if depth == 0: break
            j += 1
        sig = text[i:j]
        i = j + 1
    while text[i] == ' ': i += 1
    if text[i] != ':': return null
    return name, sig, text[i + 1:].trim

processFile = file ->
    $module = ""
    $object = ""
    $current = null
    $inblock = false
    if file.endsWith(".tl") and not file.endsWith("init.tl"):
        $module = file.split("/").last[:-4]

    # in Rust sources each block of `//.` lines stands alone, above the function it documents:
    # methods are named in full (`//. String.split(on): ...`), an object by `//. object String: ...`
    alone = file.endsWith(".rs")
    io.File(file).readString.split("\n").each: line ->
        t = docText(line)
        if t == null:
            $inblock = false
            continue
        if alone and not $inblock:
            $module = ""
            $object = ""

        if t == "module" or t.startsWith("module ") or t.startsWith("module:"):
            parts = t[7:].split(":", limit=2)
            m = parts[1].trim
            if m.size > 0: $module = m
            $object = ""
            entry($module, "")
            addLine($module, (parts[2] or "").trim)
            $inblock = true
            continue

        if t.startsWith("object "):
            parts = t[7:].split(":", limit=2)
            $object = parts[1].trim
            key = entry(join([$module, $object]), "")
            addLine(key, (parts[2] or "").trim)
            $inblock = true
            continue

        name, sig, rest = parseHead(t)
        # inside a block, only clearly method-like heads start a new entry ("Note: ..." does not)
        starts = name and (not $inblock or sig.size > 0 or name.find(".") or (name[1] >= 'a' and name[1] <= 'z'))
        # a capitalized name without a dot is a global like "Number:" or "String():", not a method
        # in hotel files, so is an unindented name (methods inside objects are indented)
        unindented = file.endsWith(".tl") and (line.startsWith("#.") or line.startsWith("//."))
        toplevel = name and not name.find(".") and ((name[1] >= 'A' and name[1] <= 'Z') or unindented)
        if starts or (toplevel and not $inblock):
            key = { name.find(".") or toplevel }: join([$module, name])
                  {                            }: join([$module, $object, name])
            if name.find("."):
                $object = name.split(".")[:-2].join(".")
            if toplevel: $object = name
            entry(key, sig)
            addLine(key, rest)
        else:
            if not $inblock: $current = join([$module, $object])
            addLine($current, t)
        $inblock = true

files.each: f -> processFile(f)

buf = List.mutable
order.each: k ->
    if k.size == 0: continue
    buf.add("@@ $k\t$(sigs[k])")
    docs[k].each: l -> buf.add(l)
io.File(out).write(buf.join("\n") + "\n")
print "docindex: $(order.size) entries written to $out"
