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

test "io.mkdir with parents=true creates nested directories and is idempotent":
    base = io.shell("mktemp -d").trim
    nested = "$base/a/b/c"
    io.mkdir(nested, parents=true)
    assert io.Path(nested).isDir
    io.mkdir("$nested/", parents=true)
    assert io.Path(nested).isDir
    io.Path("$base/a/b/c").delete
    io.Path("$base/a/b").delete
    io.Path("$base/a").delete
    io.Path(base).delete

test "a Path, File and Dir print as the code that makes them":
    p = io.Path("a \"b\".txt")
    assert p.toString == "io.Path(\"a \\\"b\\\".txt\")", p.toString
    assert "$p" == p.toString and toString([p]) == "[$p]"
    assert io.Path(".").toString == "io.Path(\".\")" and "$(p.toString.eval.name)" == p.name
    p.exists # what it looked up does not show
    assert not "$p".find("_stat")
    assert "$(io.File("x")) $(io.Dir("y"))" == "io.File(\"x\") io.Dir(\"y\")"
