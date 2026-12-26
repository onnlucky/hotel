var n = 0
io.File("lines.txt").readString.split("\n", keepempty=false).each: l -> n += l.size
print n
