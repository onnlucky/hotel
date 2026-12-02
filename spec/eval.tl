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
    f2 = "m = HashMap.new; m[\"k\"] = 2".eval(frame=f1, {})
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

test "debugger":
    debugger = Debugger.new
    task = Task.new
    debugger.attach(task)
    task.run(-> 1 + 2)
    var upto = 0
    10.times: n ->
        op = debugger.step
        if not op: break
        upto = n
    assert upto >= 5
    assert task.value == 3

