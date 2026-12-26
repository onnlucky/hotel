f = io.File("/dev/zero").open(readonly=true)
print f.read(1000000).size
f.close
print io.File("/dev/null").read
print io.File("/dev/null").write("x")
f = io.File("/dev/urandom").open(readonly=true)
print f.read(10).size
