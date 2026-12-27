
# every name the std modules and the live editor use exists: as a global, or as a module

MODULES = "../modules"

globals = completion.globalNames()
files = (
    found = List.mutable
    ["", "live/"].each: dir ->
        io.Dir("$MODULES/$dir").each: name -> found.add(dir + name) if name.endsWith(".tl")
    found.toList.sort
)
# (or, in the live editor, next to the module)
exists = name, file -> globals.has(name) or files.has("$name.tl") or (file.startsWith("live/") and files.has("live/$name.tl"))

unknown = file ->
    m = _Module_new(Buffer.new(compiler.compile(io.File("$MODULES/$file").readString, name=file)), file)
    _module_links(m).filter(name -> not exists(name, file))

test "names used by the modules":
    assert files.has("live/server.tl")
    files.each: file ->
        wrong = unknown(file)
        if wrong.size > 0: throw "$file uses $(wrong.join(", ")), which is not there"

test "log: back to stdout": log.setOutput("stdout")

# runs the lines in a repl, gives what it writes
session = lines ->
    out = Buffer.new
    in = Buffer.new
    lines.each: l -> in.write(l + "\n")
    repl.run({
        readClosed = -> in.size == 0
        find = what -> in.find(what)
        readString = n -> in.readString(n)
        write = -> out.write(args[1:].join("")); null
    })
    out.readString

test "repl":
    test "keeps names": assert session(["x = 5", "f = a -> a + x", "f(1)"]) == "> > > 6\n"
    test "a function sees one defined after it":
        assert session(["f = n -> g(n)", "g = n -> n * 2", "f(2)"]) == "> > > 4\n"
    test "goes on after an error":
        text = session(["nope", "1 + 2"])
        assert text.startsWith("> error: ") and text.endsWith("> 3\n")

test "a program that is started does not keep our sockets":
    s = io.Socket.listen(null, host="127.0.0.1")
    port = s.port
    child = !io.run("sleep", "1")
    Task.sleep(0.2)
    s.close
    again = io.Socket.listen(port, host="127.0.0.1")
    assert again.port == port
    again.close
    child.value
