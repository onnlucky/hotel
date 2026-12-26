echoing = c ->
    loop:
        l = c.readLine
        if l == null: break
        c.write(l, "\n")
    c.close
serving = server ->
    loop:
        c = server.accept
        if not c: return null
        !echoing(c)
n = Number(args[1])
server = io.Socket.listen(null, host="127.0.0.1")
!serving(server)
t0 = time()
conns = List.mutable
1.to(n): i -> conns.add(io.Socket.open("127.0.0.1", server.port))
t1 = time()
5.times: Task.waitAll(conns.map(c -> !(c.write("hello\n"); assert c.readLine == "hello")))
t2 = time()
conns.each: c -> c.close
print "connect $(t1 - t0) rounds $(t2 - t1) close $(time() - t2)"
server.close
