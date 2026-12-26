server = io.Socket.listen(null, host="127.0.0.1")
s = !server.accept
c = io.Socket.open("127.0.0.1", server.port)
a = !c.readLine
Task.sleep(0.01)
a.abort
Task.sleep(0.01)
s.value.write("one\ntwo\n")
print c.readLine
print c.readLine
