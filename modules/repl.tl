# hotel repl
# example: io.Socket.listen(2222).serve: c -> repl.run(c)

run = stream ->
    var env = true # the last line that ran, the next goes on with its names
    session = latelink.Session({})
    while not stream.readClosed:
        stream.write "> "
        catch: e -> stream.write("error: $(e.toString)\n")
        nl = stream.find("\n")
        if not nl: return
        res, frame = session.run(stream.readString(nl), env)
        env = frame
        if not frame.allStored and isDefined(res) and res != null: stream.write(toString(res), "\n")

{{ run }}

