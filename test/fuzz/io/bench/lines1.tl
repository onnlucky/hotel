f = io.File("lines.txt").open(readonly=true)
var n = 0
loop:
    l = f.readLine
    if l == null: break
    n += l.size
print n
