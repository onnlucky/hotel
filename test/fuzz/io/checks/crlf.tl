io.File("small").write("a\r\nb\n\nc")
f = io.File("small").open(readonly=true)
print [f.readLine, f.readLine, f.readLine, f.readLine, f.readLine]
