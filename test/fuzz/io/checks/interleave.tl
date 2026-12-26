# 200 tasks each copying a file by parts, at once
data = "0123456789abcdef".times(20000)
io.File("src").write(data)
copy = i ->
    a = io.File("src").open(readonly=true)
    b = io.File("dst$(i % 20)-$i").open(create=true, truncate=true)
    buf = Buffer.new
    loop:
        if a.readInto(buf) == 0: break
        b.write(buf)
    b.close
    s = io.File("dst$(i % 20)-$i").readString
    assert s == data, i, s.size
    io.Path("dst$(i % 20)-$i").unlink
Task.waitAll(List.fill(200): i -> !copy(i))
print "ok"
