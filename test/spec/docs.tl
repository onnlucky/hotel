# every name a script can use has a doc (see "Doc comments" in AGENTS.md), and the examples in the docs
# that compare something are true

# globals without docs: for hotel itself, and parts of the C VM that are not there (yet)
UNDOCUMENTED = Set("compiler", "parse", "openssl", "zlib", "isUserClass", "isVar", "Debugger", "Graphics")
# members without docs: `x.call(k)` is x[k] or x(k), the others are for hotel itself
HIDDEN = Set("call", "class", "toSym", "intern", "isInterned", "bytecode", "postable", "ioloop", "Buffer")

public = names -> names.filter(n -> not n.startsWith("_"))

test "globals":
    missing = public(completion.globalNames().toList).filter: n ->
        not UNDOCUMENTED.has(n) and not completion.findDoc([n])
    if missing.size > 0: throw missing.sort.join(" ")

test "init.tl exports only what it says":
    names = completion.globalNames()
    ["asBool", "asBoolInv", "isSmaller", "qsort", "randomize", "_blockOr", "_exports"].each: n ->
        assert not names.has(n), n
    ["try", "min", "toString", "Number", "sleep", "Mock"].each: n -> assert names.has(n), n

test "members":
    values = [
        ["Args", (-> args)()], ["String", "a"], ["Number", 1], ["Number", 1.5], ["Number", 1.5f], ["Bool", true]
        ["List", [1]], ["MutableList", [1].mutable], ["Set", [|1|]], ["MutableSet", [|1|].mutable]
        ["Map", [a=1]], ["MutableMap", [a=1].mutable], ["Bytes", Bytes(1)], ["MutableBytes", Bytes.mutable(1)]
        ["Buffer", Buffer.new], ["Regex", Regex("a")], ["Match", Regex("a").match("a")], ["Function", (x -> x)]
        ["Task", !1], ["Queue", Queue.new], ["StackTrace", Task.stacktrace], ["Var", Var.new(1)]
        ["Image", Image.new(1, 1)], ["Path2D", Path2D.new], ["Hash", crypto.Hash("md5")], ["WeakMap", WeakMap.new], ["WeakValueMap", WeakValueMap.new]
        ["List", List], ["Map", Map], ["Set", Set], ["Object", Object], ["Task", Task], ["Decimal", Decimal]
        ["Buffer", Buffer], ["Image", Image], ["Canvas", Canvas], ["Queue", Queue]
        ["io", io], ["io.Socket", io.Socket], ["json", json], ["http", http], ["html", html], ["log", log], ["crypto", crypto]
        ["email", email], ["dom", dom], ["markdown", markdown], ["explore", explore], ["system", system]
    ]
    missing = List.mutable
    values.each: v ->
        base, value = multi(v[1], v[2])
        public(completion.memberNames(value).toList).each: n ->
            if not HIDDEN.has(n) and not completion.findDoc(completion.docKeysFor(base, value, n)):
                missing.add("$base.$n")
    if missing.size > 0: throw missing.join(" ")

test "short":
    # a line of 120 characters fits the screen, more than 10 lines nobody reads
    long = completion.docKeys().toList.filter: k ->
        lines = completion.docText(k)
        lines.size > 10 or lines.any(l -> l.size > 120)
    if long.size > 0: throw long.sort.join(" ")

test "examples":
    wrong = List.mutable
    completion.docKeys().toList.sort.each: key ->
        completion.docText(key).each: line ->
            if not line.startsWith("> ") or not line.find(" == "): continue
            code = line[3:]
            ok = (
                catch: e -> try(e.msg) or toString(e)
                res = code.eval
                isUndefined(res) or res == null or res == true
            )
            if ok != true: wrong.add("$key: $code ($ok)")
    if wrong.size > 0: throw "\n" + wrong.join("\n")
