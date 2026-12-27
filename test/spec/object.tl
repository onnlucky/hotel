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
    no_abcz = Object.del(orig, "a", "b", null, "c", false, "z")
    assert no_abcz == {d=40,e=50}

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
    mutable class P(x, var n(=0)):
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
    kept = List.mutable
    env = {keep=(v -> kept.add(v))}
    compile = tree -> compiler.load(compiler.compile(source, tree, buffer=true), env, _env).frame.run
    f = compile(peek(compiler.parse(source)))
    assert f(4) == true and f(3) == false
    assert isFunction(kept[1])
    # a plain read closes even at once: odd is not known to it
    g = compile(compiler.parse(source))
    assert try(g(4), "not known") == "not known"

test "Object.inherit keeps the first object's class and overrides other fields":
    c1 = {tag="first"}
    c2 = {tag="second"}
    o = Object.inherit({class=c1, a=1, b=2}, {class=c2, b=20, c=30}, {c=300, d=4})
    assert o.class == c1 and o.a == 1 and o.b == 20 and o.c == 300 and o.d == 4

test "Object.set, Object.merge and Object.inherit scale linearly on large objects":
    ma = Map.mutable
    mb = Map.mutable
    1.to(2500): i ->
        ma["a_$i"] = i
        mb["b_$i"] = i
        if i <= 500: mb["a_$i"] = i * 10
    a = ma.toObject
    b = mb.toObject
    start = time()
    s = Object.set(a, b)
    m = Object.merge(a, b)
    inh = Object.inherit(a, b)
    took = time() - start
    assert Object.size(s) == 5000 and s.a_1 == 10 and s.a_600 == 600 and s.b_2500 == 2500
    assert m == s and inh == s
    assert took < 0.1, "Object.set/merge/inherit took $(took)s for 2500-key objects (expected < 0.1s)"

test "Object.merge rejects excessively deep nesting without overflowing stack":
    var a = {v=1}
    var b = {v=2}
    1100.times:
        a = {n=a}
        b = {n=b}
    assert try(Object.merge(a, b), "too-deep") == "too-deep"
