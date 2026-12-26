server = io.Socket.listen(null, host="127.0.0.1")
s = !server.accept
c = io.Socket.open("127.0.0.1", server.port)
a = !try(c.readLine, "error")
b = !try(c.read(10), "error")
Task.sleep(0.01)
c.close
print a.value
print b.value
