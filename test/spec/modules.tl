
# every name the std modules and the live editor use exists: as a global, or as a module

MODULES = "../modules"

# names that are not there: mistakes not fixed yet
KNOWN = ["repl.tl"=["eval", "env"], "snippets.tl"=["eval"], "couchdb.tl"=["isDocument"], "log.tl"=["closesyslog"], "live/server.tl"=["actualPort"]]

globals = completion.globalNames()
files = (
    found = List.mutable
    ["", "live/"].each: dir ->
        io.Dir("$MODULES/$dir").each: name -> found.add(dir + name) if name.endsWith(".tl")
    found.toList.sort
)
exists = name -> globals.has(name) or name.startsWith("_") or files.has("$name.tl")

unknown = file ->
    m = _Module_new(Buffer.new(compiler.compile(io.File("$MODULES/$file").readString, name=file)), file)
    _module_links(m).filter(name -> not exists(name))

test "names used by the modules":
    assert files.has("live/server.tl")
    files.each: file ->
        names = unknown(file)
        known = KNOWN.get(file, [])
        wrong = names.filter(name -> not known.has(name))
        if wrong.size > 0: throw "$file uses $(wrong.join(", ")), which is not there"
        fixed = known.filter(name -> not names.has(name))
        if fixed.size > 0: throw "$file: take $(fixed.join(", ")) out of KNOWN, it is there now"
