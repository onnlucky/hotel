server = io.Socket.listen(null, host="127.0.0.1")
t = !(server.accept.close)
c = io.Socket.open("127.0.0.1", server.port)
t.value
catch: e -> print "an error"
100.times: (c.write("x".times(100000)); Task.sleep(0.001))
print "no error"
