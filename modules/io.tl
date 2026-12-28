# io library

#. module: read and write files, run programs and use the network

_io_queue = _io_init()
_io = _io_queue.input

# the init task will call this, this is basically hotelvm's mainloop
# failed(error, stack) is called for each task that threw while nobody can ask for its result
# main: the task of the script, the loop goes on while that is not done and something can still happen
ioloop = failed(=null), main(=null) ->
    loop:
        Task.yield
        if failed: _lost_tasks().each: lost -> !failed(lost[1], lost[2])
        loop:
            msg = _io_queue.poll
            if msg == null: break
            catch: e -> msg.throw(e)
            { msg.name == "waitread"  }: _io_waitread msg[1], msg
            { msg.name == "wait"      }: _io_wait msg[1], msg
            { msg.name == "launch"    }:
                msg.reply(_io_launch(
                    msg[1], msg[2],
                    msg[3], msg[4], msg[5], msg[6],
                    msg[7], msg[8]
                ))
        if _io_block(_io_queue, main): break

# ---- outside effects, recorded and replayed ----

# a part of an effect key: values that tell effects apart, anything else by how it prints
keyOf = v ->
    if v == null or isString(v) or isNumber(v) or isBytes(v) or v == true or v == false: return v
    if isList(v): return v.map(keyOf)
    repr(v)

#. effect(key, work): do something outside the program, like fetching a page, so that the live editor can replay it
#. [work] a function that does it and returns one value
#. [key] what identifies it: when a statement runs again with the same key, it gets the earlier result instead
#. > page = io.effect(["fetch", url], -> http.get(url))
effect = key, work ->
    if _untaped(): return work()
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

#. object Stream: a connection to read bytes from and write them to: a file, a socket or the output of a program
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
        # wait until there are len bytes; returns true if the end came first
        _fill = len ->
            while this.rbuf.size < len:
                if this._readSome == 0: return true
            false
        _write = val ->
            writer = this.file.writer
            if isBuffer(val):
                assert this.wbuf.size == 0 or val == this.wbuf
                _with_lock(writer, val):
                    return writer.write(val)
            # from a buffer of its own: this.wbuf is not locked while this waits, so others can go on holding back
            _with_lock(writer):
                out = Buffer.new
                _with_lock(this.wbuf): out.write(this.wbuf); out.write(val)
                return writer.write(out)

        # reading and writing are outside effects: recorded and replayed (see effect)
        readClosed = -> effect(["readClosed", this.id], -> this._readClosed)
        #. size: how many bytes are here to read without waiting
        size = -> effect(["size", this.id], -> this._size)
        #. readByte: the next byte as a number, or null at the end
        readByte = ->
            if _untaped(): return this._readByte
            effect(["readByte", this.id], -> this._readByte)
        #. readString(size): like `read`, but as a string, reading the bytes as utf8
        #. a character of which only a part fits in `size` bytes is left for the next time, unless it is the first
        #. invalid bytes, and a character cut short by the end, become U+FFFD
        readString = len(=null) -> effect(["readString", this.id, len], -> this._readString(len))
        #. readLine: wait for the next line and return it without its new line, or null at the end
        readLine = _stream_line
        _waitLine = -> effect(["readLine", this.id], -> this._readLine)
        #. read(size): wait for `size` bytes and return them; without `size`, all until the end
        #. returns fewer when the end comes first, and null when nothing is left
        read = len(=null) -> effect(["read", this.id, len], -> this._read(len))
        #. readInto(buffer): add the next bytes to a buffer, as many as there are; returns how many, 0 at the end
        readInto = buf ->
            assert isBuffer buf
            res = effect(["readInto", this.id], ->
                into = Buffer.new
                len = this._readInto(into)
                [into.read, len]
            )
            if res[1]: buf.write(res[1])
            return res[2]
        #. find(bytes, from=1, upto): wait until `bytes` comes by, and return its index, or null if it does not
        #. [from] [upto] the index to start and stop looking at
        find = what, from(=null), upto(=null) -> effect(["find", this.id, what, from, upto], -> this._find(what, from, upto))
        flush = -> effect(["flush", this.id], -> this._flush)
        write = v ->
            values = args[1:]
            if _untaped(): return this._write_(values)
            effect(["write", this.id, values], -> this._write_(values))
        #. writeclose: say that no more will be written, after what `buffer` held back; reading goes on
        writeclose = -> effect(["writeclose", this.id], -> this._writeclose)
        #. close: end the connection, or close the file, after what `buffer` held back; throws when that cannot be written
        #. it waits for a task that is writing, see `abort` for one that hangs
        close = -> effect(["close", this.id], -> this._close)
        #. abort: end the connection at once, for one that hangs; what was not sent yet is lost
        #. tasks that wait to read or write get an error
        #. > late = !(Task.sleep(10); conn.abort)
        abort = -> effect(["abort", this.id], -> _stream_abort(this.file); null)

        _readClosed = ->
            return _buffer_size(this.rbuf) == 0 and _reader_closed(this.file.reader)
        _size = ->
            return _buffer_size(this.rbuf)
        # several tasks may read from one stream: taking what is there is one call on rbuf, and to wait for more
        # and then take it a task holds the lock of the reader and rbuf (writing and closing do not need those)
        _readByte = ->
            byte = this.rbuf.readByte
            if byte != null: return byte
            _with_lock(this.file.reader, this.rbuf):
                if this.rbuf.size == 0: this._readSome
                return this.rbuf.readByte
        _readString = len ->
            if len:
                _with_lock(this.file.reader, this.rbuf):
                    var ended = this._fill(len)
                    loop:
                        text = this.rbuf._text(len, ended)
                        if text != "" or len <= 0: return text
                        if ended: return null
                        # only a part of the first character is here
                        ended = this._readSome == 0
            _with_lock(this.file.reader, this.rbuf):
                this._readFull
                return this.rbuf._text(null, true)
        _readLine = ->
            line = this.rbuf._line
            if line != null: return line
            _with_lock(this.file.reader, this.rbuf):
                loop:
                    line = this.rbuf._line
                    if line != null: return line
                    if this._readSome == 0:
                        if this.rbuf.size == 0: return null
                        return this.rbuf._text(null, true)
        _read = len ->
            if len:
                assert len >= 0 and len <= 1000_000_000
                _with_lock(this.file.reader, this.rbuf):
                    if this._fill(len) and this.rbuf.size == 0: return null
                    return this.rbuf.read(len)
            _with_lock(this.file.reader, this.rbuf):
                this._readFull
                return this.rbuf.read
        _readInto = buf ->
            _with_lock(this.file.reader, this.rbuf):
                if this.rbuf.size > 0:
                    return buf.write(this.rbuf)
                return this._readSome(buf)
        _find = what, from(=null), upto(=null) ->
            _with_lock(this.file.reader, this.rbuf):
                loop:
                    r = this.rbuf.find(what, from, upto)
                    if r: return r
                    if upto and this.rbuf.size >= upto: return null
                    if this.file.reader.isClosed: return null
                    this._readSome

        #. buffer: hold back what is written, until `flush` or `close` sends it all at once
        #. a stream that is forgotten while it still holds back something is an error, which is printed
        buffer = ->
            this._buffering.set(true)
            _writer_hold(this.file.writer, this.wbuf)
        #. flush: send what was held back since `buffer`, and stop holding back; returns how many bytes that were
        _flush = ->
            this._buffering.set(false)
            writer = this.file.writer
            _with_lock(writer):
                this._write(null)
        #. write(*values): send bytes; returns how many, or null when they are held back, see `buffer`
        #. it waits until the system has them all, for a connection as long as the other side does not read; throws if that fails
        #. that says nothing about whether the other side got them: only its answer can
        #. many small ones go faster between `buffer` and `flush`
        #. [values] strings (as utf8), `Bytes`, buffers, numbers from 0 to 255, or lists of those
        _write_ = values ->
            if this._buffering.get:
                this.wbuf.write(values)
                # closed, maybe while this waited for its turn, and not in time for close to send it
                if _writer_closed(this.file.writer) and _buffer_size(this.wbuf) > 0:
                    throw "write: already closed"
                return null
            len = this.file.writer.put(this.wbuf, values)
            if len: return len
            if values.size == 1 and isBuffer(values[1]): return this._write(values[1])
            this._write(values)
        _writeclose = ->
            writer = this.file.writer
            _with_lock(writer, this.wbuf):
                this._buffering.set(false)
                writer.write(this.wbuf)
                writer.close
        _close = ->
            if this.file.isClosed: return
            writer = this.file.writer
            # after the task that writes
            _with_lock(writer, this.wbuf):
                this._buffering.set(false)
                catch: e -> this.file.close; throw e
                writer.write(this.wbuf)
                this.file.close
            null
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
            this.file.close
        )
        serve = (fn ->
            block = args["block"] or fn; if not block: throw "serve expects a block"
            loop:
                client = this.accept
                if not client: return
                block(client)
        )
    }
}

#. object File: a file, by its path; it is only opened when you use it
#. > lines = io.File("input.txt").readString.split("\n", keepempty=false)
File = {
    call = name -> { name = name, class = this.class }
    class = {
        toString = -> "io.File($(repr(this.name)))"
        #. read(buffer): all of the file as `Bytes`, or null if it is empty
        #. [buffer] add the bytes to this buffer instead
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
                readFull(reader, buf)
                if buf.size == 0: return null
                return buf._all

        #. readString: all of the file as a string, reading the bytes as utf8: each invalid part becomes `"\u{FFFD}"`
        #. without the byte order mark that some programs put at the start; `read` gives the bytes as they are
        readString = -> effect(["File.readString", this.name], ->
            buf = Buffer.new
            reader = _File_open(this.name, _File_RDONLY).reader
            _with_lock(reader, buf):
                readFull(reader, buf)
                text = buf._text(null, true)
                { text and text[1] == "\u{FEFF}" }: text[2:]
                {                                }: text
        )

        #. write(*values): replace what is in the file, or make a new one; returns how many bytes were written
        #. throws when it cannot write all of it, like when the disk is full
        #. [values] strings (as utf8), `Bytes`, buffers, numbers from 0 to 255, or lists of those
        write = v ->
            values = args[1:]
            effect(["File.write", this.name, values], -> this._write(values))
        _write = values ->
            writer = _File_open(this.name, _File_WRONLY+_File_TRUNC+_File_CREAT).writer
            if values.size == 1 and isBuffer(values[1]):
                return this._writeAll(writer, values[1])
            this._writeAll(writer, Buffer.new(values))
        _writeAll = writer, buf ->
            _with_lock(writer, buf):
                writer.write(buf)

        #. open(create=false, truncate=false, readonly=false): the file as a `Stream`, to read or write it bit by bit
        #. [create] true to make the file if it does not exist
        #. [truncate] true to empty the file first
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
    names = List.mutable
    _Dir_open(name).each(block=(n -> names.add(n)))
    names.toList
)

#. object Dir: a directory, by its path
Dir = {
    call = name -> { name = name, class = this.class }
    class = {
        toString = -> "io.Dir($(repr(this.name)))"
        #. each(fn): call function or block `fn(name)` for each file and directory in it
        #. > io.Dir(".").each: name -> print name
        each = (fn ->
            block = (args["block"]) or fn
            if not block: throw "each expects a block or fn"
            dirNames(this.name).each(block)
        )
    }
}

#. object Path: the path of a file or directory, to ask things about it; it does not have to exist
#. > io.Path("input.txt").exists
Path = {
    call = name -> { name = name, class = this.class, _stat = _Var_new() }
    class = {
        toString = -> "io.Path($(repr(this.name)))"
        stat = (->
            if not _var_get(this._stat): _var_set(this._stat, effect(["Path.stat", this.name], -> _Path_stat(this.name)))
            _var_get(this._stat)
        )
        each = (fn ->
            block = (args["block"]) or fn
            if not block: throw "each expects a block or fn"
            dirNames(this.name).each(block)
        )
        #. exists: true if there is a file or directory with this path
        exists = -> this.stat.ino != 0
        #. mtime: when it was last changed, in seconds since 1970
        mtime = -> this.stat.mtime
        #. atime: when it was last read, in seconds since 1970
        atime = -> this.stat.atime
        #. size: its size in bytes, 0 if it does not exist
        size = -> this.stat.size
        #. isFile: true if it is a file
        isFile = -> this.stat.mode & _Stat_IFMT == _Stat_IFREG
        #. isDir: true if it is a directory
        isDir =  -> this.stat.mode & _Stat_IFMT == _Stat_IFDIR
        #. isLink: true if it is a symbolic link
        isLink = -> this.stat.mode & _Stat_IFMT == _Stat_IFLNK
        #. asFile: this path as a `File`, to read or write it
        asFile = -> File(this.name)
        #. asDir: this path as a `Dir`, to list what is in it
        asDir =  -> Dir(this.name)
        #. create: make a directory with this path
        create = -> effect(["mkdir", this.name], -> _io_mkdir(this.name))
        #. delete: remove the directory, which must be empty
        delete = -> effect(["rmdir", this.name], -> _io_rmdir(this.name))
        #. unlink: remove the file
        unlink = -> effect(["unlink", this.name], -> _io_unlink(this.name))
    }
}

UdpSocket = {
    new = file -> { file = file, class = this.class }
    class = {
        port = -> this.file.port
        ip = -> this.file.ip
        close = -> effect(["udp.close", this.file], -> this.file.close)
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

#. object Socket: connections over the network
Socket = {
    #. open(address, port): connect to a server; returns a `Stream`
    open = address, port -> effect(["Socket.open", address, port], ->
        _outside("connect to $address:$port")
        this._connect(address, port)
    )
    # without telling (see #_outside), for http.get
    _connect = address, port -> Stream.new(_Socket_connect(_Socket_resolve(address), port))
    #. listen(port): a server that others can connect to; `accept` waits for the next connection and returns a `Stream`
    #. [port] default a free one, which `port` of the result tells
    listen = port ->
        host = args.get("host", "::")
        effect(["Socket.listen", port, host], ->
            _outside("listen on port $(port or "(any)")")
            Server.new(_ServerSocket_listen(port, host=host))
        )
    #. unix(path): connect to another program on this computer, through a unix socket
    unix = name, dgram(=null) ->
        effect(["Socket.unix", name, dgram], -> _outside("connect to $name"); Stream.new(_Socket_connect_unix(name, dgram)))
    #. udp(port, broadcast=false): send and receive separate messages (UDP), without a connection
    #. [port] the port to receive on, default a free one
    udp = port(=null), broadcast(=null) ->
        host = args.get("host", "::")
        effect(["Socket.udp", port, broadcast, host], -> _outside("open a UDP socket"); UdpSocket.new(_Socket_udp(port, broadcast, host=host)))
}

_run = arglist, env, check, dir ->
    res = effect(["run", arglist, env, dir], ->
        _outside("run $(arglist.join(" "))")
        # no stdin, no stderr, joined stdout/stderr
        child = _io.launch(dir, arglist, false, true, false, true, env, false)
        output = _with_close(child.out, -> Stream.new(child.out)._readString)
        [output, child.wait]
    )
    output = res[1]
    r = res[2]
    if r != 0 and check: Error("'$(arglist[1])' exit: $r", output=output).throw
    return output, r

#. module

#. run(cmd, *args, env, dir, allowerror=false): run a program; returns its output and exit status, as two results
#. [cmd] split on spaces; `args` are passed as they are, without a shell
#. [env] [dir] the environment and directory to run it in, default the current ones
#. [allowerror] true to not throw when the exit status is not 0
#. > out, status = io.run("ls", "-l", "my file.txt")
run = cmd ->
    arglist = cmd.toString.split.cat(args[2:].map(a -> a.toString))
    _run(arglist, args.get("env", null), not args["allowerror"], args["dir"] or Task.locals.cwd)

#. shell(cmd, *args, env, dir, allowerror=false): like `run`, but the shell runs it, so `|`, `>` and `*` work
#. [args] become `$0`, `$1`, ... in the command; use them for text you do not trust
#. > io.shell("ls *.txt | wc -l")
shell = cmd ->
    arglist = ["sh", "-c", cmd.toString].cat(args[2:].map(a -> a.toString))
    _run(arglist, args.get("env", null), not args["allowerror"], args["dir"] or Task.locals.cwd)

#. mkdir(path, parents=false): make a directory
#. [parents] true to make the directories above it too, and to not throw when it exists
mkdir = name, parents(=false) ->
    if not parents: return effect(["mkdir", name], -> _io_mkdir(name))
    var $p = name
    while $p.size > 1 and $p.endsWith("/"): $p = $p[:-2]
    if Path($p).isDir: return
    parent = dirname($p)
    if parent != "" and parent != $p and parent != ".": mkdir(parent, parents=true)
    if not Path($p).isDir: effect(["mkdir", $p], -> _io_mkdir($p))

# Task.sleep(seconds), here as the io task keeps the timers; its doc is in src/natives/tasks.rs
_install(Task, "sleep", (s(=null) ->
    if not isNumber(s): throw "Task.sleep: expected a number of seconds"
    _io.wait(s)
    null
))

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
    #. module
    #. pid: the number the system knows this program by
    pid = (-> effect(["pid"], -> _io_getpid()))
    #. chdir(path): change the current directory
    chdir = _io_chdir
    mkdir = mkdir
    readlink = (name, otherwise(=null) -> effect(["readlink", name, otherwise], -> _io_readlink(name, otherwise)))
    #. getenv(name): the value of an environment variable, or null
    getenv = (name -> effect(["getenv", name], -> _io_getenv(name)))
    #. procname: the name of this program, as the system lists it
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

        ioloop

        #. stdin: the input of the program, a `Stream`: `io.stdin.readLine` reads a line that is typed
        #. stdout: the output of the program, a `Stream`; `print` writes there
        #. stderr: the error output of the program, a `Stream`
        #. stdin.readPassword: read a line that is typed, without showing it on the screen
        stdin, stdout, stderr
    }
}

