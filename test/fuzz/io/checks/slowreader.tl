# a writer of 200 MB against a reader that does not read: memory must stay bounded
server = io.Socket.listen(null, host="127.0.0.1")
a = !server.accept
c = io.Socket.open("127.0.0.1", server.port)
s = a.value
chunk = "x".times(1_000_000).toBytes
n = Var.new(0)
t = !(200.times: (c.write(chunk); n.set(n.get + 1)))
Task.sleep(0.5)
print "written while not read: $(n.get < 20)"
got = !s.read
t.value
c.close
print got.value.size
