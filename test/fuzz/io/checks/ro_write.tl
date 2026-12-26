io.File("small").write("abc")
f = io.File("small").open(readonly=true)
print try((f.write("xyz"); f.close; "no error"), "an error")
print io.File("small").readString
