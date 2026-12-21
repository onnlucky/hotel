# io library

#. Module for reading and writing streams, and opening sockets.

_io_queue = _io_init()
_io = _io_queue.input

# the init task will call this, this is basically hotelvm's mainloop
ioloop = ->
    loop:
        Task.yield
        loop:
            msg = _io_queue.poll
            if msg == null: break
            catch: e -> msg.throw(e)
            { msg.name == "waitread"  }: _io_waitread msg[1], msg
            { msg.name == "waitwrite" }: _io_waitwrite msg[1], msg
            { msg.name == "wait"      }: _io_wait msg[1], msg
            { msg.name == "close"     }: _io_close msg[1]; msg.reply
            { msg.name == "launch"    }:
                msg.reply(_io_launch(
                    msg[1], msg[2],
                    msg[3], msg[4], msg[5], msg[6],
                    msg[7], msg[8]
                ))
        if _io_block(_io_queue): break

# ---- outside effects, recorded and replayed ----

# a part of an effect key: values that tell effects apart, anything else by how it prints
keyOf = v ->
    if v == null or isString(v) or isNumber(v) or isBytes(v) or v == true or v == false: return v
    if isList(v): return v.map(keyOf)
    repr(v)

#. effect(key, work): do an outside effect (read a file, a socket, run a command) by calling work;
#. a task with a tape (the live editor runs each statement with one) records the result, and when
#. it does the same effect again (the same key, as many times as before) it gets the recorded
#. result, or error, back without doing it again. Effects inside work are not recorded themselves.
#. Returns one value.
#. > page = io.effect(["fetch", url], -> http.get(url))
effect = key, work ->
    key = keyOf(key)
    hit = _tape_get(key)
    if hit == true: return work()
    if isDefined(hit):
        if hit.size > 1: throw hit[2]
        return hit[1]
    catch: e ->
        _tape_put(key, [null, e])
        throw e
    v = work()
    _tape_put(key, [v])
    v

# reader/writer utils
readSome = reader, buf ->
    loop:
        len = reader.read(buf)
        if len: return len
        _io.waitread(reader)

readFull = reader, buf ->
    var $total = 0
    loop:
        len = reader.read(buf)
        if len == 0: return $total
        if len: $total += len; continue
        _io.waitread(reader)

writeFull = writer, buf ->
    var written = 0
    loop:
        if buf.size == 0: return written
        len = writer.write(buf)
        if len == 0: return null # TODO throw exception instead?
        if len: written += len
        if not len: _io.waitwrite(writer)

#. object Stream: represents input and output of bytes, behaves much like a buffer
Stream = {
    # TODO optimize the read/write buffer usage
    new = file -> { file = file, class = this.class, rbuf = Buffer.new, wbuf = Buffer.new, _buffering = Var.new(false), id = _unique() }
    class = {
        port = -> this.file.peer_port
        ip = -> this.file.peer_ip
        local_port = -> this.file.port
        local_ip = -> this.file.ip
        _readSome = buf ->
            buf = buf or this.rbuf
            reader = this.file.reader
            _with_lock(reader, buf):
                len = readSome(reader, buf)
        _readFull = ->
            reader = this.file.reader
            _with_lock(reader, this.rbuf): readFull(reader, this.rbuf)
        _write = val ->
            writer = this.file.writer
            if isBuffer(val):
                assert this.wbuf.size == 0 or val == this.wbuf
                _with_lock(writer, val):
                    return writeFull(writer, val)
            _with_lock(writer, this.wbuf):
                this.wbuf.write(val)
                return writeFull(writer, this.wbuf)

        # reading and writing are outside effects: recorded and replayed (see effect)
        readClosed = -> effect(["readClosed", this.id], -> this._readClosed)
        size = -> effect(["size", this.id], -> this._size)
        readByte = -> effect(["readByte", this.id], -> this._readByte)
        readString = len(=null) -> effect(["readString", this.id, len], -> this._readString(len))
        readLine = -> effect(["readLine", this.id], -> this._readLine)
        read = len(=null) -> effect(["read", this.id, len], -> this._read(len))
        readInto = buf ->
            assert isBuffer buf
            res = effect(["readInto", this.id], ->
                into = Buffer.new
                len = this._readInto(into)
                [into.read, len]
            )
            if res[1]: buf.write(res[1])
            return res[2]
        find = what, from(=null), upto(=null) -> effect(["find", this.id, what, from, upto], -> this._find(what, from, upto))
        flush = -> effect(["flush", this.id], -> this._flush)
        write = v ->
            values = args[1:]
            effect(["write", this.id, values], -> this._write_(values))
        writeclose = -> effect(["writeclose", this.id], -> this._writeclose)
        close = -> effect(["close", this.id], -> this._close)

        _readClosed = ->
            return this.rbuf.size == 0 and this.file.reader.isClosed
        _size = ->
            return this.rbuf.size
        _readByte = ->
            if this.rbuf.size == 0: this._readSome
            return this.rbuf.readByte
        _readString = len ->
            if len:
                while this.rbuf.size < len: this._readSome
                return this.rbuf.readString(len)
            this._readFull
            return this.rbuf.readString
        #. readLine: reads or waits until a newline character '\n' is seen, returns a String including the newline
        #. also returns a string at end of stream, possibly without a '\n'
        #. returns null if stream cannot be read, or is passed end
        _readLine = ->
            len = this._find("\n")
            if not len:
                if this.rbuf.size == 0: return null
                return this.rbuf.readString
            res = this.rbuf.readString(len - 1)
            this._readByte
            return res
        _read = len ->
            if len:
                assert len >= 0 and len <= 1000_000_000
                while this.rbuf.size < len: this._readSome
                return this.rbuf.read(len)
            this._readFull
            return this.rbuf.read
        _readInto = buf ->
            if this.rbuf.size > 0:
                return buf.write(this.rbuf)
            this._readSome(buf)
        _find = what, from(=null), upto(=null) ->
            loop:
                r = this.rbuf.find(what, from, upto)
                if r: return r
                if upto and this.rbuf.size >= upto: return null
                if this.file.reader.isClosed: return null
                this._readSome

        #. buffer: start buffering of the connection, no bytes are actually written until {flush} is called
        buffer = ->
            this._buffering.set(true)
        #. flush: actually write the buffered bytes, see {buffer} returns the number of bytes written
        #. after calling {flush} to continue buffering {buffer} will have to be called again
        #. calling flush without previously calling {buffer} is harmless and will always return 0 as no bytes will be written
        _flush = ->
            this._buffering.set(false)
            this._write(null)
        #. write: many of Buffer, String, Bytes, or byte (0 to 255) or lists of those; nulls are ignored
        #. returns bytes written, unless {buffer} has been called, will return null
        _write_ = values ->
            if this._buffering.get: this.wbuf.write(values); return null
            if values.size == 1 and isBuffer(values[1]): return this._write(values[1])
            this._write(values)
        _writeclose = ->
            this._flush
            if this.file.isClosed: return
            writer = this.file.writer
            _with_lock(writer): writer.close
        _close = ->
            if this.file.isClosed: return
            _io.close(this.file)
    }
}

Server = {
    new = file -> { file = file, class = this.class }
    class = {
        port = -> this.file.port
        ip = -> this.file.ip
        accept = (-> effect(["accept", this.file], -> this._accept))
        _accept = (->
            reader = this.file.reader
            _with_lock(reader):
                loop:
                    conn = reader.accept()
                    if conn: return Stream.new(conn)
                    if reader.isClosed: return
                    _io.waitread(reader)
        )
        close = (->
            if this.file.isClosed: return
            _io.close(this.file)
        )
        serve = (fn ->
            block = args.block or fn; if not block: throw "serve expects a block"
            loop:
                client = this.accept
                block(client)
        )
    }
}

#. object File: a file by name, io.File("input.txt").readString reads it all
#. > lines = io.File("input.txt").readString.split("\n", keepempty=false)
File = {
    call = name -> { name = name, class = this.class }
    class = {
        #. read(buf?): read the whole file as #Bytes, or into #buf if given; returns null for an empty file
        read = buf ->
            bin = effect(["File.read", this.name], -> this._read)
            if not buf: return bin
            if not bin: return null
            buf.write(bin)
            return buf
        _read = ->
            reader = _File_open(this.name, _File_RDONLY).reader
            buf = Buffer.new
            _with_lock(reader, buf):
                len = readFull(reader, buf)
                if len == 0: return null
                return buf.read

        #. readString: read the whole file as a #String
        readString = -> effect(["File.readString", this.name], ->
            buf = Buffer.new
            reader = _File_open(this.name, _File_RDONLY).reader
            _with_lock(reader, buf): readFull(reader, buf)
            buf.readString
        )

        #. write(values*): replace the contents of the file with the values (Strings, Bytes, Buffers, bytes)
        write = v ->
            values = args[1:]
            effect(["File.write", this.name, values], -> this._write(values))
        _write = values ->
            writer = _File_open(this.name, _File_WRONLY+_File_TRUNC+_File_CREAT).writer
            if values.size == 1 and isBuffer(values[1]):
                _with_lock(writer, values[1]):
                    return writeFull(writer, values[1])
            buf = Buffer.new(values)
            _with_lock(writer, buf):
                return writeFull(writer, buf)

        #. open: open the file as a #Stream for reading and writing
        #. [create] create the file if it does not exist
        #. [truncate] empty the file first
        #. [readonly] open for reading only
        open = ->
            var $mode = 0
            if args.namesmap["truncate"]: $mode += _File_TRUNC
            if args.namesmap["create"]: $mode += _File_CREAT
            if not args.namesmap["readonly"]: $mode += _File_RDWR
            if args.namesmap["readonly"]: $mode += _File_RDONLY
            mode = $mode
            effect(["File.open", this.name, mode], -> Stream.new(_File_open(this.name, mode)))
    }
}

# the names in a directory, an outside effect
dirNames = name -> effect(["Dir.names", name], ->
    names = Array.new
    _Dir_open(name).each(block=(n -> names.add(n)))
    names.toList
)

#. object Dir: a directory by name
Dir = {
    call = name -> { name = name, class = this.class }
    class = {
        #. each([fn]): call the block or #fn with the name of every entry in the directory
        each = (fn ->
            block = (args.block) or fn
            if not block: throw "each expects a block or fn"
            dirNames(this.name).each(block)
        )
    }
}

#. object Path: a file system path, io.Path("x").exists, .isDir, .isFile, .size, .mtime, .each, .create, .delete
Path = {
    call = name -> { name = name, class = this.class, _stat = _Var_new() }
    class = {
        stat = (->
            if not _var_get(this._stat): _var_set(this._stat, effect(["Path.stat", this.name], -> _Path_stat(this.name)))
            _var_get(this._stat)
        )
        each = (fn ->
            block = (args.block) or fn
            if not block: throw "each expects a block or fn"
            dirNames(this.name).each(block)
        )
        exists = -> this.stat.ino != 0
        mtime = -> this.stat.mtime
        atime = -> this.stat.atime
        size = -> this.stat.size
        isFile = -> this.stat.mode & _Stat_IFMT == _Stat_IFREG
        isDir =  -> this.stat.mode & _Stat_IFMT == _Stat_IFDIR
        isLink = -> this.stat.mode & _Stat_IFMT == _Stat_IFLNK
        asFile = -> File(this.name)
        asDir =  -> Dir(this.name)
        create = -> effect(["mkdir", this.name], -> _io_mkdir(this.name))
        delete = -> effect(["rmdir", this.name], -> _io_rmdir(this.name))
        unlink = -> effect(["unlink", this.name], -> _io_unlink(this.name))
    }
}

UdpSocket = {
    new = file -> { file = file, class = this.class }
    class = {
        port = -> this.file.port
        ip = -> this.file.ip
        send = ip, port, buf -> effect(["udp.send", this.file, ip, port, buf], -> _Socket_sendto(this.file, ip, port, buf))
        receive = (buf ->
            buf = buf or Buffer.new
            reader = this.file.reader
            loop:
                _with_lock(reader, buf):
                    buf, ip, port = _Socket_recvfrom(this.file, buf)
                    if buf: return buf, ip, port
                    _io.waitread(reader)
        )
    }
}

#. object Socket: communicate over network or ipc
Socket = {
    #. open(address, port): connect over tcp/ip
    open = address, port -> effect(["Socket.open", address, port], ->
        ip = _Socket_resolve(address)
        Stream.new(_Socket_connect(ip, port))
    )
    #. listen(port?): listen on tcp/ip port, if no port is given, one is assigned
    listen = port ->
        host = args.get("host", "::")
        effect(["Socket.listen", port, host], -> Server.new(_ServerSocket_listen(port, host=host)))
    #. unix(name): connect to a unix domain socket (a special file, e.g. /dev/log)
    unix = name, dgram(=null) ->
        effect(["Socket.unix", name, dgram], -> Stream.new(_Socket_connect_unix(name, dgram)))
    #. udp(port, broadcast=false): open a udp/ip socket, can be send or received from
    udp = port(=null), broadcast(=null) ->
        host = args.get("host", "::")
        effect(["Socket.udp", port, broadcast, host], -> UdpSocket.new(_Socket_udp(port, broadcast, host=host)))
}

_run = arglist, env, check, dir ->
    res = effect(["run", arglist, env, dir], ->
        # no stdin, no stdin, no stderr, joined stdin/stderr
        child = _io.launch(dir, arglist, false, true, false, true, env, false)
        output = Stream.new(child.out)._readString
        [output, child.wait]
    )
    output = res[1]
    r = res[2]
    if r != 0 and check: Error("'$(arglist[1])' exit: $r", output=output).throw
    return output, r

#. module

#. run(cmdline, args*):
#. [env?] a custom environment
#. [allowerror=false] supress the exception thrown if command results in nonzero status
#. [dir?] execute command in directory other then current
#. execute cmdline.split.first as found in PATH environment variable, passing cmdline.split[2:] + args as arguments
#. will throw an error when command returns nonzero status
#. will return output of stdin and stderr combined
run = cmd ->
    arglist = cmd.toString.split.cat(args[2:].map(a -> a.toString))
    _run(arglist, args.get("env", null), not args["allowerror"], args["dir"] or Task.locals.cwd)

#. shell(cmd, args*):
#. [env?] a custom environment
#. [allowerror=false] supress the exception thrown if command results in nonzero status
#. [dir?] execute command in directory other then current
#. execute cmd in a unix compatible shell, extra arguments will become positional arguments $0, $1 ...
#. will throw an error when command returns nonzero status
#. will return output of stdin and stderr combined
shell = cmd ->
    arglist = ["sh", "-c", cmd.toString].cat(args[2:].map(a -> a.toString))
    _run(arglist, args.get("env", null), not args["allowerror"], args["dir"] or Task.locals.cwd)

#. mkdir(name, [parents=false]): create a directory
#. [parents=false] create missing parent directories too, and do nothing if it already exists
mkdir = name, parents(=false) ->
    if not parents: return effect(["mkdir", name], -> _io_mkdir(name))
    var $p = name
    while $p.size > 1 and $p.endsWith("/"): $p = $p[:-2]
    if Path($p).isDir: return
    parent = dirname($p)
    if parent != "" and parent != $p and parent != ".": mkdir(parent, parents=true)
    if not Path($p).isDir: effect(["mkdir", $p], -> _io_mkdir($p))

wait = s -> _io.wait(s)

Terminal = {
    new = file -> { file = file, class = this.class, rbuf = Buffer.new, wbuf = Buffer.new, _buffering = Var.new(false), id = _unique() }
    class = {
        class = Stream.class

        isTTY = -> _tty_is(this.file)
        # TODO does not work, size conflicts with stream.size
        setRaw = -> _tty_setRaw(this.file)
        setup = rate, bytesize, parity, stopbits -> _tty_setup(this.file, rate, bytesize, parity, stopbits)
        restore = -> _tty_restore(this.file)
        measure = -> _tty_size(this.file)
        width = -> _tty_size(this.file)
        height = -> _, h = _tty_size(this.file); return h
        #. readPassword: reads a line of input without echoing characters to the terminal, for password entry
        #. returns a String (without the trailing newline), or null if the stream cannot be read
        readPassword = ->
            _tty_echoOff(this.file)
            line = this.readLine
            _tty_echoOn(this.file)
            return line
    }
}

stdin = Terminal.new(_File_from(0))
stdout = Stream.new(_File_from(1))
stderr = Stream.new(_File_from(2))

return {
    pid = (-> effect(["pid"], -> _io_getpid()))
    chdir = _io_chdir
    mkdir = mkdir
    readlink = (name, otherwise(=null) -> effect(["readlink", name, otherwise], -> _io_readlink(name, otherwise)))
    getenv = (name -> effect(["getenv", name], -> _io_getenv(name)))
    procname = _io_procname

    {
        Buffer
        Stream
        File
        Dir
        Path
        Socket

        run
        shell
        effect

        wait
        ioloop

        stdin, stdout, stderr
    }
}

