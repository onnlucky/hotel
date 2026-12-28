#. module: encrypted connections (TLS); `http` uses it for https

# a stream interface encrypting/decrypting through TLS onto a lower-level stream, like a socket

Stream = {
    # trust: the text of certificates (pem) to trust besides the public ones
    new = stream, host(=null), trust(=null) -> {
        stream = stream,
        ssl = openssl.newCodec(host, trust),
        rbuf = Buffer.new,
        wbuf = Buffer.new,
        _buffering = Var.new(false),
        _eof = Var.new(false),
        class = this.class
    }
    class = {
        size = -> this.rbuf.size
        readClosed = -> this.rbuf.size == 0 and this._eof.get

        _readSome = buf(=null) ->
            buf = buf or this.rbuf
            if this._eof.get: return 0
            ssl = this.ssl
            _with_lock(ssl, buf):
                loop:
                    len = ssl.read(buf)
                    if ssl.wbuf.size > 0: this.stream.write(ssl.wbuf)
                    if len == null:
                        this._eof.set(true)
                        return 0
                    if len > 0: return len
                    res = this.stream.readInto(ssl.rbuf)
                    if not res or res == 0:
                        this._eof.set(true)
                        return 0

        _readFull = ->
            var $total = 0
            loop:
                len = this._readSome(this.rbuf)
                if len == 0: return $total
                $total += len

        readByte = ->
            if this.rbuf.size == 0: this._readSome
            return this.rbuf.readByte

        readString = len(=null) ->
            if len:
                while this.rbuf.size < len:
                    if this._readSome == 0: break
                if len > 0 and this.rbuf.size == 0: return null
                return this.rbuf.readString(min(len, this.rbuf.size))
            this._readFull
            return this.rbuf.readString

        readLine = ->
            len = this.find("\n")
            if not len:
                if this.rbuf.size == 0: return null
                return this.rbuf.readString
            res = this.rbuf.readString(len - 1)
            this.readByte
            return res

        read = len(=null) ->
            if isBuffer(len): return this._readSome(len)
            if len:
                assert len >= 0 and len <= 1000_000_000
                while this.rbuf.size < len:
                    if this._readSome == 0: break
                if len > 0 and this.rbuf.size == 0: return null
                return this.rbuf.read(min(len, this.rbuf.size))
            this._readFull
            return this.rbuf.read

        readInto = buf ->
            assert isBuffer(buf)
            if this.rbuf.size > 0: return buf.write(this.rbuf)
            this._readSome(buf)

        find = what, from(=null), upto(=null) ->
            loop:
                r = this.rbuf.find(what, from, upto)
                if r: return r
                if upto and this.rbuf.size >= upto: return null
                if this._eof.get: return null
                if this._readSome == 0: return null

        buffer = ->
            this._buffering.set(true)
            _writer_hold(this.stream.file.writer, this.wbuf)

        flush = ->
            this._buffering.set(false)
            if this.wbuf.size == 0: return 0
            this._write2(this.wbuf)

        write = v ->
            values = args[1:]
            if this._buffering.get:
                this.wbuf.write(values)
                return null
            if values.size == 1 and isBuffer(values[1]):
                return this._write2(values[1])
            buf = Buffer.new
            buf.write(values)
            return this._write2(buf)

        _write2 = from ->
            ssl = this.ssl
            _with_lock(ssl, from):
                loop:
                    mustread = ssl.write(from)
                    if ssl.wbuf.size > 0: this.stream.write(ssl.wbuf)
                    if mustread:
                        res = this.stream.readInto(ssl.rbuf)
                        if not res or res == 0: Error("tls handshake closed unexpectedly").throw
                        continue
                    if from.size == 0 and ssl.wbuf.size == 0: return

        close = ->
            catch: e -> this.stream.abort; throw e
            if _buffer_size(this.wbuf) > 0: this.flush
            # the other side can be gone already
            wbuf = openssl._tryClose(this.ssl)
            if wbuf and _buffer_size(wbuf) > 0: try(this.stream.write(wbuf))
            this.stream.close
        abort = -> this.stream.abort
    }
}

{{ Stream }}
