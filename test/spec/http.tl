# the web server and client of modules/http.tl, on this computer

# a server on a free port answering with handler, while block(url) runs
serving = handler, block ->
    server = http.listen()
    bg = !server.serve(handler)
    res = try(block("http://localhost:$(server.port)"), "failed")
    server.close
    bg.abort
    res

test "a server answers":
    res = serving((req -> req.write("$(req.method) $(req.url.path)")), (url -> http.get("$url/a")))
    assert res == "GET /a", res

test "a server may answer without reading the request":
    res = serving((req -> req.write("hi")), (url ->
        Task.waitAll(List.fill(100): !try(http.get(url), "failed"))))
    assert res.count(r -> r == "hi") == 100, "$(res.count(r -> r != "hi")) of 100 failed"

test "maxConnections is how many requests a server handles at once":
    [1, 3].each: limit ->
        server = http.listen(maxConnections=limit)
        var now = 0
        var most = 0
        var n = 0
        bg = !server.serve: req ->
            now += 1
            most = max(most, now)
            n += 1
            nr = n
            Task.sleep(0.02)
            now -= 1
            # one that fails gives back its place too
            if nr % 3 == 0: throw "failing on purpose"
            req.write("hi")
        url = "http://localhost:$(server.port)/"
        res = Task.waitAll(List.fill(12): !try(http.get(url), "failed"))
        assert res.count(r -> r == "hi") == 8, res
        assert most == limit
        server.close
        bg.value

test "a server with maxConnections that is closed lets its last requests finish":
    server = http.listen(maxConnections=2)
    bg = !server.serve(req -> Task.sleep(0.2); req.write("hi"))
    url = "http://localhost:$(server.port)/"
    getting = List.fill(2): !http.get(url)
    Task.sleep(0.1)
    server.close
    assert Task.waitAll(getting).all(r -> r == "hi")
    bg.value

test "a server may answer without reading what is posted":
    big = "x".times(1000).times(1000)
    res = serving((req -> req.write("$(req.method)")), (url ->
        1.to(10).map(i -> try(http.post(url, big), "failed"))))
    assert res.count(r -> r == "POST") == 10, "$(res.count(r -> r != "POST")) of 10 failed"

test "a server that fails still answers":
    res = serving((req -> req.status = 404; req.write("none")), (url ->
        1.to(20).map(i -> try(http.get(url), "failed"))))
    assert res.count(r -> r == "none") == 20, res

test "a server does not wait long for a client that keeps its side open":
    server = http.listen()
    bg = !server.serve(req -> req.write("hi"))
    conn = io.Socket.open("localhost", server.port)
    conn.write("GET / HTTP/1.0\r\n\r\n")
    assert conn.readString.endsWith("hi") # all of it: the server says it is done at once
    start = time()
    # writing fails once the server has closed its side too
    ended = (catch: e -> return true
        100.times: conn.write("x"); Task.sleep(0.05)
        false)
    assert ended and time() - start < 4, "still open after $(time() - start)"
    server.close
    bg.abort

test "a client that reads slowly gets the whole answer":
    # it takes longer than a server waits for a client to close its side
    big = "0123456789".times(800_000)
    size = serving((req -> req.write(big)), (url ->
        conn = io.Socket.open("localhost", Number(url.split(":")[-1]))
        conn.write("GET / HTTP/1.0\r\n\r\n")
        conn.read(conn.find("\r\n\r\n") + 3)
        var n = 0
        loop:
            part = conn.read(400_000)
            if not part: break
            n += part.size
            Task.sleep(0.2)
        n))
    assert size == big.size

test "a client gets the answer of a server that does not read what is posted":
    # more than fits on the way, and the server closes at once
    server = io.Socket.listen(null)
    bg = !(
        conn = server.accept
        conn.readLine
        conn.write("HTTP/1.0 413 Too Large\r\nContent-Length: 2\r\n\r\nno")
        Task.sleep(0.2)
        conn.close
    )
    body, res = http.post("http://localhost:$(server.port)/", "x".times(20_000_000))
    assert res.status == 413
    server.close
    bg.value

test "a client that takes nothing of its answer is dropped":
    big = "0123456789".times(800_000)
    server = http.listen(writeTimeout=0.5)
    bg = !server.serve(req -> req.write(big))
    # how much there is to read after a while, for one that closed its side and one that did not
    getting = half ->
        conn = io.Socket.open("localhost", server.port)
        conn.write("GET / HTTP/1.0\r\n\r\n")
        if half: conn.writeclose
        Task.sleep(3.6)
        var n = 0
        catch: e -> return n # the connection can be reset
        loop:
            part = conn.read(100_000)
            if not part: return n
            n += part.size
    sizes = Task.waitAll(!getting(true), !getting(false))
    server.close
    bg.abort
    assert sizes.all(n -> n < big.size), sizes

test "a request that is aborted, or its answer dropped, stops sending":
    server = io.Socket.listen(null, host="127.0.0.1")
    url = "http://127.0.0.1:$(server.port)/"
    big = "0123456789".times(2_000_000)
    # the server gets less than all of it
    rest = conn ->
        catch: e -> return 0
        conn.readString.size
    accepting = !server.accept
    posting = !http.post(url, big)
    conn = accepting.value
    Task.sleep(0.1)
    posting.abort
    Task.sleep(0.3)
    assert rest(conn) < big.size
    accepting = !server.accept
    text = !(
        body, res = http.send("POST", url, big, stream=true)
        body.readString
    )
    conn = accepting.value
    conn.write("HTTP/1.0 200 Ok\r\nContent-Length: 2\r\n\r\nno")
    assert text.value == "no"
    Task.sleep(0.3)
    assert rest(conn) < big.size
    server.close

test "a handler that waits does not keep the program going":
    script = "/tmp/tl-httpwait-spec-$(_unique()).tl"
    io.File(script).write([
        "server = http.listen(host=\"127.0.0.1\")"
        "bg = !server.serve: r -> r.url; Queue.new.get"
        "s = io.Socket.open(\"127.0.0.1\", server.port)"
        "s.write(\"GET / HTTP/1.0\\r\\n\\r\\n\")"
        "Task.sleep(0.1)"
        "server.close"
        "s.close"
        "print \"end\""
    ].join("\n"))
    start = time()
    io.run(system.exe, script)
    assert time() - start < 5
    io.Path(script).unlink

test "a server may send an answer in parts":
    # the second part waits until the client has the first
    seen = Queue.new
    server = req ->
        req.setHeader("X-Test", "yes")
        req.write("one ")
        req.flush
        seen.get
        req.write("two ")
        req.write("three")
    res = serving(server, (url ->
        conn = io.Socket.open("localhost", Number(url.split(":")[-1]))
        conn.write("GET / HTTP/1.0\r\n\r\n")
        head = conn.readString(conn.find("\r\n\r\none ") + 7)
        seen.add("go")
        [head, conn.readString]))
    head = res[1]
    rest = res[2]
    assert head.find("X-Test: yes") and not head.find("Content-Length"), head
    assert rest == "two three", rest

test "the client reads an answer in parts whole":
    res = serving((req -> 1.to(3).each: i -> req.write("part $i;"); req.flush), (url -> http.get(url)))
    assert res == "part 1;part 2;part 3;", res

test "an error after a part went out adds nothing to it":
    res = serving((req -> req.write("part"); req.flush; throw "on purpose"), (url -> http.get(url)))
    assert res == "part", res

# what a server with this handler answers to exactly this request; nothing more is sent after it
rawly = handler, request ->
    serving(handler, (url ->
        conn = io.Socket.open("localhost", Number(url.split(":")[-1]))
        conn.write(request)
        conn.writeclose
        conn.readString))

# what a handler sees of a body, or the error
bodyOf = req -> (catch: e -> req.write("error: $(e.msg)"); return null
                 req.write("body: $(repr(req.body))"))
posted = headers, body -> rawly(bodyOf, Buffer.new("POST / HTTP/1.1\r\nContent-Type: text/plain\r\n$headers\r\n\r\n", body)).split("\r\n\r\n")[-1]

# what the client makes of exactly this answer
answered = answer, method(="GET") ->
    server = io.Socket.listen(null)
    bg = !(
        conn = server.accept
        conn.find("\r\n\r\n")
        conn.write(answer)
        conn.close
    )
    res = (catch: e -> return "error: $(e.msg)"
           http.send(method, "http://localhost:$(server.port)/"))
    server.close
    res

test "Content-Length is a number, not code":
    assert posted("Content-Length: 2", "ab") == "body: \"ab\""
    assert posted("content-length:  2 \t", "abc") == "body: \"ab\""
    assert posted("Content-Length: 2\r\ncontent-length: 2", "ab") == "body: \"ab\""
    ["(throw \"run\")", "1 + 1", "-1", "+2", "0x2", "2.0", "", "9".times(30), "2\0", "2\u{b}",
        "2\r\nContent-Length: 1", "2\r\ncontent-LENGTH: 1"].each: length ->
        res = posted("Content-Length: $length", "ab")
        assert res.startsWith("error: not a Content-Length"), length, res

test "a body that ends too early throws":
    early = "error: the connection ended in the middle of the body"
    assert posted("Content-Length: 100", "ab") == early
    assert posted("Content-Length: 100", "") == early
    ["", "5", "5\r\n", "5\r\nhel", "5\r\nhello", "5\r\nhello\r\n", "5\r\nhello\r\n0\r\n"].each: body ->
        res = posted("Transfer-Encoding: chunked", body)
        assert res == early, body, res
    assert answered("HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 9\r\n\r\nab") == early

test "a chunked body":
    chunked = body -> posted("Transfer-Encoding: Chunked", body)
    assert chunked("5;name=x\r\nhello\r\nA \r\n, chunked!\r\n0\r\nX-Trailer: 1\r\n\r\n") == "body: \"hello, chunked!\""
    assert chunked("0\r\n\r\n") == "body: \"\""
    assert chunked("zz\r\nhello\r\n0\r\n\r\n").startsWith("error: not the size of a chunk")
    assert chunked("\r\nhello\r\n0\r\n\r\n").startsWith("error: not the size of a chunk")
    assert chunked("3\r\nhello\r\n0\r\n\r\n").startsWith("error: a chunk is longer")
    assert chunked("3b9aca01\r\nhello") == "error: the body is too large"
    assert chunked("3b9ac9ff\r\nhello") == "error: the connection ended in the middle of the body"

test "a body read bit by bit ends once":
    handler = req ->
        body = req.body(stream=true)
        req.write("$([body.read(4), body.readString(2), body.readByte, body.read(100), body.read(1), body.readString(1)])")
    good = "[Bytes(\"hell\"), \"o \", 119, Bytes(\"orld\"), null, null]"
    chunked = rawly(handler, "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nhel\r\n8\r\nlo world\r\n0\r\n\r\n3\r\nabc\r\n")
    assert chunked.endsWith(good), chunked
    sized = rawly(handler, "POST / HTTP/1.1\r\nContent-Length: 11\r\n\r\nhello worldabc")
    assert sized.endsWith(good), sized

test "a request without a length has no body, and a body can be asked for twice":
    assert posted("X: 1", "") == "body: \"\""
    twice = rawly((req -> req.write("$(req.body) $(req.body)")), "POST / HTTP/1.0\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\nab")
    assert twice.endsWith("\r\n\r\nab ab"), twice

test "a form":
    res = rawly((req -> req.write("$(req.body)")),
        "POST / HTTP/1.0\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 15\r\n\r\na=b%20c&d&e=1=2")
    assert res.endsWith("[a=\"b c\", d=\"\", e=\"1=2\"]"), res

test "a client that waits for 100-continue gets it":
    res = serving((req -> req.write(req.body)), (url ->
        conn = io.Socket.open("localhost", Number(url.split(":")[-1]))
        conn.write("POST / HTTP/1.1\r\nContent-Type: text/plain\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\n")
        first = conn.readString(conn.find("\r\n\r\n") + 3)
        conn.write("ab")
        [first, conn.readString]))
    assert res[1] == "HTTP/1.1 100 Continue\r\n\r\n" and res[2].endsWith("\r\n\r\nab"), res

test "the answer to HEAD has no body":
    res = rawly((req -> if req.method == "HEAD": req.write("hello")), "HEAD / HTTP/1.0\r\n\r\n")
    assert res.endsWith("\r\n\r\n"), res
    assert answered("HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\n", "HEAD") == null
    assert answered("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\n") == null

test "a header cannot start another one":
    bad = fn -> rawly((req -> (catch: e -> req.write(e.msg); return null
                               fn(req))), "GET / HTTP/1.0\r\n\r\n")
    [(r -> r.setHeader("X", "a\r\nY: b")), (r -> r.setHeader("X\nY", "a")), (r -> r.setContentType("a\rb"))].each: fn ->
        res = bad(fn)
        assert res.find("a header cannot have a new line") and not res.find("\nY: b"), res
    # a field set directly is looked at when it is sent, and what the handler said does not reach the error
    res = rawly((req -> req.setHeader("Content-Encoding", "gzip"); req.contentType = "a\r\nY: b"), "GET / HTTP/1.0\r\n\r\n")
    assert res.startsWith("HTTP/1.0 500") and not res.find("Y: b") and not res.find("gzip"), res
    res = rawly((req -> req.status = "200 OK\r\nY: b"), "GET / HTTP/1.0\r\n\r\n")
    assert res.startsWith("HTTP/1.0 500") and not res.find("Y: b"), res
    assert try(http.send("GET", "http://localhost:1/", contentType="a\r\nb"), "threw") == "threw"

errorOf = fn ->
    catch: e -> return e.msg
    fn()

# block(stream) of the body of this answer; what more the server does with the connection is in more
streamed = answer, block, more(=null) ->
    server = io.Socket.listen(null)
    bg = !(
        catch: e -> return "threw"
        conn = server.accept
        conn.find("\r\n\r\n")
        conn.write(answer)
        if more: more(conn)
        conn.close
        "ended"
    )
    body, _ = http.send("GET", "http://localhost:$(server.port)/", stream=true)
    res = block(body)
    server.close
    [res, bg.value]

test "closing a stream does not wait for the end":
    first = body ->
        start = body.read(5)
        body.close
        [start, body.read(5)]
    endless = headers, piece ->
        more = conn ->
            loop:
                conn.write(piece)
                Task.sleep(0.005)
        streamed("HTTP/1.1 200 OK\r\n$headers\r\n\r\n", first, more)
    assert endless("Transfer-Encoding: chunked", "5\r\nhello\r\n") == [[Bytes("hello"), null], "threw"]
    assert endless("Content-Length: 999999999", "hello") == [[Bytes("hello"), null], "threw"]

test "a stream does not break a character":
    letters = body -> 1.to(5).map(n -> body.readString(1))
    good = ["a", "€", "é", "�", null]
    text = Bytes("a€é", 0xE2)
    assert streamed(Bytes("HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\n", text), letters)[1] == good
    chunks = text.toList.map(b -> Bytes("1\r\n", b, "\r\n"))
    assert streamed(Bytes("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n", chunks, "0\r\n\r\n"), letters)[1] == good

test "a compressed body as a stream":
    data = zlib.deflate(Bytes("hello world"), 6, true)
    res = streamed(Bytes("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: $(data.size)\r\n\r\n", data), (body ->
        parts = [body.read(5), body.readString(100), body.read(1), body.readString(1)]
        body.close
        parts))
    assert res[1] == [Bytes("hello"), " world", null, null], res

test "a compressed body has a limit":
    many = Bytes("a".times(1000))
    [true, false].each: gzip ->
        data = zlib.deflate(many, 6, gzip)
        assert _http_inflate(data, gzip, 1000) == many
        res = errorOf(-> _http_inflate(data, gzip, 999))
        assert res == "the body is too large", res

test "the client closes its connection when it has the answer":
    server = io.Socket.listen(null)
    ["Content-Length: 2\r\n\r\nhi", "Content-Length: nope\r\n\r\nhi"].each: answer ->
        bg = !(
            conn = server.accept
            conn.find("\r\n\r\n")
            conn.write("HTTP/1.1 200 OK\r\n$answer")
            conn.read
            conn.close
            "closed"
        )
        # held, so it is not the last reference that closes it
        res = try(http.send("GET", "http://localhost:$(server.port)/"), "threw")
        assert bg.value == "closed", res
    server.close

test "a body that is wrong throws the same error again":
    twice = req ->
        errors = [1, 2].map(n -> errorOf(-> req.body))
        req.write("$(errors[1] == errors[2]) $(errors[1])")
    res = serving(twice, (url ->
        conn = io.Socket.open("localhost", Number(url.split(":")[-1]))
        conn.write("POST / HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: 3\r\n\r\n{a}")
        conn.readString))
    assert res.find("true parse error"), res

# a frame as a client sends it, masked
frame = first, payload(="") ->
    data = Bytes(payload)
    mask = [1, 2, 3, 4]
    size = { data.size < 126 }: [128 + data.size]
           {                 }: [254, data.size >> 8, data.size & 0xFF]
    Bytes(first, size, mask, data.map(b, n -> b ^ mask[1 + (n - 1) % 4]))

# block(connection) of a client that has upgraded, to a server where handler gets the WebSocket
socketing = handler, block ->
    serving((req -> handler(req.upgrade(s, r -> http.WebSocket(s, r, maxSize=1000)))), (url ->
        conn = io.Socket.open("localhost", Number(url.split(":")[-1]))
        conn.write("GET / HTTP/1.1\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")
        conn.readString(conn.find("\r\n\r\n") + 3)
        block(conn)))

# all that a server that sends each message back answers to these frames
echoed = frames ->
    echo = ws ->
        loop:
            message = ws.read
            if message == null: return null
            ws.write(message)
    socketing(echo, (conn ->
        conn.write(frames)
        conn.writeclose
        conn.read))

CLOSED = Bytes(0x88, 2, 3, 232)
bye = frame(0x88, Bytes(3, 232, "bye"))

test "WebSocket messages, whole and in parts":
    assert echoed([frame(0x81, "h€"), bye]) == Bytes(0x81, 4, "h€", CLOSED)
    assert echoed([frame(0x81), bye]) == Bytes(0x81, 0, CLOSED)
    assert echoed([frame(0x82, Bytes(0, 255)), bye]) == Bytes(0x82, 2, 0, 255, CLOSED)
    long = "x".times(300)
    assert echoed([frame(0x81, long), bye]) == Bytes(0x81, 126, 1, 44, long, CLOSED)
    # a character over two frames, and a ping in between
    assert echoed([frame(0x01, Bytes(0xE2)), frame(0x89, "hi"), frame(0x00, Bytes(0x82)), frame(0x80, Bytes(0xAC)), bye]) ==
        Bytes(0x8A, 2, "hi", 0x81, 3, "€", CLOSED)

test "WebSocket ping, pong and close":
    assert echoed([frame(0x89, "a"), frame(0x8A, "b"), frame(0x88)]) == Bytes(0x8A, 1, "a", 0x88, 0)
    assert echoed([bye, frame(0x81, "late")]) == CLOSED

test "WebSocket.read gives null when the client is gone":
    assert echoed([]) == Bytes()
    assert echoed([frame(0x81, "hello")[:-3]]) == Bytes()

test "WebSocket frames that are wrong end the connection":
    [frame(0x80, "a"), Bytes(frame(0x01, "a"), frame(0x81, "b")), frame(0x83), frame(0xC1), frame(0x09), frame(0x89, "a".times(200))].each: wrong ->
        assert echoed([wrong]) == Bytes(0x88, 2, 1002 >> 8, 1002 & 0xFF), wrong
    tooLarge = Bytes(0x88, 2, 1009 >> 8, 1009 & 0xFF)
    assert echoed([frame(0x81, "a".times(1001))]) == tooLarge
    assert echoed([frame(0x01, "a".times(600)), frame(0x80, "a".times(600))]) == tooLarge
    assert echoed([Bytes(0x81, 0xFF, 255, 255, 255, 255, 255, 255, 255, 255, 1, 2, 3, 4)]) == tooLarge

test "a WebSocket can write while it waits for a message":
    res = socketing((ws ->
        message = !ws.read
        Task.sleep(0.02)
        ws.write("push")
        ws.write("got $(message.value)")), (conn ->
            pushed = conn.read(6)
            conn.write(frame(0x81, "hi"))
            [pushed, conn.read(8)]))
    assert res == [Bytes(0x81, 4, "push"), Bytes(0x81, 6, "got hi")], res

test "WebSocket.close":
    seen = List.mutable
    socketing((ws ->
        ws.close
        ws.close
        seen.add(try(ws.write("more"), "threw"))
        seen.add([ws.read, ws.read])), (conn ->
            assert conn.read(4) == CLOSED
            conn.write(frame(0x81, "last"), bye)
            assert conn.read == Bytes()))
    assert seen.toList == ["threw", ["last", null]], seen

test "WebSocket.close does not wait for ever":
    # one client never answers, the other does not even read, with a write waiting for it
    run = work -> socketing((ws -> work(ws)), (conn -> Task.sleep(2.6); conn.close))
    seen = List.mutable
    silent = ws -> ws.close; seen.add(ws.read)
    deaf = ws ->
        writer = !(
            catch: e -> return "threw"
            loop: ws.write("x".times(100_000))
        )
        Task.sleep(0.1)
        ws.close
        seen.add(writer.value)
    start = time()
    Task.waitAll(!run(silent), !run(deaf))
    assert seen.size == 2 and seen.toSet == [|null, "threw"|], seen
    assert time() - start < 5

test "repeated 1xx responses do not stall http.send forever":
    server = io.Socket.listen(null, host="127.0.0.1")
    bg = !(
        conn = server.accept
        conn.find("\r\n\r\n")
        50.times: try(conn.write("HTTP/1.1 100 Continue\r\n\r\n"), null)
        try(conn.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"), null)
        conn.close
    )
    res = try(http.get("http://127.0.0.1:$(server.port)/"), "rejected")
    server.close
    bg.abort
    assert res == "rejected", "http.get accepted 50 consecutive 100 Continue responses: $res"

test "response without Content-Length or Transfer-Encoding respects maxBody":
    server = io.Socket.listen(null, host="127.0.0.1")
    bg = !(
        conn = server.accept
        conn.find("\r\n\r\n")
        conn.write("HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n\r\n")
        try(conn.write("x".times(4096)), null)
        conn.close
    )
    res = try(http.send("GET", "http://127.0.0.1:$(server.port)/", maxBody=1024), "too-large")
    server.close
    try(bg.value, null)
    assert res == "too-large", "unbounded response bypassed maxBody"

test "a server closes a slowloris client that never finishes its headers":
    server = http.Server.new(null, host="127.0.0.1", headTimeout=0.2)
    bg = !server.serve(req -> req.write(req.method))
    conn = io.Socket.open("127.0.0.1", server.port)
    conn.write("GET / HTTP/1.0\r\nHost: slow\r\n")
    start = time()
    reader = !try(conn.read, null)
    Task.sleep(0.6)
    done = reader.isDone
    conn.close
    server.close
    bg.abort
    assert done and time() - start < 1.5, "slowloris client was not timed out by server"

test "conflicting or duplicate Transfer-Encoding headers are rejected":
    ["Transfer-Encoding: chunked\r\nTransfer-Encoding: identity",
     "Transfer-Encoding: chunked\r\ntransfer-encoding: identity",
     "Transfer-Encoding: chunked\r\nContent-Length: 5"].each: hdrs ->
        res = posted(hdrs, "5\r\nhello\r\n0\r\n\r\n")
        assert res.startsWith("error:"), "accepted ambiguous headers ($hdrs): $res"

test "bare LF or CR inside headers does not split headers":
    ["GET / HTTP/1.1\r\nHost: a\nContent-Length: 5\r\n\r\n",
     "GET / HTTP/1.1\r\nHost: a\rContent-Length: 5\r\n\r\n"].each: req ->
        res = try(httpparser.request(req), "rejected")
        assert res == "rejected", "httpparser accepted bare CR/LF smuggling: $(repr(res))"

test "whitespace in header names is rejected":
    ["GET / HTTP/1.1\r\nContent-Length : 5\r\n\r\n",
     "GET / HTTP/1.1\r\nBad Header: 1\r\n\r\n"].each: req ->
        res = try(httpparser.request(req), "rejected")
        assert res == "rejected", "httpparser accepted whitespace in header name: $(repr(res))"

test "method with spaces and header name with colon are rejected":
    assert try(http.send("GET /evil", "http://127.0.0.1:1/"), "threw") == "threw"
    res = rawly((req -> req.setHeader("X:Injected", "1")), "GET / HTTP/1.0\r\n\r\n")
    assert res.startsWith("HTTP/1.0 500") and not res.find("Injected"), res

test "httpparser parses a 30KB request line quickly":
    req = "GET /" + "a".times(30_000) + " HTTP/1.1\r\nHost: example.com\r\nX-Long-" + "b".times(4000) + ": val\r\n\r\n"
    start = time()
    parsed = httpparser.request(req)
    took = time() - start
    assert parsed.url.path.size == 30_001
    assert took < 0.05, "httpparser took $(took)s for 34KB request (expected < 0.05s)"

test "WebSocket rejects unmasked client frames":
    protoErr = Bytes(0x88, 2, 1002 >> 8, 1002 & 0xFF)
    # unmasked client text frame (RFC 6455 §5.1 requires masking from client)
    assert echoed([Bytes(0x81, 2, "hi")]) == protoErr

test "WebSocket rejects excessive empty continuation frames":
    protoErr = Bytes(0x88, 2, 1002 >> 8, 1002 & 0xFF)
    # excessive 0-byte continuation frames (CPU spin DoS)
    spam = List.mutable(frame(0x01, ""))
    1500.times: spam.add(frame(0x00, ""))
    spam.add(frame(0x80, "x"))
    assert echoed(spam.toList) == protoErr

test "closing a WebSocket lets a message that is being sent go out":
    big = "0123456789".times(1_000_000)
    sent = Queue.new
    handler = ws ->
        writing = !try((ws.write(big); true), false)
        Task.sleep(0.05)
        ws.close
        sent.add(writing.value)
    socketing(handler, (conn ->
        var got = 0
        loop:
            part = conn.read(1_000_000)
            if not part: break
            got += part.size
            # longer than LINGER in all
            Task.sleep(0.25)
        assert got > big.size
        assert sent.get))
