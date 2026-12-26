out = Buffer.new
print = -> out.write(args.map(a -> toString(a)).join(" "), "\n"); null

var frame = true
runcode = code ->
    catch: e -> print "error: $(toString(e))"
    current = code.eval(frame=frame, {{print}})
    res = current.run
    frame = current
    if not frame.allStored and isDefined(res) and res != null: print(toString(res))

# storing values doesn't output anything
runcode "var x = 10"
runcode "foo = -> print x"
runcode "foo()"
runcode "x = 42"
runcode "foo()"

test "output":
    assert out.readString == "10\n42\n"

test "frame.get":
    assert frame.size == 2
    assert frame[1] == 42
    assert isFunction(frame[2])

    value, name, type, pos = frame.get(1)
    assert value == 42
    assert name == "x"
    assert type == "var"
    assert pos == null or isNumber(pos)

    assert frame[2].name == "foo"

test "frame.locals":
    locals = frame.locals
    assert isObject(locals)
    assert locals.x == 42
    assert isFunction(Object.get(locals, "foo"))
    assert Object.keys(locals).size == 2

    f1 = "a = 1".eval(frame=true, {})
    f1.run
    f2 = "m = Map.mutable; m[\"k\"] = 2".eval(frame=f1, {})
    f2.run
    assert f2.locals.a == 1
    assert f2.locals.m["k"] == 2
    assert Object.keys("1 + 1".eval(frame=true, {}).locals).size == 0

# TODO better test this at some core semantics test
test "frame.get undefined is all undefined":
    value, name, type, pos, foobar = frame.get(100)
    assert isUndefined(value)
    assert isUndefined(name)
    assert isUndefined(type)
    assert isUndefined(pos)
    assert isUndefined(foobar)

test "reading a local whose assignment threw gives null":
    f = "p = (throw \"no\")".eval(frame=true, {})
    assert try(f.run, "threw") == "threw"
    g = "p".eval(frame=f, {})
    assert g.run == null
    h = "q = (-> p)".eval(frame=f, {})
    h.run
    assert "q()".eval(frame=h, {}).run == null

test "code that continues from a frame is not larger when that has many names":
    first = (1.to(1000).map(i -> "x$i = $i").join("\n") + "\nvar n = 1").eval(frame=true)
    first.run
    code = compiler.compile("y = x7 + x1000; n += y; x7 = 5; f = -> x7 + x8", null, link=first)
    assert code.size < 500
    next = compiler.load(code, link=first, _env).frame(link=first)
    next.run
    assert next.size == 1004
    _, name, type = next.get(1001)
    assert toString(name) == "n" and type == "var"
    last = "[n, y, x7, x8, f()]".eval(frame=next)
    assert last.run == [1008, 1007, 5, 8, 13]

test "code that continues from a frame does not load without it":
    first = "x = 1; y = 2".eval(frame=true)
    first.run
    code = compiler.compile("x + y", null, link=first)
    assert not try(compiler.load(code, _env), null)
    assert not try(compiler.load(code, link="x = 1".eval(frame=true), _env), null)
    assert compiler.load(code, link=first, _env).frame(link=first).run == 3

# run each code on top of the ones before it, gives the last frame
frames = codes ->
    var last = true
    codes.each: code ->
        last = code.eval(frame=last, {})
        last.run
    last

test "frames share the names before them":
    f = frames(["a = 1; var n = 1", "1 + a", "f = -> n += a", "a = 2", "b = a + n"])
    assert f.size == 5
    assert 1.to(5).map(i -> (_, name = f.get(i); toString(name))) == ["a", "n", "f", "a", "b"]
    assert 1.to(5).map(i -> (_, _, type = f.get(i); type)) == [null, "var", null, null, null]
    assert "f(); f(); [n, a, b]".eval(frame=f).run == [3, 2, 3]
    assert f[2] == 3
    assert f.locals.a == 1 and f.locals.n == 3 and f.locals.b == 3

test "two codes continue from the same frame":
    f = frames(["var n = 1", "x = 1"])
    g = "x = 2; n += 1".eval(frame=f, {})
    h = "y = 3; n += 1".eval(frame=f, {})
    g.run
    h.run
    assert "[n, x]".eval(frame=g).run == [3, 2]
    assert "[n, x, y]".eval(frame=h).run == [3, 1, 3]
    assert g.size == 3 and h.size == 3 and f.size == 2

test "a function in a later frame sets a var with one of several results":
    f = frames(["var a = 1; var b = 2", "two = -> return 3, 4", "set = -> a, b = two()", "set()"])
    assert "[a, b]".eval(frame=f).run == [3, 4]

test "an error in a later frame knows the names before it":
    f = frames(["banana = 5", "var n = 1", "n = 2"])
    e = (catch: e -> e
         "x = n; bananna".eval(frame=f, _env).run)
    assert toString(e).find("did you mean 'banana'"), e
    locals = e.stack.frame(1).locals
    assert [locals["banana"], locals["n"], locals["x"]] == [5, 2, 2]
