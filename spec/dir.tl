test "each closes the directory once it read it all":
    d = _Dir_open("spec")
    var n = 0
    d.each: name -> n += 1
    assert n > 2
    assert d.read == null

test "close, also twice, then read gives null":
    d = _Dir_open("spec")
    assert isString(d.read)
    d.close
    d.close
    assert d.read == null
    var n = 0
    d.each: name -> n += 1
    assert n == 0

test "listing a directory many times does not run out of file descriptors":
    var n = 0
    1000.times: io.Dir("spec").each: name -> n += 1
    assert n >= 1000
