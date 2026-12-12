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

test "objects holding a value that compares by identity hash it by identity":
    f = -> null
    assert Object.hash({a=f}) == Object.hash({a=f})
    assert Set({a=f}, {a=f}).size == 1
    assert Set({a=f}, {a=(-> null)}).size == 2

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

test "a constructor runs again on a new object":
    class P(x, var n(=0)):
        y = x + 1
        throw "stop" if x == 2
    t = Task.new
    t.run: P(2)
    assert try(t.value, "stopped") == "stopped"
    f = t.errorStack.frame(1) # the constructor, its args the class and this
    ctor = Object.get(f, "fn")
    t2 = Task.new
    t2.run: _call_with_args(ctor, f.args)
    again = (catch: e -> return "$e"
             t2.value)
    assert again.find("P.x is already set")
    fresh = _constructor_args(f.args)
    assert not _same(fresh.this, f.args.this) and fresh[1] == f.args[1] and fresh[2] == 2
    assert try(_call_with_args(ctor, fresh), "stopped") == "stopped" # it got to the throw
    argsOf = -> args
    plain = argsOf(1, 2)
    assert _same(_constructor_args(plain), plain) # not a constructor's

# compile source with its local `t` named `.t`, as the live editor names the run of a body
tracedCode = source, env ->
    rename = x ->
        { isList(x) }: return x.map(rename).toList
        { isObject(x) }:
            if x?type == "local" and x?name == "t": return Object.set(x, {name=".t"})
            var $o = x
            Object.each(x): k, v -> if isList(v) or isObject(v): $o = Object.set($o, k, rename(v))
            return $o
        {}: return x
    buf = compiler.compile(source, rename(compiler.parse(source)), buffer=true)
    compiler.load(buf, env, _env).frame.run

test "an error that unwinds a traced run is recorded in it where it was at":
    state = Array.new([null, HashMap.new])
    env = {enter=_trace_enter, state=state}
    f = tracedCode("f = n ->\n    t = enter(state, 7)\n    if n > 3: throw \"big: \$n\"\n    n\nf", env)
    g = tracedCode("g = n ->\n    t = enter(state, 8)\n    f(n) + 1\ng", Object.set(env, {f=f}))
    assert [1, 5, 2, 3, 4].map(n -> try(g(n), 0)) == [2, 0, 3, 4, 0]
    fruns = state[2][7]
    grun = state[2][8][2] # (its first run, n = 1)
    # the runs that threw are kept besides the first and last three
    assert fruns[1] == 5 and fruns[8].keys == [|2, 5|]
    # [error, origin] by the offset of the call each was at: thrown in f, passed on by g
    e = fruns[8][2][9]
    assert e.size == 1 and e.values.first == ["big: 5", true]
    assert state[2][8][8][2][9].values.first == ["big: 5", false]
    # a run that did not throw has none
    assert fruns[2][9] == null and grun[9] == null

test "break and continue are not recorded as errors":
    state = Array.new([null, HashMap.new])
    f = tracedCode("f = ->\n    [1, 2, 3].each: x ->\n        t = enter(state, 9)\n        if x == 1: continue\n        break\n    1\nf", {enter=_trace_enter, state=state})
    assert f() == 1
    runs = state[2][9]
    assert runs[1] == 2 and runs[2][9] == null and runs[3][9] == null

test "_trace_value records undefined as -point":
    run = Array.new([HashMap.new, null])
    assert isUndefined(_trace_value(run, 5, [1][5])) # out of range: undefined
    assert run[1][-5] == true
    assert _trace_value(null, 5, 1) == 1

# a function defined in a body is compiled at the first read of its name, so it sees the names
# defined until then: functions that call each other need no "let rec"
test "functions in a body may call those defined after them":
    f = n ->
        even = x -> x == 0 or odd(x - 1)
        odd = x -> x != 0 and even(x - 1)
        [even(n), odd(n)]
    assert f(4) == [true, false] and f(3) == [false, true]

# the live editor keeps the value of such a function right after it is defined, with a peek ref:
# that read leaves the function open, so it still sees the functions defined after it
test "a peek ref reads a function without closing it":
    source = "f = n ->\n    even = x -> x == 0 or odd(x - 1)\n    keep(even)\n    odd = x -> x != 0 and even(x - 1)\n    even(n)\nf"
    peek = x ->
        { isList(x) }: return x.map(peek).toList
        { isObject(x) }:
            if x?type == "call" and x.target?type == "ref" and x.target.name == "keep":
                return Object.set(x, {args=x.args.map(a -> {v=Object.set(a.v, {peek=true})}).toList})
            var $o = x
            Object.each(x): k, v -> if isList(v) or isObject(v): $o = Object.set($o, k, peek(v))
            return $o
        {}: return x
    kept = Array.new
    env = {keep=(v -> kept.add(v))}
    compile = tree -> compiler.load(compiler.compile(source, tree, buffer=true), env, _env).frame.run
    f = compile(peek(compiler.parse(source)))
    assert f(4) == true and f(3) == false
    assert isFunction(kept[1])
    # a plain read closes even at once: odd is not known to it
    g = compile(compiler.parse(source))
    assert try(g(4), "not known") == "not known"
