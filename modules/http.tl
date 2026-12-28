#. module: get pages from a web server, or be one

# hotel http library; this is a bit of a toy library

MAX_HEADERS = 50 * 1024 + 1

# the most bytes of a body that are read into memory at once
MAX_BODY = 1_000_000_000
PIECE = 1024 * 1024
DEFAULT_HEAD_TIMEOUT = 30 # seconds to receive request headers
DEFAULT_WRITE_TIMEOUT = 10 # seconds a client may take nothing of an answer
MAX_INFO_RESPONSES = 8
MAX_WS_FRAMES = 1024
TOKEN_RE = Regex("^[!#$%&'*+.^_`|~0-9a-zA-Z-]+$")

# the headers of a request or response, as text
readHead = conn, timeout(=null) ->
    timer = { timeout and timeout > 0 }: !(Task.sleep(timeout); conn.abort)
            {                         }: null
    catch: e ->
        if timer: timer.abort
        throw e
    at = conn.find("\r\n\r\n", 0, MAX_HEADERS)
    if timer: timer.abort
    if not at:
        if conn.size >= MAX_HEADERS: Error("Headers too long").throw
        Error("No headers received").throw
    conn.readString(at + 4 - 1)

# text of us to put in a header, where a new line would start another header
headerText = v ->
    text = toString(v)
    if text.find("\r") or text.find("\n"): Error("a header cannot have a new line in it: $(repr(text))").throw
    text

headerName = v ->
    text = headerText(v)
    if not TOKEN_RE.match(text): Error("invalid header name: $(repr(text))").throw
    text

methodText = v ->
    text = headerText(v)
    if not TOKEN_RE.match(text): Error("invalid HTTP method: $(repr(text))").throw
    text

endedEarly = -> Error("the connection ended in the middle of the body").throw

# the body of a request or response. `more(want, into)` of the classes below adds at most `want` bytes to the
# buffer `into`, or without `want` as many as it likes, and returns null when there are no more. They are
# classes, as a function that can see its own name is a cycle, which keeps the connection open for longer.
# Closing it closes `conn`, unless that has to stay for the answer of a server
mutable class BodyStream(conn, keep, limit(=MAX_BODY)):
    buf = Buffer.new
    var closed = false
    fill = len ->
        if closed: return null
        while not len or buf.size < len:
            if this.more(len and len - buf.size, buf) == null: return
            if buf.size > limit: Error("the body is too large").throw
        null
    # len bytes, less at the end, then null; without len all that is left
    read = len(=null) ->
        fill(len)
        if len and buf.size == 0: return null
        buf.read(len)
    readString = len(=null) ->
        fill(len)
        if not len: return String(buf.read)
        if buf.size == 0: return null
        # the buffer keeps a character that is cut short: read the rest of it, if that comes
        var size = len
        loop:
            text = buf.readString(size)
            if text.size > 0: return text
            size += 1
            fill(size)
            if buf.size < size: return String(buf.read)
    readByte = ->
        fill(1)
        buf.readByte
    find = what, from(=null), upto(=null) ->
        if closed: return null
        loop:
            r = buf.find(what, from, upto)
            if r: return r
            if upto and buf.size >= upto: return null
            if this.more(null, buf) == null: return null
            if buf.size > limit: Error("the body is too large").throw
    close = ->
        closed = true
        buf.clear
        # that of a server has to stay; a client has nothing more to say, a task of it can still be writing
        if not keep: conn.abort
        null
    abort = -> this.close # a body of a body, see InflateBody

contentLength = text ->
    m = Regex("^[ \t]*([0-9]{1,18})[ \t]*$").match(text)
    if not m: Error("not a Content-Length: $(repr(text[:40]))").throw
    Number(m[1])

mutable class SizedBody(local conn, local keep, var left, local limit(=MAX_BODY)):
    extend BodyStream(conn, keep, limit)
    more = want, into ->
        if left == 0: return null
        if (want or left) > limit: Error("the body is too large: $left bytes").throw
        # in pieces, or there are two large buffers
        n = min(left, want or left, PIECE)
        got = into.write(conn.read(n))
        left -= got
        if got < n: endedEarly()
        got

mutable class CloseBody(local conn, local keep, local limit(=MAX_BODY)):
    extend BodyStream(conn, keep, limit)
    var total = 0
    more = want, into ->
        got = conn.readInto(into)
        if got == 0: return null
        total += got
        if total > limit: Error("the body is too large").throw
        got

# a line around the chunks, without its end. By the byte: it is short, and `find` copies all that is waiting
MAX_CHUNK_LINE = 8 * 1024
chunkLine = conn ->
    line = List.mutable
    loop:
        b = conn.readByte
        if b == 10:
            if line.size > 0 and line[-1] == 13: line.pop
            return line.toChar
        if b == null: endedEarly()
        if line.size > MAX_CHUNK_LINE: Error("not a chunk: its first line is too long").throw
        line.add(b)

CHUNK_SIZE = Regex("^([0-9a-fA-F]{1,15})[ \t]*(;.*)?$")
mutable class ChunkedBody(local conn, local keep, local limit(=MAX_BODY)):
    extend BodyStream(conn, keep, limit)
    var left = 0 # of the current chunk
    var total = 0
    var done = false
    more = want, into ->
        if done: return null
        if left == 0:
            line = chunkLine(conn)
            # after a ; come extensions, which nobody uses
            m = CHUNK_SIZE.match(line)
            if not m: Error("not the size of a chunk: $(repr(line[:40]))").throw
            left = Number("0x" + m[1])
            if left == 0:
                # headers can follow the last chunk, up to an empty line
                var trailers = 0
                loop:
                    line = chunkLine(conn)
                    if line == "": break
                    trailers += line.size
                    if trailers > MAX_HEADERS: Error("Headers too long").throw
                done = true
                return null
        if (want or left) > limit or total + left > limit: Error("the body is too large").throw
        n = min(left, want or left, PIECE)
        # with the new line after it, if this is all of the chunk
        size = { n == left }: n + 2
               {           }: n
        data = conn.read(size)
        if not data or data.size < size: endedEarly()
        if n == left and data[-2:] != Bytes("\r\n"): Error("a chunk is longer than it said").throw
        left -= n
        total += n
        into.write(data[:n])

mutable class InflateBody(stream, gzip, local limit(=MAX_BODY)):
    extend BodyStream(stream, false, limit)
    var done = false
    # all of it at once
    more = want, into ->
        if done: return null
        done = true
        data = stream.read
        if data and data.size > 0: into.write(_http_inflate(data, gzip, limit))
        0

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
# client: this is an answer, so without a length it goes on to the end, and closing it closes the connection
bodyFromConnection = conn, headers, stream, client, maxBody(=null) ->
    limit = maxBody or MAX_BODY
    length = getHeader(headers, "Content-Length")
    transfer = getHeader(headers, "Transfer-Encoding")
    encoding = getHeader(headers, "Content-Encoding")
    type = getHeader(headers, "Content-Type")
    if transfer != null and length != null:
        Error("cannot have both Transfer-Encoding and Content-Length").throw
    chunked = transfer and transfer.trim.lower == "chunked"
    size = { length and not transfer }: contentLength(length)
           {                         }: null
    body = { chunked       }: ChunkedBody(conn, not client, limit)
           { transfer      }: Error("unknown transfer encoding: $(repr(transfer[:40]))").throw
           { size != null  }: SizedBody(conn, not client, size, limit)
           { not client    }: SizedBody(conn, true, 0, limit)
           {               }: CloseBody(conn, false, limit)
    encoding = encoding and encoding.trim.lower
    body = { size == 0 or not encoding or encoding == "identity" }: body
           { encoding == "gzip"    }: InflateBody(body, true, limit)
           { encoding == "deflate" }: InflateBody(body, false, limit)
           {                       }: Error("unknown encoding: $(repr(encoding[:40]))").throw

    if stream: return body
    if size == 0: return null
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

# the opcodes of frames; of 8 and up are about the connection, and can come in the middle of a message
WS_CONTINUE = 0
WS_TEXT = 1
WS_BINARY = 2
WS_CLOSE = 8
WS_PING = 9
WS_PONG = 10

LINGER = 2 # seconds for the other side to end a connection too

# does work, and aborts the connection when who writes to it meanwhile waits for this many seconds while nothing goes
# out; 0 for no limit
limited = conn, seconds, work ->
    if not seconds or seconds <= 0: return work()
    watch = watching(conn, seconds, Task.current)
    catch: e -> watch.abort; throw e
    work()
    watch.abort
    null
# (a task that is aborted does not stop its watch)
watching = conn, seconds, owner -> !(
    while not owner.isDone:
        stalled = _writer_stalled(conn.file.writer)
        if stalled >= seconds: conn.abort; break
        Task.sleep(max(seconds - stalled, 0.01))
)

# closes the socket when saying goodbye takes too long. An object of its own, as a task that waits for the other
# side can hold the lock of the reader or the writer
mutable class Goodbye(socket):
    var timer = null
    var over = false
    start = ->
        if timer or over: return null
        conn = socket
        timer = !(Task.sleep(LINGER); conn.abort)
        null
    stop = ->
        over = true
        if timer: timer.abort
        null

# Reading and writing have a lock each, that of these two objects, so a task can write while another waits for a
# message. The reader writes too (pong), the writer never reads.
mutable class FrameWriter(socket):
    var closed = false
    # a frame that is a whole message; its length in 1, 3 or 9 bytes
    write = opcode, bytes ->
        if closed: Error("the WebSocket is closed").throw
        if opcode == WS_CLOSE: closed = true
        first = 128 | opcode
        n = bytes.size
        { n < 126     }: socket.write(first, n, bytes)
        { n < 1 << 16 }: socket.write(first, 126, n >> 8, n & 0xFF, bytes)
        {             }: socket.write(first, 127, [56, 48, 40, 32, 24, 16, 8, 0].map(s -> n >> s & 0xFF), bytes)
    close = code ->
        if not closed: this.write(WS_CLOSE, code)
        null

mutable class FrameReader(socket, writer, goodbye, maxSize):
    var done = false
    # n bytes, or null if the connection ended before
    take = n ->
        if n == 0: return Bytes()
        data = (catch: e ->
                    # the other side is gone without a goodbye, or Goodbye had enough of it
                    if not "$e".find("Connection reset") and not "$e".find("aborted"): throw e
                    null
                socket.read(n))
        if not data or data.size < n: done = true; goodbye.stop; return null
        data
    # nothing is read after this; the other side can be gone already
    end = code ->
        done = true
        limited(socket, LINGER, -> try(writer.close(code)))
        goodbye.stop
    fail = code, message ->
        end(Bytes(code >> 8, code & 0xFF))
        Error("WebSocket: $message").throw

    read = ->
        parts = Buffer.new
        var kind = null # of a message in several frames
        var frames = 0
        loop:
            if done: return null
            head = take(2)
            if head == null: return null
            opcode = head[1] & 0x0F
            final = head[1] & 0x80 != 0
            masked = head[2] & 0x80 != 0
            len = head[2] & 0x7F
            if head[1] & 0x70 != 0: fail(1002, "a frame of an extension we do not know")
            if not masked: fail(1002, "a client frame must be masked")
            # a longer length follows in 2 or 8 bytes, highest first, then the mask
            more = { len == 127 }: 8
                   { len == 126 }: 2
                   {            }: 0
            rest = take(more + if(masked, 4, 0))
            if rest == null: return null
            length = { more == 0 }: len
                     {           }: rest[:more].reduce(0): n, b -> n * 256 + b

            if opcode >= WS_CLOSE and (length > 125 or not final): fail(1002, "a control frame that is too long")
            if parts.size + length > maxSize: fail(1009, "a message of more than $maxSize bytes")
            raw = take(length)
            if raw == null: return null
            data = { masked }: _ws_unmask(raw, rest[-4:])
                   {        }: raw

            { opcode == WS_CLOSE }:
                # answer with the same code, if there is one
                end(if(data.size < 2, Bytes(), data[1:2]))
                return null
            { opcode == WS_PING }:
                try(writer.write(WS_PONG, data))
                continue
            { opcode == WS_PONG }: continue
            { opcode > WS_BINARY }: fail(1002, "unknown opcode $opcode")
            { (opcode == WS_CONTINUE) != (kind != null) }: fail(1002, "the frames of a message are out of order")
            frames += 1
            if frames > MAX_WS_FRAMES: fail(1002, "too many frames in a message")
            if opcode != WS_CONTINUE: kind = opcode
            if final and parts.size == 0:
                return { kind == WS_TEXT }: String(data)
                       {                 }: data
            parts.write(data)
            if final:
                return { kind == WS_TEXT }: String(parts.read)
                       {                 }: parts.read

#. object WebSocket: a connection that stays open, to send messages both ways; from `request.upgrade(http.WebSocket)`
#. one task can write while another waits in `read`
#. WebSocket.read: wait for the next message, a string or `Bytes`; null when the connection has ended
#. more than 64 MB throws; for another limit: `request.upgrade(s, r -> http.WebSocket(s, r, maxSize=1000))`
#. WebSocket.write(message): send a message: a string, or `Bytes` or a buffer as a binary one
#. WebSocket.close: say goodbye; writing throws from then on, and `read` returns null once the other side is done,
#. which gets 2 seconds for that
class WebSocket(socket, local req, local maxSize(=64 * 1024 * 1024)):
    local key = getHeader(req.headers, "Sec-WebSocket-Key")
    if not key: Error("no Sec-WebSocket-Key header found; cannot upgrade").throw
    local hash = websocket_hash(key.trim)

    socket.write(
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        "Sec-WebSocket-Accept: $hash\r\n"
        "\r\n"
    )
    _writer = FrameWriter(socket)
    _goodbye = Goodbye(socket)
    _reader = FrameReader(socket, _writer, _goodbye, maxSize)

    read = -> _reader.read
    write = msg ->
        { isString(msg) }: _writer.write(WS_TEXT, msg.toBytes)
        { isBytes(msg) or isMutableBytes(msg) or isBuffer(msg) }: _writer.write(WS_BINARY, Bytes(msg))
        { }: Error("a WebSocket sends a String or Bytes, not $(repr(msg))").throw
    close = ->
        # after a message another task is still sending, for as long as the other side reads
        limited(socket, LINGER, -> try(_writer.close(Bytes(1000 >> 8, 1000 & 0xFF))))
        _goodbye.start
        null

# end a connection the server answered on. Closing it while something of the request is still unread
# (the handler need not look at it) resets it, and the client can lose the answer. So say that the
# answer is complete, read what is left until the client closes its side, and only then close; a client
# that does not is given LINGER seconds
finish = conn -> io.effect(["finish", conn.id], ->
    late = !(Task.sleep(LINGER); conn.abort)
    try((
        conn.writeclose
        rest = Buffer.new
        while conn.readInto(rest) > 0: rest.clear
    ), null)
    late.abort
    try(conn.close)
    null
)

HttpConnection = conn, headTimeout(=DEFAULT_HEAD_TIMEOUT), writeTimeout(=DEFAULT_WRITE_TIMEOUT) ->
    _Mutable_new {
        port = -> conn.port
        ip = -> conn.ip
        local_port = -> conn.local_port
        local_ip = -> conn.local_ip

        _req = null,
        _in = Buffer.new
        _didbody = false
        _bodyerror = null
        _read = null

        _didhead = false,
        _didend = false
        _body = Buffer.new

        status = 200
        contentType = "text/plain"
        _headers = []
        setContentType = type ->
            if this._didhead: throw "Already send headers"
            this.contentType = headerText(type)
        # another header to send, `conn.setHeader("Cache-Control", "no-store")`
        setHeader = name, value ->
            if this._didhead: throw "Already send headers"
            this._headers = this._headers + [[headerName(name), headerText(value)]]

        req = ->
            if this._req: return this._req
            this._req = httpparser.request(readHead(conn, headTimeout))

        method = -> this.req.method
        url = -> this.req.url
        headers = -> this.req.headers
        # read once; `stream=true` gives a stream to read it bit by bit
        body = ->
            if this._didbody: return this._read
            if this._bodyerror: throw this._bodyerror[1]
            catch: e -> this._bodyerror = [e]; throw e
            headers = this.req.headers
            # a client can wait for this before it sends a large body
            expect = getHeader(headers, "Expect")
            if expect and expect.lower == "100-continue" and not this._didhead and conn.size == 0:
                conn.write("HTTP/1.1 100 Continue\r\n\r\n")
            this._read = bodyFromConnection(conn, headers, args.get("stream", null), false)
            this._didbody = true
            this._read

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
                # those of the handler were about its own answer
                this.contentType = "text/plain"
                this._headers = []
                this._body.write("500 internal error")
                try(this.flush(true), null)
            finish(conn)

        end = ->
            # after an upgrade it is no longer ours to write to
            if not this._didend: this._didend = true; this.flush(true)
            # TODO don't always close
            finish(conn)

        write = ->
            if this._didend: Error("Already ended response").throw
            { this._didhead and this._nobody }: null
            { this._didhead                  }:
                values = args
                limited(conn, writeTimeout, -> conn.write(values))
            {                                }: this._body.write(args)

        # the answer to a HEAD request is only the headers
        _nobody = -> this._req != null and this._req.method == "HEAD"

        # send what was written so far; what is written after it goes out at once
        flush = ending(=false) ->
            if not this._didhead: this._sendheaders(ending)
            if this._nobody: this._body.clear
            body = this._body
            limited(conn, writeTimeout, ->
                conn.write(body)
                conn.flush
            )

        _sendheaders = ending ->
            type = this.contentType and headerText(this.contentType)
            status = headerText(this.status)
            this._didhead = true
            conn.buffer
            conn.write("HTTP/1.0 $status Ok\r\n")
            if type: conn.write("Content-Type: $type\r\n")
            this._headers.each: h -> conn.write("$(headerName(h[1])): $(headerText(h[2]))\r\n")
            if ending: conn.write("Content-Length: $(this._body.size)\r\n")
            conn.write("\r\n")
    }

# how many more connections a server may handle; only the server takes
mutable class Slots(var left):
    var wanted = false
    # true, or false when there is none: then the next one is handed over
    take = ->
        if left == 0: wanted = true; return false
        left -= 1
        true
    # true when it has to be handed over
    give = ->
        if wanted: wanted = false; return true
        left += 1
        false

#. object Server: a web server, made with `http.listen(port)`
#. Server.serve(fn): call function or block `fn(request)` for each request, in a task of its own; does not return
#. the request has `method`, `url.path`, `headers` and `body`; answer with `write`, `status` and `setHeader`
#. the answer goes out when the function ends; `flush` sends what is written so far, for one that comes in parts
#. Server.close: stop listening
Server = {
    new = port(=null) -> {
        sock = io.Socket.listen(port, host=args.get("host", "::"))
        headTimeout = args.get("headTimeout", DEFAULT_HEAD_TIMEOUT)
        writeTimeout = args.get("writeTimeout", DEFAULT_WRITE_TIMEOUT)
        maxConnections = args.get("maxConnections", null)
        class = this.class
    }
    class = {
        port = -> this.sock.port
        ip = -> this.sock.ip
        close = -> this.sock.close
        serve = (fn ->
            block = args["block"] or fn; if not block: throw "expect a block"
            slots = { this.maxConnections and this.maxConnections > 0 }: Slots(this.maxConnections)
                    {                                                 }: null
            freed = Queue.new
            # a handler that ends gives its slot to the server when that waits for one; else it must not wait itself
            free = -> freed.add(true) if slots and slots.give
            headTimeout = this.headTimeout
            writeTimeout = this.writeTimeout
            loop:
                if slots and not slots.take: freed.get
                client = (catch: e ->
                              free()
                              # goes on once others are done with theirs
                              if not "$e".find("Too many open files"): throw e
                              log.error(e)
                              Task.sleep(0.1)
                              return false
                          this.sock.accept)
                if client == false: continue
                if not client:
                    free()
                    return
                conn = HttpConnection(client, headTimeout, writeTimeout)
                !(
                    catch: e ->
                        log.error(e)
                        try(conn.error, null)
                        free()
                    block(conn)
                    conn.end
                    free()
                )
                Task.yield
        )
    }
}

openstream = method, url, trust ->
    # getting a page is no change outside, a live editor may do it by itself
    if method != "GET" and method != "HEAD": _outside("send a $method to $(url.host)")
    if url.type == "https":
        return ssl.Stream.new(io.Socket._connect(url.host, url.port or 443), url.host, trust)
    return io.Socket._connect(url.host, url.port or 80)

#. send(method, url, body, userAgent, contentType, accept, stream=false, maxBody, trust): send a request to a web server
#. returns the body and the response, as two results; json is parsed, text a string, and anything else `Bytes`
#. [userAgent] [contentType] [accept] headers to send
#. [stream] true to get the body as a stream, to read it bit by bit
#. [maxBody] maximum response body size in bytes (default 1 GB)
#. [trust] for https: the text of a certificate (`-----BEGIN CERTIFICATE-----`) to trust besides the public ones
send = method, url, body(=null) ->
    opts = [
        userAgent=args.get("userAgent", null), contentType=args.get("contentType", null),
        accept=args.get("accept", null), stream=args.get("stream", null), maxBody=args.get("maxBody", null),
        trust=args.get("trust", null)
    ]
    res = io.effect(["http", method, url, body, opts.values], ->
        b, r = _send(
            method, url, body, userAgent=opts["userAgent"], contentType=opts["contentType"],
            accept=opts["accept"], stream=opts["stream"], maxBody=opts["maxBody"], trust=opts["trust"]
        )
        [b, r]
    )
    return res[1], res[2]

readResponse = conn ->
    var seen = 0
    loop:
        res = httpparser.response(readHead(conn))
        # 100 and the like: the answer is still to come
        if not res.status or res.status < 100 or res.status >= 200: return res
        seen += 1
        if seen > MAX_INFO_RESPONSES: Error("too many 1xx responses").throw

# writes body in a task of its own, for as long as somebody wants the answer: the task calling this while `calling`,
# which can be aborted, then who has the stream it returned, in the WeakMap `streams`
sendBody = conn, body, calling, streams ->
    owner = Task.current
    !(sendGuarded(conn, body, -> (calling.get and not owner.isDone) or (not calling.get and streams.size > 0)))
sendGuarded = conn, body, wanted ->
    guard = !(
        while wanted(): Task.sleep(0.1)
        conn.abort
    )
    try((conn.write(body); conn.flush), null)
    guard.abort

_send = method, url, body ->
    method = methodText(method)
    url = httpparser.url(url)
    conn = openstream(method, url, args.get("trust", null))
    catch: e -> conn.abort; throw e
    conn.buffer
    conn.write(method + " " + url.request + " HTTP/1.0\r\n")
    conn.write("Host: " + url.host + "\r\n")
    if args["userAgent"]: conn.write("User-Agent: $(headerText(args["userAgent"]))\r\n")
    if args["userAgent"] == null: conn.write("User-Agent: Mozilla/5.0\r\n")
    if args["contentType"]: conn.write("Content-Type: $(headerText(args["contentType"]))\r\n")
    if args["accept"]: conn.write("Accept: $(headerText(args["accept"]))\r\n")
    body = { not body       }: body
           { isBuffer(body) }: body
           {                }: Buffer.new(body)
    { body                             }: conn.write("Content-Length: $(body.size)\r\n")
    { method == "POST" or method == "PUT" }: conn.write("Content-Length: 0\r\n")
    conn.write("\r\n")
    # a large body goes out from its own buffer, not by way of that of conn
    if body and body.size > PIECE: conn.flush
    # a server can answer before it has read all, and not read the rest: so look for the answer meanwhile, and leave
    # it to that whether this worked. Not for https: a TLS stream does one thing at a time
    calling = Var.new(true)
    streams = WeakMap.new
    { body and url.type != "https" }: sendBody(conn, body, calling, streams)
    {                              }: conn.write(body); conn.flush

    res = readResponse(conn)
    stream = args.get("stream", null)
    # some never have a body, whatever their headers say
    empty = method == "HEAD" or res.status == 204 or res.status == 304
    body = { empty }: null
           {       }: bodyFromConnection(conn, res.headers, stream, true, args.get("maxBody", null))
    if stream and body: streams.set(body, true)
    calling.set(false)
    # not left to the last reference: the server waits for it
    if empty or not stream: conn.abort
    return body, res

#. get(url, trust=null): get a page; returns the body and the response, as two results, see `send`
#. > body, response = http.get("https://example.com"); print response.status
get = url, trust(=null) ->
    send("GET", url, trust=trust)

#. post(url, body, trust=null): send data to a web server; returns the body and the response, as two results, see `send`
post = url, data, trust(=null) ->
    send("POST", url, data, trust=trust)

#. listen(port): a web server on this port, or on a free one without `port`; see `Server`
#. [maxConnections] how many requests to handle at once, others wait for their turn; no limit without it
#. > http.listen(8080).serve: request -> request.write("hello")
listen = port(=null) -> Server.new(
    port, host=args.get("host", "::"), headTimeout=args.get("headTimeout", DEFAULT_HEAD_TIMEOUT),
    writeTimeout=args.get("writeTimeout", DEFAULT_WRITE_TIMEOUT), maxConnections=args.get("maxConnections", null)
)
{{ Server, WebSocket, listen, get, post, send }}

