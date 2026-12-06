test "objects compare equal if structurally equal":
    assert {} == {}
    assert {a=10,b=10} == {b=10,a=10}

test "objects are hashable, if all values are hashable":
    h1 = Object.hash({a=42})
    h2 = Object.hash({a=42,b=100})
    h3 = Object.hash({a=42,b=100,c=1000})
    h4 = Object.hash(Object.set({}, {b=100}, {a=42}))
    assert h1 != h2
    assert h2 != h3
    assert h4 == h2

test "objects are not hashable, if they contain a non hashable value":
    var haderror = false
    (
        catch: e -> haderror = true
        Object.hash({a=(->null)})
    )
    assert haderror

test "Object.set takes all keys, and returns an object with those keys, and their last defining value":
    o = Object.set({a=42}, {b=100}, {a=200})
    assert o.a == 200
    assert o.b == 100
    assert Object.size(o) == 2

test "Object.set also takes (key, value) pairs":
    o = Object.set({a=42}, "b", 100, {a=200}, "z", 300)
    assert o.a == 200
    assert o.b == 100
    assert o.z == 300
    assert Object.size(o) == 3

test "Object.merge is like Object.set, but recursively merges keys mapping to objects":
    res = Object.merge({a=1,b={x=2}},{a=10,b={y=3}})
    assert res == {a=10,b={x=2,y=3}}

    # setting of the same testcase does not recurse into b
    res = Object.set({a=1,b={x=2}},{a=10,b={y=3}})
    assert res == {a=10,b={y=3}}

test "we can delete from using Object.del":
    assert Object.del({a=10}, "a") == {}

# TODO del should support io lists
test "Object.del ignores falsy values":
    orig = {a=10,b=20,c=30,d=40,z=100,e=50}
    no_abcz = Object.del(orig, "a", "b", null, "c", [][1], false, "z") # [][1] returns undefined
    assert no_abcz == {d=40,e=50}

# the live editor traces functions and blocks with these, see modules/live/server.tl
test "_trace_enter keeps the first three and the last three runs":
    state = Array.new([null, null])
    assert _trace_enter(state, 1) == null # not tracing
    runs = HashMap.new
    state[2] = runs
    8.times: i ->
        run = _trace_enter(state, 7)
        assert _trace_value(run, 3, i * 10) == i * 10
        inner = _trace_enter(run, 8)
        _trace_value(inner, 4, i)
    r = runs[7]
    assert r[1] == 8
    assert r[2][1][3] == 10 and r[3][1][3] == 20 and r[4][1][3] == 30
    assert r[5][1][3] == 60 and r[6][1][3] == 70 and r[7][1][3] == 80
    assert r[7][2][8][1] == 1 and r[7][2][8][7][1][4] == 8
    # runs are numbered as they start, over all bodies: outer, inner, outer, inner, ...
    assert r[7][7] == _trace_seq() - 1 and r[7][2][8][7][7] == _trace_seq()
    assert r[6][7] == r[7][7] - 2

test "_trace_trap stops a task where a run starts, past its catch handlers":
    state = Array.new([null, HashMap.new])
    f = -> _trace_enter(state, 7)
    _trace_trap([[7, 3]])
    t = Task.new
    t.run(->
        catch: e -> "caught"
        5.times: f()
        "not trapped"
    )
    assert try(t.value, "trapped") == "trapped" # the task waiting for it can catch it
    run = _trace_trapped()
    assert run[3] == 3 and state[2][7][1] == 3
    assert _trace_trapped() == null
    _trace_trap(null)

test "a function's code compiled again runs in the scope of the old one":
    m = compiler.load("k = 10\ng = x, y ->\n    x * k + y\ng", _env)
    g = m.frame.run
    code = _module_code_at(m.module, 11) # where `x, y ->` starts
    assert code
    m2 = compiler.load("k = 1\ng = x, y ->\n    x * k - y\ng", _env)
    h = _closure_with_code(g, _module_code_at(m2.module, 10))
    argsOf = -> args
    assert _call_with_args(h, argsOf(3, 4)) == 26 # the k of g: 3 * 10 - 4

test "_trace_value records undefined as -point":
    run = Array.new([HashMap.new, null])
    assert isUndefined(_trace_value(run, 5, [1][5])) # out of range: undefined
    assert run[1][-5] == true
    assert _trace_value(null, 5, 1) == 1
