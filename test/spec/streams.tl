# reading a stream to its end, lines, errors of writing, and closing while others wait

name = "/tmp/tl-streams-spec-$(_unique())"
# a stream reading a file with this in it; the next one writes to the same file
streamOf = content ->
    io.File(name).write(content)
    io.File(name).open(readonly=true)
# the message of the error fn throws, or null
fails = fn ->
    catch: e -> return "$e"
    fn()
    null
# two connected sockets
pair = ->
    server = io.Socket.listen(null, host="127.0.0.1")
    other = !server.accept
    conn = io.Socket.open("127.0.0.1", server.port)
    return conn, other.value

test "read(size) gives what is left when the end comes first, then null":
    f = streamOf("abcde")
    assert f.read(3) == Bytes("abc")
    assert f.read(0) == Bytes()
    assert f.read(3) == Bytes("de")
    assert f.read(3) == null
    assert f.read(0) == Bytes()
    assert streamOf("").read(1) == null

test "readString(size) gives what is left when the end comes first, then null":
    f = streamOf("abcde")
    assert f.readString(3) == "abc"
    assert f.readString(0) == ""
    assert f.readString(3) == "de"
    assert f.readString(3) == null

test "a character cut short by the end becomes U+FFFD":
    cut = Bytes("ab", 0xE2, 0x82)
    assert streamOf(cut).readString == "ab\u{FFFD}"
    assert streamOf(cut).readLine == "ab\u{FFFD}"
    assert streamOf(cut).readString(100) == "ab\u{FFFD}"
    f = streamOf(cut)
    assert [f.readString(3), f.readString(3), f.readString(3)] == ["ab", "\u{FFFD}", null]
    f = streamOf(cut)
    assert [f.readString(4), f.readString(1), f.readString(1)] == ["ab", "\u{FFFD}", null]
    # before a new line too
    f = streamOf(cut + "\nnext")
    assert [f.readLine, f.readLine, f.readLine] == ["ab\u{FFFD}", "next", null]

test "readString(size) does not cut characters, and always gives at least one":
    f = streamOf("a€€")
    assert [f.readString(3), f.readString(3), f.readString(3), f.readString(3)] == ["a", "€", "€", null]
    f = streamOf("€é")
    assert [f.readString(1), f.readString(1), f.readString(1)] == ["€", "é", null]

test "a character that comes in two parts":
    a, b = pair()
    text = !b.readString(2)
    a.write(0xE2)
    Task.sleep(0.01)
    a.write(0x82, 0xAC)
    assert text.value == "€"

test "readLine":
    f = streamOf("one\n\ntwo\r\nlast")
    assert [f.readLine, f.readLine, f.readLine, f.readLine, f.readLine] == ["one", "", "two\r", "last", null]
    # what comes after a line is still there
    f = streamOf("one\ntwo")
    assert f.readLine == "one"
    assert f.read == Bytes("two")

test "lines longer than one read, and many of them":
    long = "0123456789".times(100_000)
    f = streamOf([long, "\n", long, "x\n", "end"])
    assert f.readLine == long
    assert f.readLine == long + "x"
    assert f.readLine == "end"
    lines = List.fill(30_000): i -> "line $i"
    f = streamOf(lines.join("\n"))
    assert List.fill(30_000, i -> f.readLine) == lines
    assert f.readLine == null

test "find across reads":
    f = streamOf(["x".times(65_535), "\r\n", "y".times(100_000), "\r\nz"])
    assert f.find("\r\n") == 65_536
    assert f.find("\r\n", from=65_537) == 165_538
    assert f.find("\r\n", from=65_537, upto=100_000) == null
    assert f.find("\r\n") == 65_536
    assert f.find("nothing") == null

test "two tasks reading lines each get a whole one":
    a, b = pair()
    lines = [!b.readLine, !b.readLine]
    Task.sleep(0.01)
    a.write("one\ntwo\n")
    assert Task.waitAll(lines).sort == ["one", "two"]

test "several readers of one stream take whole pieces":
    a, b = pair()
    lines = List.fill(400): i -> "line $i"
    readers = List.fill(8): !(
        got = List.mutable
        loop:
            line = b.readLine
            if line == null: break
            got.add(line)
            Task.yield
        got.toList
    )
    # in small parts, that end anywhere
    text = lines.join("\n") + "\n"
    1.to(text.size // 7 + 1): i ->
        a.write(text[(i - 1) * 7 + 1:min(i * 7, text.size)])
        if i % 5 == 0: Task.sleep(0)
    a.close
    assert Task.waitAll(readers).flatten.toSet == lines.toSet
    assert Task.waitAll(readers).flatten.size == 400

test "several readers of a number of bytes":
    a, b = pair()
    reads = List.fill(50): i -> { i % 2 == 0 }: !b.read(4)
                                { }: !Bytes(b.readString(4))
    all = !b.readString
    1.to(50): i -> a.write("<$(i + 9)"); Task.yield; a.write(">")
    assert Task.waitAll(reads).toSet == List.fill(50, i -> Bytes("<$(i + 9)>")).toSet
    a.close
    assert all.value == ""

test "waiting to read does not keep writes and close waiting":
    a, b = pair()
    waiting = [!a.readLine, !a.read(10), !a.find("x"), !a.readByte]
    Task.sleep(0.01)
    a.write("one\n")
    a.flush
    assert b.readLine == "one"
    a.close
    assert Task.waitAll(waiting) == [null, null, null, null]

test "closing ends the reading of other tasks":
    a, b = pair()
    reads = [!a.read(10), !a.readString(10), !a.readLine, !a.readByte]
    Task.sleep(0.01)
    a.close
    a.close
    assert Task.waitAll(reads) == [null, null, null, null]

test "Buffer.find goes on where it stopped":
    b = Buffer.new("aab")
    assert b.find("abc") == null
    b.write("c")
    assert b.find("abc") == 2
    assert b.find("abc", 3) == null
    b.write("abc")
    assert b.find("abc", 3) == 5
    assert b.find("abc") == 2
    assert b.find("abc", 1, 3) == null
    assert b.find("abc", 1, 4) == 2
    b.read(2)
    assert b.find("abc") == 3
    b.rewind
    assert b.find("abc") == 2
    b.clear
    b.write("xabc")
    assert b.find("abc") == 2

test "Buffer.rewind does not go back past a write":
    b = Buffer.new("0123456789")
    b.read(2)
    b.write("x")
    assert b.rewind.size == 9
    b.read(1)
    assert b.rewind.readString == "23456789x"

test "errors of writing a file are thrown":
    readonly = -> streamOf("abc")
    assert fails(-> f = readonly(); f.write("x"); f.flush).find("Bad file descriptor")
    assert fails(-> f = readonly(); f.write("x"); f.writeclose).find("Bad file descriptor")
    assert fails(-> f = readonly(); f.write("x"); Task.sleep(0.01); f.write("y")).find("Bad file descriptor")
    f = readonly()
    f.write("x")
    assert fails(-> f.close).find("Bad file descriptor")
    # it is closed all the same
    assert f.file.isClosed
    f.close

test "all is written when flush, close and File.write return":
    f = io.File(name).open(create=true, truncate=true)
    f.write("0123456789".times(100_000))
    assert f.flush == 0
    assert io.Path(name).size == 1_000_000
    f.buffer
    f.write("abc")
    assert f.flush == 3
    f.write("def")
    f.close
    assert io.Path(name).size == 1_000_006
    assert io.File(name).write("new") == 3
    assert io.File(name).readString == "new"
    io.Path(name).unlink

test "closing a connection the other side dropped does not throw":
    a, b = pair()
    b.write("not read")
    Task.sleep(0.01)
    a.close
    Task.sleep(0.01)
    b.write("x".times(100_000))
    Task.sleep(0.01)
    b.close
    b.close

test "closing while another task writes to who does not read":
    a, b = pair()
    big = "0123456789".times(2_000_000)
    writes = [!fails(-> a.write(big); a.flush), !fails(-> a.write(big))]
    Task.sleep(0.02)
    closing = !a.close
    Task.waitAll(writes)
    assert a.file.isClosed
    # the first write goes on to its end
    assert b.readString.size >= big.size
    closing.value

test "Server.serve returns when the server is closed":
    server = io.Socket.listen(null, host="127.0.0.1")
    seen = List.mutable
    serving = !(server.serve: client -> seen.add(client.readLine))
    conn = io.Socket.open("127.0.0.1", server.port)
    conn.write("hello\n")
    Task.sleep(0.02)
    server.close
    serving.value
    assert seen.toList == ["hello"]

test "a large file":
    part = Bytes("0123456789€", 0xFF)
    big = Bytes(List.fill(20_000, 0).map(_ -> part))
    io.File(name).write(big)
    assert io.File(name).read == big
    assert io.File(name).readString == String(big)
    io.Path(name).unlink
    assert fails(-> io.File(name).read).find("No such file or directory")

test "reading what is no file on disk":
    assert io.File("/dev/null").read == null
    assert io.File("/dev/null").readString == ""

test "reading is replayed from a tape":
    tape = _tape_new()
    f = streamOf("one\ntwo\nthree")
    read = -> [f.readLine, f.readString(2), f.readByte, f.read(10), f.read(10)]
    journal = _journal_new()
    first = Task.new(tape=tape, journal=journal).run(read).value
    assert first == ["one", "tw", 111, Bytes("\nthree"), null]
    _journal_undo(journal)
    assert Task.new(tape=tape, journal=_journal_new()).run(read).value == first
    assert f.read(1) == null
    io.Path(name).unlink
