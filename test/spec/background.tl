# a program ends when its script is done and only background tasks are left, also when those wait to read

start = """
    background = &work -> !(Task.current.background(true); work())
    srv = io.Socket.listen(0, host="127.0.0.1")
    connect = -> io.Socket.open("127.0.0.1", srv.port)
    a = connect()
    b = srv.accept

    """

# runs it, and kills it when it did not end by itself
limited = """
    "$$0" "$$1" & tl=$$!
    (sleep 4; kill $$tl) >/dev/null 2>&1 & guard=$$!
    wait $$tl || echo "still running, or failed"
    kill $$guard
    """

# what a script prints
printed = script ->
    path = "/tmp/tl-background-spec-$(_unique()).tl"
    io.File(path).write(start + script + "\nnull\n")
    text = io.run("sh", "-c", limited, system.exe, path, allowerror=true)
    io.Path(path).unlink
    text.split("\n", keepempty=false)

test "a background task that waits to read, to accept or for a line does not keep the program running":
    assert printed("background(a.readString)\nTask.sleep(0.05)\nprint 1") == ["1"]
    assert printed("background(a.readLine)\nbackground(b.readByte)\nTask.sleep(0.05)\nprint 1") == ["1"]
    assert printed("background(srv.accept)\nTask.sleep(0.05)\nprint 1") == ["1"]

test "any other task that waits to read does":
    late = "background((Task.sleep(0.2); b.write(\"hi\\n\")))\n"
    assert printed(late + "!(print a.readLine)") == ["hi"]
    # also when a background task was reading before it, or started after it
    assert printed(late + "background(a.readLine)\nTask.sleep(0.05)\n!(print a.readLine or \"end\")\n!(Task.sleep(0.3); b.close)") == ["end"]
    assert printed(late + "!(print a.readLine)\nTask.sleep(0.05)\nbackground(a.readLine)") == ["hi"]

test "not any more when it was aborted, and only the background task still reads":
    assert printed("background(a.readLine)\nt = !a.readLine\nTask.sleep(0.05)\nt.abort\nprint 1") == ["1"]

test "what a background task writes is written before the program ends":
    # more than fits in a pipe, so that this is still going on when the script is done
    text = printed("background(io.stdout.write(\"x\".times(3_000_000)))\nTask.yield")
    assert text.size == 1 and text[1].size == 3_000_000

test "a script can wait for a background task":
    assert printed("t = background((Task.sleep(0.05); Task.sleep(0.05); 5))\nprint t.value") == ["5"]
    late = "background((Task.sleep(0.05); b.write(\"one\\n\"); Task.sleep(0.05); b.write(\"two\\n\")))\n"
    assert printed(late + "t = background([a.readLine, a.readLine])\nprint t.value") == ["[\"one\", \"two\"]"]
