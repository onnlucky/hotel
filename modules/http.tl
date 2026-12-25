#. module: get pages from a web server, or be one

# hotel http library; this is a bit of a toy library

MAX_HEADERS = 50 * 1024 + 1

SizedStream = stream, size ->
    var $toread = size
    {
        read = len ->
            if $toread == 0: return null
            if not len: return stream.read($toread)
            len = min($toread, len)
            $toread -= len
            return stream.read(len)
        readString = len ->
            if $toread == 0: return null
            if not len: return stream.readString($toread)
            len = min($toread, len)
            $toread -= len
            return stream.readString(len)
        readByte = -> this.read(1)[1]
        close = ->
            this.read
            return null
    }

readchunklen = stream, len ->
    b = stream.readByte
    if not isNumber(b): return null
    c = b.toChar.lower
    if c == "\r": assert stream.read(1) == Bytes("\n"); return len
    digit = "0123456789abcdef".find(c)
    if digit: return readchunklen(stream, len * 16 + digit - 1)

readchunk = stream, into ->
    len = readchunklen(stream, 0)
    if len == 0: return null
    res = into.write(stream.read(len))
    assert stream.read(2) == Bytes("\r\n")
    return res

readsomechunks = stream, into, min ->
    while not min or into.size < min:
        res = readchunk stream, into
        if not res: return

ChuckedStream = stream ->
    buf = Buffer.new
    {
        read = len(=null) ->
            readsomechunks(stream, buf, len)
            buf.read(len)
        readString = len(=null) ->
            readsomechunks(stream, buf, len)
            buf.readString(len)
        readByte = -> this.read(1)[1]
        close = -> stream.close
    }

InflateStream = stream, gzip ->
    {
        read = ->
            zlib.inflate(stream.read, gzip)
        readString = ->
            String(this.read)
    }

getHeader = headers, name ->
    v = headers[name]
    if v != undefined: return v
    low = name.lower
    v = headers[low]
    if v != undefined: return v
    headers.each: k, val -> if k.lower == low: return val
    null

# TODO read text encoding and not assume utf8
# TODO allow more control over decoding of type
bodyFromConnection = conn, headers, stream, expect ->
    length = getHeader(headers, "Content-Length")
    transfer = getHeader(headers, "Transfer-Encoding")
    encoding = getHeader(headers, "Content-Encoding")
    type = getHeader(headers, "Content-Type")
    body = { length                }: SizedStream(conn, length.eval)
           { transfer == "chunked" }: ChuckedStream(conn)
           { transfer              }: assert false, "unknown transfer encoding", transfer
           { not expect            }: Buffer.new
           {                       }: conn
    body = { encoding == "gzip"    }: InflateStream(body, true)
           { encoding == "deflate" }: InflateStream(body)
           { encoding              }: assert false, "unknown encoding", encoding
           {                       }: body

    if stream: return body
    if type:
        { type.startsWith("application/x-www-form-urlencoded") }: return httpparser.formdata(body.readString)
        { type.startsWith("application/json") }: return json.parse(body.readString)
        { type.startsWith("application/") and type.find("+json") }: return json.parse(body.readString)
        { type.startsWith("text/json") }: return json.parse(body.readString)
        { type.startsWith("text/") and type.find("+json") }: return json.parse(body.readString)
        { type.startsWith("text/") }: return body.readString
        { type.startsWith("application/javascript") }: return body.readString
        { type.startsWith("application/ecmascript") }: return body.readString
        { type.startsWith("application/") and type.find("xml") }: return body.readString
        { }: null
    body.read

WS_MAGIC = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
websocket_hash = key -> digest = _base64encode(openssl.sha1(key + WS_MAGIC))

# TODO make more like a stream
# TODO implement opcodes, sending with masks, sending long messages, ...
#. object WebSocket: a connection that stays open, to send messages both ways; from `request.upgrade(http.WebSocket)`
#. WebSocket.read: wait for the next message, a string
#. WebSocket.write(text): send a message
mutable class WebSocket(socket, local req):
    local key = getHeader(req.headers, "Sec-WebSocket-Key")
    if not key: Error("no Sec-WebSocket-Key header found; cannot upgrade").throw
    local hash = websocket_hash(key)

    socket.write(
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        "Sec-WebSocket-Accept: $hash\r\n"
        "\r\n"
    )

    read = ->
        opcode = socket.read(1)[1]
        masklen = socket.read(1)[1]
        len = masklen & 0b0111_1111
        # a longer length follows in 2 or 8 bytes, highest first
        length = { len == 127 }: socket.read(8).reduce(0): n, b -> n * 256 + b
                 { len == 126 }: socket.read(2).reduce(0): n, b -> n * 256 + b
                 {            }: len
        mask =   { (masklen & 0b1000_0000) == 0 }: null
                 {                              }: socket.read(4)

        encoded = socket.read(length)
        #log.info("websocket<<", length, repr(mask), encoded.size)
        decoded = { mask }: String(Bytes(encoded.map(b, n -> b ^ mask[1 + (n - 1) % 4])))
                  {      }: String(encoded)
        assert decoded
        return decoded

    # a text frame; its length in 1, 3 or 9 bytes
    write = msg ->
        bytes = msg.bytes
        n = bytes.size
        { n < 126     }: socket.write(129, n, bytes)
        { n < 1 << 16 }: socket.write(129, 126, n >> 8, n & 0xFF, bytes)
        {             }: socket.write(129, 127, [56, 48, 40, 32, 24, 16, 8, 0].map(s -> n >> s & 0xFF), bytes)

# end a connection the server answered on. Closing it while something of the request is still unread
# (the handler need not look at it) resets it, and the client can lose the answer. So say that the
# answer is complete, read what is left until the client closes its side, and only then close; a client
# that does not is given LINGER seconds
LINGER = 2
finish = conn -> io.effect(["finish", conn.id], ->
    late = !(Task.sleep(LINGER); conn.close)
    try((
        conn.writeclose
        rest = Buffer.new
        while conn.readInto(rest) > 0: rest.clear
    ), null)
    late.abort
    conn.close
    null
)

HttpConnection = conn ->
    _Mutable_new {
        port = -> conn.port
        ip = -> conn.ip
        local_port = -> conn.local_port
        local_ip = -> conn.local_ip

        _req = null,
        _in = Buffer.new
        _length = 0

        _didhead = false,
        _didend = false
        _body = Buffer.new

        status = 200
        contentType = "text/plain"
        _headers = []
        setContentType = type ->
            if this._didhead: throw "Already send headers"
            this.contentType = type
        # another header to send, `conn.setHeader("Cache-Control", "no-store")`
        setHeader = name, value ->
            if this._didhead: throw "Already send headers"
            this._headers = this._headers + [[name, value]]

        req = ->
            if this._req: return this._req

            # TODO now we can just parse without "finding" first ...
            at = conn.find("\r\n\r\n", 0, MAX_HEADERS)
            if not at:
                if conn.size >= MAX_HEADERS: Error("Headers too long").throw
                Error("No headers received").throw
            headers = conn.readString(at + 4 - 1)
            this._req = httpparser.request(headers)

        method = -> this.req.method
        url = -> this.req.url
        headers = -> this.req.headers
        body = -> bodyFromConnection(conn, this.req.headers, args.get("stream", null), this.method == "POST")

        upgrade = to ->
            if this._didhead: Error("Already send headers").throw
            this._didhead = true
            this._didend = true
            to(conn, this.req)

        error = ->
            this.status = 500
            this._didend = true
            this._body.clear
            # too late to say so when part of an answer went out
            if not this._didhead:
                this._body.write("500 internal error")
                this.flush(true)
            finish(conn)

        end = ->
            this._didend = true
            this.flush(true)
            # TODO don't always close
            finish(conn)

        write = ->
            if this._didend: Error("Already ended response").throw
            { this._didhead }: conn.write(args)
            {               }: this._body.write(args)

        # send what was written so far; what is written after it goes out at once
        flush = ending(=false) ->
            if not this._didhead: this._sendheaders(ending)
            conn.write(this._body)
            conn.flush

        _sendheaders = ending ->
            this._didhead = true
            conn.buffer
            conn.write("HTTP/1.0 $(this.status) Ok\r\n")
            if this.contentType: conn.write("Content-Type: $(this.contentType)\r\n")
            this._headers.each: h -> conn.write("$(h[1]): $(h[2])\r\n")
            if ending: conn.write("Content-Length: $(this._body.size)\r\n")
            conn.write("\r\n")
    }

#. object Server: a web server, made with `http.listen(port)`
#. Server.serve(fn): call function or block `fn(request)` for each request, in a task of its own; does not return
#. the request has `method`, `url.path`, `headers` and `body`; answer with `write`, `status` and `setHeader`
#. the answer goes out when the function ends; `flush` sends what is written so far, for one that comes in parts
#. Server.close: stop listening
Server = {
    new = port(=null) -> { sock = io.Socket.listen(port, host=args.get("host", "::")), class = this.class }
    class = {
        port = -> this.sock.port
        ip = -> this.sock.ip
        close = -> this.sock.close
        serve = (fn ->
            block = args["block"] or fn; if not block: throw "expect a block"
            loop:
                client = (catch: e ->
                              # goes on once others are done with theirs
                              if not "$e".find("Too many open files"): throw e
                              log.error(e)
                              Task.sleep(0.1)
                              return false
                          this.sock.accept)
                if client == false: continue
                if not client: return
                conn = HttpConnection(client)
                !(
                    catch: e -> log.error(e); conn.error
                    block(conn); conn.end
                )
                Task.yield
        )
    }
}

openstream = url ->
    if url.type == "https":
        return ssl.Stream.new(io.Socket.open(url.host, url.port or 443), url.host)
    return io.Socket.open(url.host, url.port or 80)

#. send(method, url, body, userAgent, contentType, accept, stream=false): send a request to a web server
#. returns the body and the response, as two results; json is parsed, text a string, and anything else `Bytes`
#. [userAgent] [contentType] [accept] headers to send
#. [stream] true to get the body as a stream, to read it bit by bit
send = method, url, body(=null) ->
    opts = [userAgent=args.get("userAgent", null), contentType=args.get("contentType", null), accept=args.get("accept", null), stream=args.get("stream", null)]
    res = io.effect(["http", method, url, body, opts.values], ->
        b, r = _send(method, url, body, userAgent=opts["userAgent"], contentType=opts["contentType"], accept=opts["accept"], stream=opts["stream"])
        [b, r]
    )
    return res[1], res[2]

# TODO take back the stream after body is done ...
_send = method, url, body ->
    url = httpparser.url(url)
    conn = openstream(url)
    conn.buffer
    conn.write(method + " " + url.request + " HTTP/1.0\r\n")
    conn.write("Host: " + url.host + "\r\n")
    if args["userAgent"]: conn.write("User-Agent: $(args["userAgent"])\r\n")
    if args["userAgent"] == null: conn.write("User-Agent: Mozilla/5.0\r\n")
    if args["contentType"]: conn.write("Content-Type: $(args["contentType"])\r\n")
    if args["accept"]: conn.write("Accept: $(args["accept"])\r\n")
    body = { not body       }: body
           { isBuffer(body) }: body
           {                }: Buffer.new(body)
    if body: conn.write("Content-Length: $(body.size)\r\n")
    conn.write("\r\n")
    conn.write(body)
    conn.flush

    # TODO now we can just parse without "finding" first ...
    at = conn.find("\r\n\r\n", 0, MAX_HEADERS)
    if not at:
        if conn.size >= MAX_HEADERS: Error("Headers too long").throw
        Error("No headers received").throw
    header = conn.readString(at + 4 - 1)
    res = httpparser.response(header)
    body = bodyFromConnection(conn, res.headers, args.get("stream", null), method != "HEAD")
    return body, res

#. get(url): get a page; returns the body and the response, as two results, see `send`
#. > body, response = http.get("https://example.com"); print response.status
get = url ->
    send("GET", url)

#. post(url, body): send data to a web server; returns the body and the response, as two results, see `send`
post = url, data ->
    send("POST", url, data)

#. listen(port): a web server on this port, or on a free one without `port`; see `Server`
#. > http.listen(8080).serve: request -> request.write("hello")
listen = port(=null) -> Server.new(port)
{{ Server, WebSocket, listen, get, post, send }}

