# files, pipes and sockets are closed as soon as nothing refers to them

# how many files this process has open
openFiles = ->
    names = List.mutable
    io.Dir("/dev/fd").each: name -> names.add(name)
    names.size
# work leaves no files open
leavesNone = work ->
    work()
    Task.sleep(0.01)
    before = openFiles()
    20.times: work()
    Task.sleep(0.05)
    assert openFiles() <= before

test "reading and writing a file closes it":
    path = "/tmp/tl-files-spec-$(_unique())"
    leavesNone(-> io.File(path).write("one\ntwo\n"))
    leavesNone(-> io.File(path).read)
    leavesNone(-> io.File(path).readString)
    leavesNone(-> io.File(path).open(readonly=true).readLine)
    # all of what was written is there, also when it is closed at once
    big = "0123456789".times(100_000)
    io.File(path).open(truncate=true).write(big)
    Task.sleep(0.01)
    assert io.File(path).readString == big
    io.Path(path).unlink

test "a file in use stays open":
    s = io.File("runspec.tl").open(readonly=true)
    20.times: io.File("runspec.tl").read
    assert s.readLine.size > 0
    assert s.readLine.size > 0
    s.close
    s.close

test "running a program closes its pipes":
    leavesNone(-> io.run("true"))
    leavesNone(-> io.shell("exit 1", allowerror=true))
    assert io.shell("echo hi") == "hi\n"

test "a socket nothing refers to is closed, so the other side sees the end":
    server = io.Socket.listen(null, host="127.0.0.1")
    ends = List.mutable
    t = !(
        loop:
            c = server.accept
            if not c: break
            ends.add(c.read)
    )
    connect = -> (io.Socket.open("127.0.0.1", server.port); null)
    leavesNone(connect)
    assert ends.size == 21
    server.close
    t.value

test "a web server closes its connections":
    server = http.Server.new(null, host="127.0.0.1")
    t = !(server.serve: c -> c.write("hello"))
    leavesNone(-> (assert http.get("http://127.0.0.1:$(server.port)/") == "hello"; null))
    server.close
