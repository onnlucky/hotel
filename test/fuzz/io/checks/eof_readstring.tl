io.File("small").write("abc")
print io.File("small").open(readonly=true).readString(10)
