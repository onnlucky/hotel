server = io.Socket.listen(null, host="127.0.0.1")
t = !(c = server.accept; var n = 0; b = Buffer.new; loop: (len = c.readInto(b); b.clear; if len == 0: break; n += len); n)
s = io.Socket.open("127.0.0.1", server.port)
chunk = "x".times(1_000_000).toBytes
500.times: s.write(chunk)
s.close
print t.value
