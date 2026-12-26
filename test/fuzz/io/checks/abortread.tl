server = io.Socket.listen(null, host="127.0.0.1")
t = !server.accept
Task.sleep(0.01)
t.abort
print "main done, should exit"
