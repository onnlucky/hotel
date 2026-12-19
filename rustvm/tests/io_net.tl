# Networking (TCP, HTTP, gzip, WebSocket, UDP, Unix sockets), zlib, PNG file output, and OS helpers

test "TCP listen, connect, socket addresses and half-close":
    server = io.Socket.listen(0)
    port = server.port
    assert port > 0
    assert isString(server.ip)

    bg = !(
        client = server.accept
        assert client.file.port == port
        assert client.file.peer_port > 0
        assert isString(client.file.peer_ip)
        msg = client.readString
        client.write("echo:" + msg)
        client.close
    )

    c = io.Socket.open("127.0.0.1", port)
    assert c.file.peer_port == port
    assert c.file.port > 0
    c.write("hello half-close")
    c.writeclose
    reply = c.readString
    c.close
    bg.value
    server.close
    assert reply == "echo:hello half-close"

test "TCP connect to refused port throws a proper Error with stack":
    server = io.Socket.listen(0)
    port = server.port
    server.close
    err = (
        catch: e -> return e
        c = io.Socket.open("127.0.0.1", port)
        c.write("hi")
        c.readString
        null
    )
    assert err != null
    assert isString("$err") and "$err".size > 0

test "HTTP server GET, POST, gzip response and WebSocket upgrade":
    server = http.Server.new()
    port = server.port
    bg = !(
        server.serve: conn ->
            p = conn.url.path
            { p == "/gzip" }:
                conn.setHeader("Content-Encoding", "gzip")
                conn.write(zlib.deflate(Bytes("compressed hello world!"), 6, true))
            { p == "/ws" }:
                ws = conn.upgrade(http.WebSocket)
                msg = ws.read
                ws.write("ws:" + msg)
            { conn.method == "POST" }:
                conn.write("POST:" + String(conn.body))
            { }:
                conn.write("GET:" + p)
    )
    catch: e -> server.close; throw(e)

    assert http.get("http://localhost:$port/plain") == "GET:/plain"
    assert http.post("http://localhost:$port/plain", "payload") == "POST:payload"
    assert http.get("http://localhost:$port/gzip") == "compressed hello world!"

    # raw WebSocket client handshake + masked text frame
    s = io.Socket.open("127.0.0.1", port)
    key = "dGhlIHNhbXBsZSBub25jZQ=="
    s.write(
        "GET /ws HTTP/1.1\r\n"
        "Host: localhost:$port\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        "Sec-WebSocket-Key: $key\r\n"
        "Sec-WebSocket-Version: 13\r\n\r\n"
    )
    head_len = s.find("\r\n\r\n")
    head = s.readString(head_len + 3)
    assert head.startsWith("HTTP/1.1 101 ")
    assert head.find("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
    # send masked "hi" frame (mask = 0x11, 0x22, 0x33, 0x44)
    s.write(129, 128 + 2, 0x11, 0x22, 0x33, 0x44, 0x68 ^ 0x11, 0x69 ^ 0x22)
    op = s.read(1)[1]
    flen = s.read(1)[1]
    assert op == 129 and flen == 5
    assert String(s.read(5)) == "ws:hi"
    s.close

    server.close
    bg.value

test "UDP send and receive with IP and port":
    server = io.Socket.udp(0)
    port = server.port
    assert port > 0
    bg = !(
        data, ip, fromPort = server.receive
        assert data.readString == "ping!"
        assert isString(ip) and fromPort > 0
        "ok"
    )
    sender = io.Socket.udp()
    n = sender.send("localhost", port, Buffer.new("ping!"))
    assert n == 5
    assert bg.value == "ok"
    sender.file.close
    server.file.close

test "zlib deflate and inflate (zlib and gzip)":
    raw = Bytes("the quick brown fox jumps over the lazy dog ".times(20))
    z = zlib.deflate(raw, 9)
    assert z.size < raw.size
    assert zlib.inflate(z) == raw
    g = zlib.deflate(raw, 6, true)
    assert g.size < raw.size
    assert zlib.inflate(g, true) == raw
    assert try(zlib.inflate(Bytes("not valid zlib")), "bad") == "bad"

test "Image.writePNG writes a valid PNG file":
    img = Image.new(4, 3)
    img.set(0, 0, "red")
    img.set(3, 2, "blue")
    path = "/tmp/tl-png-test-$(_unique()).png"
    img.writePNG(path)
    data = io.File(path).read
    io.Path(path).unlink
    assert data.size > 20
    assert data[1:8] == Bytes(137, 80, 78, 71, 13, 10, 26, 10)

test "TTY non-tty queries and OS helpers":
    path = "/tmp/tl-tty-test-$(_unique()).txt"
    io.File(path).write("x")
    f = io.File(path).open(readonly=true)
    assert not _tty_is(f.file)
    assert _tty_size(f.file) == false
    f.close
    io.Path(path).unlink
    assert isString(_io_gethostname())
    u = _io_getrusage()
    assert u.pid > 0 and u.gcs >= 0

test "html.parse and dom selectors work via _xml_parse":
    doc = html.parse("<html><body><div class=\"main\"><p>Hello <b>Hotel</b></p><p>Second</p></div></body></html>")
    assert doc.find("p").text.trim == "Hello Hotel"
    assert doc.findAll("p").size == 2
    assert doc.findAll("p")[2].text.trim == "Second"

