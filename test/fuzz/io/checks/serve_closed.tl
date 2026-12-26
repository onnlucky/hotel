# serve ends when the server is closed, and does not go on with null
server = io.Socket.listen(null, host="127.0.0.1")
t = !(server.serve: c -> print "got $c"; Task.sleep(0.01))
Task.sleep(0.05)
server.close
t.value
print "end"
