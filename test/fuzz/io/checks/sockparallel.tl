# 50 connections pushing 10 MB each at once
server = io.Socket.listen(null, host="127.0.0.1")
chunk = "x".times(100_000).toBytes
total = Var.new(0)
counting = c ->
    b = Buffer.new
    var n = 0
    loop:
        len = c.readInto(b)
        b.clear
        if len == 0: break
        n += len
    n
srv = !(1.to(50).map(i -> (c = server.accept; !counting(c))))
pushing = ->
    c = io.Socket.open("127.0.0.1", server.port)
    100.times: c.write(chunk)
    c.close
Task.waitAll(List.fill(50): i -> !pushing())
print Task.waitAll(srv.value).sum
