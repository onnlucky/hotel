test = "hello world"
assert String(zlib.inflate(zlib.deflate(Bytes("hello world"), 9))) == "hello world"
assert String(zlib.inflate(zlib.deflate(Bytes("hello world"), 9, true), true)) == "hello world"

data = io.File("../../src/vm.rs").read
assert data.size > zlib.deflate(data).size
assert data.size > zlib.deflate(data, -1, true).size
