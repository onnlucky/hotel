io.File("small").write("abc")
f = io.File("small").open(readonly=true)
print f.read(10)
