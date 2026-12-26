# what tasks wait for outside the program: timers, connections, processes, fifos

listen = -> io.Socket.listen(null, host="127.0.0.1")
connect = server -> io.Socket.open("127.0.0.1", server.port)
# run code in a tl of its own, which has to end by itself; what it printed, and the seconds it took
runs = code ->
    path = "/tmp/tl-host-spec-$(_unique())-$(io.pid).tl"
    io.File(path).write(code)
    start = time()
    out = io.run(system.exe, path)
    took = time() - start
    io.Path(path).unlink
    return out, took

test "an aborted task that waits for a connection, data or a process ends at once":
    server = listen()
    c = connect(server)
    udp = io.Socket.udp()
    server.accept
    ts = [!server.accept, !c.readLine, !udp.receive, !io.run("sleep", "3")]
    start = time()
    Task.sleep(0.05)
    ts.each: t -> t.abort; t.result
    assert time() - start < 2
    c.close; server.close

test "what an aborted task waited for goes to the next one that reads":
    server = listen()
    a = !server.accept
    Task.sleep(0.01)
    a.abort
    b = !server.accept
    c = connect(server)
    s = b.value
    a2 = !c.readLine
    Task.sleep(0.01)
    a2.abort
    s.write("one\ntwo\n")
    assert c.readLine == "one"
    assert c.readLine == "two"
    c.close; s.close; server.close

test "a program ends when only aborted tasks wait":
    ["server.accept", "io.run(\"sleep\", \"3\")", "Task.sleep(3)", "io.Socket.udp().receive"].each: work ->
        ["Task.sleep(0.02)", "Task.yield"].each: pause ->
            out, took = runs("server = io.Socket.listen(null, host=\"127.0.0.1\")\nt = !$work\n$pause\nt.abort\nprint \"done\"\n")
            assert out == "done\n", work, pause
            assert took < 2, work, pause

test "timers go in the order they are due, also when others are aborted":
    seen = List.mutable
    ts = [0.03, 0.01, 0.02, 0.01].map(s, i -> !(Task.sleep(s); seen.add([s, i])))
    gone = List.fill(200): i -> !(Task.sleep(0.005 + i / 10000); seen.add("gone"))
    Task.yield
    gone.each: t -> t.abort
    Task.waitAll(ts)
    assert seen.toList == [[0.01, 2], [0.01, 4], [0.02, 3], [0.03, 1]]

test "other tasks go on while a fifo waits for its other end":
    path = "/tmp/tl-host-spec-$(_unique())-$(io.pid)"
    io.run("mkfifo", path)
    reading = !io.File(path).readString
    Task.sleep(0.02)
    assert not reading.isDone
    big = "0123456789".times(50_000)
    w = io.File(path).open
    w.write(big)
    w.close
    assert reading.value == big
    io.Path(path).unlink

test "devices can be read":
    assert io.File("/dev/zero").open(readonly=true).read(3) == Bytes(0, 0, 0)
    assert io.File("/dev/urandom").open(readonly=true).read(3).size == 3
    assert io.File("/dev/null").open(readonly=true).readString.isEmpty

test "many host names are looked up at once":
    ports = Task.waitAll(List.fill(300): i -> !try(io.Socket.open("localhost", 1), "refused"))
    assert ports.all(p -> p == "refused")

test "a socket an aborted task was reading is closed, once the cycle its error makes is collected":
    # in a program of its own: how much garbage makes the collector run depends on what ran before
    out = runs('''
        openFiles = ->
            var n = 0
            io.Dir("/dev/fd").each: name -> n += 1
            n
        server = io.Socket.listen(null, host="127.0.0.1")
        before = openFiles()
        20.times:
            c = io.Socket.open("127.0.0.1", server.port)
            t = !c.readLine
            Task.sleep(0.002)
            t.abort
        # the other ends stay open, so nothing else ends the reads
        ends = List.fill(20): server.accept
        200_000.times: (xs = List.mutable; xs.add(xs))
        Task.sleep(0.05)
        print openFiles() <= before + ends.size + 1
        ''')
    assert out == "true\n"

test "each task that waits on one socket gets its turn, also when others are aborted":
    server = listen()
    ts = List.fill(5): !server.accept
    Task.sleep(0.01)
    ts[1].abort; ts[3].abort
    cs = List.fill(3): connect(server)
    ss = Task.waitAll(ts[2], ts[4], ts[5])
    assert ss.size == 3
    # the first that waits is aborted when there is something for it already
    rs = List.fill(2): !cs[1].readLine
    Task.sleep(0.01)
    at, peer = ss.find(s -> s.port == cs[1].local_port)
    peer.write("one\n")
    rs[1].abort
    peer.write("two\n")
    assert rs[2].value.size == 3
    [cs, ss].each: xs -> xs.each: x -> x.close
    server.close

test "a task that keeps busy does not keep others from their sockets":
    [(-> io.Path("/tmp").exists), (-> Task.yield)].each: work ->
        server = listen()
        c = connect(server)
        s = server.accept
        start = time()
        t = !(s.readLine; time() - start)
        busy = !(while time() - start < 0.5 and not t.isDone: work())
        Task.sleep(0.02)
        c.write("hi\n")
        assert t.value < 0.3
        busy.value
        c.close; s.close; server.close

test "opening our own stdout, stderr or stdin by path leaves them as they are":
    path = "/tmp/tl-host-spec-$(_unique())-$(io.pid).tl"
    # what reads is slow, so the pipe is full
    size = code -> io.File(path).write(code); io.shell("($(system.exe) $path 2>&1; echo end) | (sleep 0.1; wc -c)").trim
    assert size("io.File(\"/dev/stdout\").write(\"head\\n\")\nprint \"x\".times(200_000)") == "200010"
    assert size("io.File(\"/dev/stderr\").write(\"head\\n\")\nprint \"x\".times(200_000)") == "200010"
    assert size("io.File(\"/dev/stdout\").write(\"x\".times(200_000)); null") == "200004"
    io.File(path).write("print io.File(\"/dev/stdin\").open(readonly=true).readLine")
    assert io.shell("(echo one; sleep 0.1; echo two) | ($(system.exe) $path; cat)") == "one\ntwo\n"
    io.Path(path).unlink
