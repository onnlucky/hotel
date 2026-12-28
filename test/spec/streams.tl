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
# more than fits in what the system keeps between the two sides of a connection
much = "0123456789".times(500_000)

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
    f = streamOf("abc")
    assert fails(-> f.write("x")).find("Bad file descriptor")
    [(s -> s.flush), (s -> s.writeclose), (s -> s.close)].each: end ->
        g = streamOf("abc")
        g.buffer
        g.write("x")
        assert fails(-> end(g)).find("Bad file descriptor")
        # after a close that failed it is closed all the same
        g.close
        assert g.file.isClosed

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
    assert fails(-> 10.times: b.write("x".times(100_000)); Task.sleep(0.01))
    b.close
    b.close

test "close waits for its turn when another task writes":
    a, b = pair()
    writing = !a.write(much)
    Task.yield
    closing = !a.close
    late = !fails(-> a.write("late"))
    Task.sleep(0.05)
    assert closing.isDone == false
    assert b.readString.size == much.size
    writing.value
    closing.value
    assert late.value.find("closed")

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

# a program with pipes to its input and from its output
launch = cmd ->
    child = _io_launch("/tmp", cmd, true, true, false, true, null, false)
    return io.Stream.new(child.in), io.Stream.new(child.out)

test "write a lot, close, while reading the answer, of a program":
    input, output = launch(["cat"])
    writing = !(input.write(much); input.close)
    assert output.readString.size == much.size
    writing.value

test "write a lot, close for writing, while reading the answer, of a server":
    a, b = pair()
    !(
        buf = Buffer.new
        while b.readInto(buf) > 0: b.write(buf)
        b.close
    )
    writing = !(a.write(much); a.writeclose)
    assert a.readString.size == much.size
    writing.value

test "write returns when all of it is out, however slow the other side reads":
    a, b = pair()
    out = Var.new(0)
    writing = !(a.write(much); out.set(1); a.close; out.set(2))
    var got = 0
    loop:
        part = b.read(much.size // 5)
        if not part: break
        got += part.size
        if got < much.size // 2: assert out.get == 0
        Task.sleep(0.05)
    writing.value
    assert got == much.size and out.get == 2

test "a program that starts to read late gets all":
    input, output = launch(["sh", "-c", "sleep 0.7; wc -c"])
    input.write(much)
    input.close
    assert Number(output.readString.trim) == much.size

test "buffer, then close or writeclose, is buffer, flush, then close or writeclose":
    ends = [(s -> s.close), (s -> s.flush; s.close), (s -> s.writeclose; s.close), (s -> s.flush; s.writeclose; s.close)]
    # more than fits, so that it has to wait for the reader
    [much, "abc", ""].each: text ->
        ends.each: end ->
            a, b = pair()
            a.buffer
            a.write(text)
            reading = !b.readString
            end(a)
            assert reading.value.size == text.size
    # the error too, for a side that is gone
    ends.each: end ->
        a, b = pair()
        a.write("not read")
        Task.sleep(0.01)
        b.close
        Task.sleep(0.01)
        a.buffer
        a.write(much)
        assert fails(-> end(a))
        a.close
        assert a.file.isClosed

test "abort does not wait, and wakes who reads and writes":
    a, b = pair()
    stuck = [!fails(-> a.write(much)), !fails(-> a.readLine), !fails(-> a.write("next")), !fails(-> a.close)]
    Task.sleep(0.05)
    assert stuck.any(t -> t.isDone) == false
    start = time()
    a.abort
    a.abort
    assert time() - start < 0.1
    errors = Task.waitAll(stuck)
    assert errors[1].find("aborted") and errors[2].find("aborted") and errors[3], errors
    assert errors[4] == null
    assert fails(-> a.write("x"))
    assert fails(-> a.read(1)).find("aborted")
    a.close
    # part of it was out
    got = try(b.readString, "") or ""
    assert got.size < much.size

test "holding back does not wait for a write that is going on":
    a, b = pair()
    writing = !try(a.write([1, 2, 3], much), 0)
    Task.sleep(0.02)
    a.buffer
    holding = !a.write("held")
    Task.sleep(0.02)
    assert holding.isDone
    a.abort
    b.close
    writing.value

test "abort drops what buffer held back":
    a, b = pair()
    a.buffer
    a.write("lost")
    a.abort
    got = b.readString or ""
    assert got == ""

test "a task aborted in a write aborts the connection, not when the write was done":
    a, b = pair()
    writing = !a.write(much)
    Task.sleep(0.05)
    writing.abort
    Task.sleep(0.01)
    assert fails(-> a.write("in the middle of the other"))
    got = try(b.readString, "") or ""
    assert got.size < much.size
    a, b = pair()
    writing = !a.write("whole")
    writing.value
    writing.abort
    a.write(", more")
    a.close
    assert b.readString == "whole, more"
    # a file is written at once: it can be used by others
    f = io.File(name).open(create=true, truncate=true)
    writing = !f.write("one ")
    Task.yield
    writing.abort
    try(writing.value)
    f.write("two")
    f.close
    assert io.File(name).readString.endsWith("two")
    io.Path(name).unlink

test "a program that ended: writing throws, writeclose and close do not":
    input, output = launch(["true"])
    output.read
    assert fails(-> input.write(much)).find("write: failed")
    assert fails(-> input.write("x")).find("write: failed")
    input.writeclose
    input.close

test "a file that is the input of the program is read from its start to its end":
    script = name + ".tl"
    io.File(script).write("print io.File('/dev/stdin').readString.size")
    io.File(name).write(much)
    out = io.shell('"$0" "$1" < "$2"', system.exe, script, name)
    io.Path(script).unlink
    io.Path(name).unlink
    assert out == "$(much.size)\n"

test "readString(size) decodes only the first character when it has to look further":
    f = streamOf([0xE2, 0x82, 0xF0, 0x9F, 0x98, 0x80, "abc"])
    assert List.fill(6, _ -> f.readString(1) or "end").join("|") == "\u{FFFD}|\u{1F600}|a|b|c|end"
    f = streamOf([0xE2, 0x82, 0x0A, "b"])
    assert [f.readString(1), f.readString(1), f.readString(1)] == ["\u{FFFD}", "\n", "b"]
    io.Path(name).unlink

test "readString(size) does not wait for more after an invalid character":
    a, b = pair()
    a.write(0xE2, 0x82, 0xF0, 0x9F, 0x98, 0x80)
    assert b.readString(1) == "\u{FFFD}"
    assert b.readString(1) == "\u{1F600}"

test "size and readClosed do not wait for a task that reads":
    a, b = pair()
    reading = [!b.readInto(Buffer.new), !b.readLine]
    Task.sleep(0.01)
    late = !(Task.sleep(1); a.close)
    start = time()
    assert b.size == 0
    assert not b.readClosed
    assert time() - start < 0.5
    late.abort
    a.close
    assert Task.waitAll(reading) == [0, null]

test "close and writeclose send what buffer held back":
    f = io.File(name).open(create=true, truncate=true)
    f.buffer
    f.write("abc")
    f.close
    assert io.File(name).readString == "abc"
    f = io.File(name).open(create=true, truncate=true)
    f.buffer
    f.write("defg")
    f.writeclose
    assert io.File(name).readString == "defg"
    io.Path(name).unlink

test "close sends what was held back when another task writes":
    [(s -> s.close), (s -> s.writeclose)].each: end ->
        a, b = pair()
        writing = !a.write(much)
        Task.yield
        a.buffer
        a.write("held")
        closing = !end(a)
        Task.yield
        late = !try((a.write("late"); "sent"), "threw")
        text = b.readString
        writing.value
        closing.value
        same = text == much + "held" + ({ late.value == "sent" }: "late"
                                        {                      }: "")
        assert same

test "a buffered write after close throws":
    [(s -> s.close), (s -> s.writeclose)].each: end ->
        a, b = pair()
        a.buffer
        a.write("abc")
        end(a)
        a.buffer
        2.times: assert try((a.write("lost"); "sent"), "threw") == "threw"
        assert b.readString == "abc"

test "closing while others write, flush and read keeps no streams":
    seen = WeakMap.new
    20.times:
        a, b = pair()
        seen.set(a.wbuf, true)
        tasks = [!try(a.write(much), 0), !try(a.flush, 0), !try(a.writeclose, 0), !a.close, !b.read]
        Task.waitAll(tasks)
        b.close
    Task.sleep(0.05)
    assert seen.size <= 2

test "many small writes are done in the order asked for, among other files and reads":
    b = io.File(name).open(create=true, truncate=true)
    expect = List.mutable
    1.to(50): i ->
        1.to(5): n -> b.write("$i.$n ", Bytes("b"), "\n"); expect.add("$i.$n b\n")
        if i % 7 == 0: assert io.File(name).readString == expect.join("")
        if i % 5 == 0: assert io.Path(name).size == expect.join("").size
    assert b.write("") == 0
    assert b.write("é", Bytes(1, 2), "x") == 5
    b.close
    assert io.File(name).read == Bytes(expect.join(""), "é", 1, 2, "x")
    io.Path(name).unlink

test "writes of several tasks to one stream stay whole and in the order of each":
    a, b = pair()
    reader = !b.readString
    Task.waitAll(1.to(4).map(id ->
        !(1.to(500): n -> a.write("<$id:", Bytes("$n"), ">"); Task.yield if n % 50 == 0)))
    a.close
    parts = reader.value.split(">", keepempty=false)
    assert parts.size == 2000
    1.to(4): id ->
        mine = parts.filter(p -> p.startsWith("<$id:"))
        assert mine == 1.to(500).map(n -> "<$id:$n")

test "small writes to who does not read wait":
    a, b = pair()
    count = Var.new(0)
    writer = !(loop: a.write("0123456789".times(10)); count.set(count.get + 1))
    # until the system takes no more, which can be a while on a busy machine
    var before = 0
    var tries = 0
    while tries < 100 and (before == 0 or count.get != before):
        before = count.get
        tries += 1
        Task.sleep(0.05)
    stopped = before > 0 and count.get == before
    writer.abort
    a.close
    b.close
    assert stopped

test "small writes throw when the other side is gone":
    a, b = pair()
    b.close
    failed = Var.new(false)
    task = !(try((loop: a.write("line\n")), failed.set(true)))
    Task.sleep(0.2)
    task.abort
    assert failed.get
    a.close

test "readLine: empty lines, characters past ascii, invalid bytes, and a last line without new line":
    io.File(name).write("a\n\n€é\n", Bytes(0xFF, "x"), "\nb\r\n", "y".times(100_000), "\nend")
    f = io.File(name).open
    lines = List.mutable
    loop:
        line = f.readLine
        if line == null: break
        lines.add(line)
    assert lines.toList == ["a", "", "€é", "\u{FFFD}x", "b\r", "y".times(100_000), "end"]
    assert f.readLine == null
    f.close
    io.Path(name).unlink

test "readLine waits for a line, also mixed with other reads":
    a, b = pair()
    first = !b.readLine
    a.write("on")
    Task.sleep(0.01)
    a.write("e\ntwo\n12345three\n")
    assert first.value == "one"
    assert b.readLine == "two"
    assert b.readString(5) == "12345"
    second = !b.readLine
    third = !b.readLine
    assert second.value == "three"
    a.write("four\n")
    assert third.value == "four"
    last = !b.readLine
    Task.yield
    a.close
    assert last.value == null

test "concurrent Buffer writes to one stream do not interleave":
    a, b = pair()
    n = 500_000
    bufA = Buffer.new("A".times(n))
    bufB = Buffer.new("B".times(n))
    reader = !b.readString
    t1 = !a.write(bufA)
    t2 = !a.write(bufB)
    Task.waitAll(t1, t2)
    a.close
    got = reader.value
    assert got.size == 2 * n
    ab = got[:n] == "A".times(n) and got[n + 1:] == "B".times(n)
    ba = got[:n] == "B".times(n) and got[n + 1:] == "A".times(n)
    assert ab or ba, "concurrent Buffer writes interleaved"
