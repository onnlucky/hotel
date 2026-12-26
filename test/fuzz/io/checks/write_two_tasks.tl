server = io.Socket.listen(null, host="127.0.0.1")
s = !(server.accept.readString)
c = io.Socket.open("127.0.0.1", server.port)
Task.waitAll(List.fill(200): i -> !c.write("$i:".times(5000), "\n"))
c.close
ls = s.value.split("\n", keepempty=false)
print ls.size, ls.all(l -> l.split(":", keepempty=false).toSet.size == 1)
