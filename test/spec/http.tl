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
