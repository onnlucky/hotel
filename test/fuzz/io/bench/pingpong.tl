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
server = io.Socket.listen(null, host="127.0.0.1")
!serving(server)
s = io.Socket.open("127.0.0.1", server.port)
50000.times: (s.write("ping\n"); s.readLine)
s.close
server.close
