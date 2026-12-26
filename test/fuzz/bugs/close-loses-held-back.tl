# close loses what `buffer` held back when another task waits in line to write: writer_last in
# src/natives/files.rs takes "somebody has the lock of wbuf" for "somebody is in the middle of a write", and
# drops it without an error. Expected: the reader gets END, or close throws
# main's END is accepted and close is called with nobody writing any more; nobody gets an error
srv = io.Socket.listen(null)
r = !(c = srv.accept; Task.sleep(0.3); c.read)
out = io.Socket.open("127.0.0.1", srv.port)
out.write("a".times(3000000))
out.buffer
out.write("HELD")
x = !out.flush
Task.sleep(0.02)
out.buffer
m = !(out.write("END"); out.close)
Task.yield
z = !out.write("Z")
print "flush", x.value, "write END + close", m.value, "write Z", try(z.value, "throws")
b = r.value
print "got", b.size, String(b[-9:])
