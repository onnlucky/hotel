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

test "closing a socket with a stalled write does not leak FDs":
    was = _write_stall(0.3)
    catch: e -> _write_stall(was); throw e
    server = io.Socket.listen(null, host="127.0.0.1")
    peers = List.mutable
    big = "0123456789".times(200_000)
    before = openFiles()
    n = 10
    n.times:
        acc = !server.accept
        a = io.Socket.open("127.0.0.1", server.port)
        b = acc.value
        peers.add(b)
        w = !try(a.write(big), null)
        Task.sleep(0.01)
        a.close
        try(w.value, null)
    Task.sleep(0.6)
    after = openFiles()
    _write_stall(was)
    peers.each: p -> p.close
    server.close
    # only the n peer sockets (b) are still held open; all n closed (a) sockets must be freed
    assert after <= before + n + 2, "leaked closed sockets with stalled writes: before=$before after=$after (expected <= $(before + n + 2))"

test "a web server closes connections when handler throws after client disconnects":
    # if conn.error's flush(true) throws (broken pipe / closed peer), finish(conn) must still run
    kept = List.mutable
    server = http.Server.new(null, host="127.0.0.1")
    t = !(server.serve: c -> kept.add(c); Task.sleep(0.02); throw "handler boom")
    hit = ->
        c = io.Socket.open("127.0.0.1", server.port)
        c.write("GET / HTTP/1.0\r\n\r\n")
        c.close
        Task.sleep(0.04)
    hit()
    before = openFiles()
    10.times: hit()
    Task.sleep(0.05)
    after = openFiles()
    kept.clear
    server.close
    t.abort
    assert after <= before + 2, "leaked server sockets on handler error after client disconnect: before=$before after=$after"

test "closing a UdpSocket frees its FD":
    leavesNone(-> s = io.Socket.udp(0, host="127.0.0.1"); s.close)

test "Persist closes its FD on close and on corrupt file error":
    path = "/tmp/tl-persist-bad-$(_unique())"
    io.File(path).write("not valid repr\n")
    leavesNone(-> try(Persist.new(path), null))
    io.Path(path).unlink
    path2 = "/tmp/tl-persist-ok-$(_unique())"
    leavesNone(-> p = Persist.new(path2); p.close)
    io.Path(path2).unlink

test "dropping a Child closes its pipes so it exits and leaks no FDs":
    # cat exits as soon as its stdin closes; if Child is pinned by Waiter::Process its pipes stay open forever
    launchAndDrop = -> (_io_launch("/tmp", ["cat"], true, true, false, false, null, false); null)
    before = openFiles()
    5.times: launchAndDrop()
    Task.sleep(0.05)
    after = openFiles()
    assert after <= before + 2, "dropped Child leaked pipes/process: before=$before after=$after"

test "aborting io.run closes child pipes so it does not leak FDs":
    # yes writes forever until its stdout pipe is closed (SIGPIPE); aborting io.run must close stdout
    runAndAbort = ->
        t = !io.run("yes")
        Task.sleep(0.01)
        t.abort
        try(t.value, null)
    before = openFiles()
    5.times: runAndAbort()
    Task.sleep(0.05)
    after = openFiles()
    assert after <= before + 2, "aborted io.run leaked child pipes/process: before=$before after=$after"
