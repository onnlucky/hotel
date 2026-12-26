server = http.listen(null, host="127.0.0.1")
handle = r ->
    ws = r.upgrade(http.WebSocket)
    loop:
        m = ws.read
        if m == null: break
        ws.write("echo $m")
!server.serve(handle)
c = io.Socket.open("127.0.0.1", server.port)
c.write("GET / HTTP/1.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: abc\r\n\r\n")
print c.find("\r\n\r\n")
c.close
Task.sleep(0.5)
print "after sleep"
server.close
