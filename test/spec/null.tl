# null and undefined
# undefined: no value is possible here (an index past the end, a key a map does not have)
# null: there could be a value here, but there is none now (`var x`, a slot a MutableList grew
# past, a guard with no branch taken)
# null is a value like any other, but no number: arithmetic with it throws
# undefined is no value at all: a function may keep it in its locals and return it, operators pass
# it on, == compares it, a condition takes it as false, and everything else that needs it throws,
# saying where it came from

# the message of the error e throws, or "no error"
errorOf = &e ->
    catch: err -> return err.msg
    e()
    "no error"

throws = &e -> errorOf(e()) != "no error"

# true when the block throws
fails = ->
    catch: e -> return true
    args.block
    false

test "undefined is what has no value possible":
    assert isUndefined(undefined)
    assert isUndefined([1, 2][3]) and isUndefined([1, 2][-3])
    assert isUndefined([1, 2].get(3))
    assert isUndefined(List.mutable(1, 2)[3])
    assert isUndefined("ab"[3])
    assert isUndefined(Bytes(1)[2])
    assert isUndefined([a=1]["b"]) and isUndefined([a=1].get("b"))
    assert isUndefined(Map.mutable(a=1)["b"])
    assert isUndefined([].max) and isUndefined([=].min)

test "null is what has no value now":
    assert isNull(null) and not isUndefined(null)
    var x
    assert isNull(x)
    xs = List.mutable(1)
    xs[3] = 3
    assert isNull(xs[2]) and xs.toList == [1, null, 3]
    v = { false }: 1
    assert isNull(v)
    mutable class P(var a(=null))
    assert isNull(P().a)

test "an argument a call did not give is undefined, saying so":
    f = a -> a
    assert isUndefined(f())
    e0 = (catch: e -> return e
          f().abs)
    assert e0.msg == "undefined has no 'abs' (undefined: missing argument 'a')"
    # an optional parameter says so with a default
    opt = a(=null) -> a
    assert isNull(opt())
    class C(i)
    assert errorOf(C()) == "C.i cannot be undefined (undefined: missing argument 'i')"
    g = -> args["missing"]
    h = -> args[3]
    assert isUndefined(g()) and isUndefined(h(1))
    k = -> args.get("missing", null)
    assert isNull(k())
    e = (catch: e -> return e
         g().abs)
    assert e.msg == "undefined has no 'abs' (undefined: missing argument 'missing')"
    e2 = (catch: e -> return e
          h(1).abs)
    assert e2.msg == "undefined has no 'abs' (undefined: missing argument 3)"

test "a function takes undefined in arguments it only has in args":
    u = [][1]
    count = -> args.size
    assert count(u, 1) == 2
    first = a -> args[2]
    assert isUndefined(first(1, u))
    assert try(first(u), "threw") == "threw"

test "get with a default gives the default where there is no value":
    assert [1, 2].get(3, 0) == 0
    assert [a=1].get("b", 0) == 0
    assert Map.mutable(default=0)["b"] == 0

test "a function keeps undefined in its locals and returns it":
    f = k ->
        x = [a=1][k]
        var y = x
        y
    assert isUndefined(f("b"))
    # a block may store it in a var of the function it is part of
    g = ->
        var v = 1
        [1].each: e -> v = [][1]
        v
    assert isUndefined(g())

test "a var of a function that is no longer running cannot hold undefined":
    mk = ->
        var v = 1
        (-> v = [][1])
    set = mk()
    assert errorOf(set()) == "cannot store undefined in a var of a function that is not running"

test "operators pass undefined on, the left one when both are":
    u = [][1]
    assert isUndefined(u + 1) and isUndefined(1 + u) and isUndefined(u * 2) and isUndefined(2 / u)
    assert isUndefined(u // 2) and isUndefined(u % 2) and isUndefined(2 ** u) and isUndefined(-u)
    assert isUndefined(u & 1) and isUndefined(1 << u) and isUndefined(~u)
    assert isUndefined(u + [1]) and isUndefined(u + Bytes(1)) and isUndefined(u + null)
    # the left one when both are: its origin is that of the left one
    fromA = -> [][1]
    fromB = -> [a=1]["b"]
    e = (catch: e -> return e
         w = fromB() + fromA()
         w.abs)
    _, fn = e.origin.get(1)
    assert fn == "fromB"
    # a function is no operator
    assert throws(sqrt(u)) and throws(sin(u))

test "a String joins null and undefined as interpolation writes them":
    assert "a" + null == "anull" and null + "a" == "nulla"
    assert "a" + undefined == "aundefined" and undefined + "b" == "undefinedb"
    n = null
    assert "n is $n" == "n is null" and "$(undefined)" == "undefined"
    assert repr(null) == "null" and repr(undefined) == "undefined"
    assert toString(undefined) == "undefined"

test "== compares undefined: any two are equal":
    u = [][1]
    v = [a=1]["b"]
    assert u == v and u == undefined and undefined == undefined
    assert not (u != v) and u != null and u != 0 and u != false
    assert null == null and not (null != null) and null != undefined
    assert null != 0 and null != false and null != "" and null != []

test "comparing undefined, or values that do not compare, throws":
    u = [][1]
    assert throws(u < 1) and throws(1 <= u) and throws(u > u) and throws(u >= 1)
    assert errorOf(u < 1) == "cannot compare undefined < 1 (undefined: no index 1, the list is empty)"
    assert errorOf(undefined < 1) == "cannot compare undefined < 1"
    assert throws(null < 1) and throws("a" < 1)

test "a condition takes undefined as false":
    u = [][1]
    m = [a=1]
    assert if(u, 1, 2) == 2
    var $v = 0
    if m["b"]: $v = 1
    else if m["c"]: $v = 2
    else: $v = 3
    assert $v == 3
    g = { u }: 1
        {   }: 2
    assert g == 2
    var $n = 0
    while [1, 2, 3][$n + 1]: $n += 1
    assert $n == 3
    assert not u and (u xor true) == true and bool(u, 1, 2) == 2
    var $w = 0
    $w = 1 unless m["b"]
    assert $w == 1
    f = a, b -> if(b, "b", "no b")
    assert f(1) == "no b"
    # a predicate may give undefined, it is false
    assert [1, 2, 3].filter(x -> m.get("$x")) == [] and not [1, 2].any(x -> m.get("z"))
    assert [1, 2].count(x -> [5][x]) == 1 and not [1, 2].all(x -> [5][x])
    assert [a=1, b=2].filter(k, v -> [5][v]).keys == [|"a"|]
    # assert does not: it throws, saying where the undefined came from
    e0 = (catch: e -> return e
          assert(u))
    assert e0.msg == "Assertion Failed: u (undefined: no index 1, the list is empty)" and isDefined(e0.origin)

test "and and or take undefined: and passes it on, or gives its other side":
    u = [][1]
    assert (u or 1) == 1 and isUndefined(u and 1) and isUndefined(true and u)
    assert (null or 1) == 1 and isNull(null and 1)
    assert (null xor true) == true and bool(null, 1, 2) == 2

test "a function given undefined throws, unless it takes it":
    u = [][1]
    f = x -> 1
    assert errorOf(f(u)) == "cannot pass undefined to 'f' (undefined: no index 1, the list is empty)"
    assert throws("abc".find(u)) and throws([1].map(u))
    # a lazy argument, or one with undefined as its default, takes it
    lazy = &x -> isUndefined(x())
    opt = x(=undefined) -> isUndefined(x)
    assert lazy(u) and opt(u)
    assert isUndefined(u) and not isDefined(u) and not isNumber(u) and repr(u) == "undefined"

test "undefined cannot be stored":
    u = [][1]
    assert throws([u]) and throws([a=u]) and throws({x=u}) and throws([|u|])
    assert throws(List.mutable.add(u))
    m = Map.mutable
    assert(fails: m["a"] = u)
    class P(x)
    assert throws(P(u))

test "an error caused by undefined tells where it came from":
    lookup = k -> [a=1][k]
    get = -> lookup("b")
    e = (catch: e -> return e
         get().abs)
    assert e.msg == "undefined has no 'abs' (undefined: no key \"b\" in the map)"
    _, fn, line = e.origin.get(1)
    _, fn2 = e.origin.get(2)
    assert fn == "lookup" and fn2 == "get"
    # an undefined passed on by an operator keeps its origin
    e2 = (catch: e -> return e
          x = get() + 1
          [x])
    assert e2.msg == "cannot pass undefined to '__list' (undefined: no key \"b\" in the map)"
    _, fn3 = e2.origin.get(1)
    assert fn3 == "lookup"

test "an undefined knows why there is no value":
    why = x(=undefined) ->
        text, _ = _undefined_cause(x)
        text
    xs = [1, 2, 3]
    assert why(xs[0]) == "no index 0, a list starts at 1" and why(xs.mutable[0]) == why(xs[0])
    assert why(xs[4]) == "no index 4, the list has 3 elements" and why(xs[-4]) == "no index -4, the list has 3 elements"
    assert why([5][2]) == "no index 2, the list has 1 element" and why([][1]) == "no index 1, the list is empty"
    assert why(xs["a"]) == "no index \"a\", a list is indexed by a number"
    assert why("abc"[7]) == "no index 7, the string has 3 characters" and why(Bytes(1)[2]) == "no index 2, the Bytes has 1 byte"
    assert why(Regex("(a)").match("a")[2]) == "no index 2, the match has 1 group"
    assert why([a=1]["zoe"]) == "no key \"zoe\" in the map" and why(Map.mutable[[1, 2]]) == "no key [1, 2] in the map"
    assert why(Map.mutable[List.mutable]) == "no such key in the map"
    assert why([].max) == "the list is empty" and why([||].min) == "the set is empty" and why([=].first) == "the map is empty"
    assert why([].mean) == "there are no elements" and why(List.mutable.pop) == "the list is empty"
    assert why(Object.get({x=1}, "y")) == "no field 'y' in the object"
    # it stays with it, also passed on by an operator
    x = xs[0] + 1
    assert why(x) == "no index 0, a list starts at 1"
    # one made on purpose has none, nor has a value
    assert isNull(_undefined_cause(undefined)) and isNull(_undefined_cause(null)) and isNull(_undefined_cause(3))

test "a task gives undefined with where it came from":
    t = !([a=1]["b"])
    v = t.value
    assert isUndefined(v)
    e = (catch: e -> return e
         v.abs)
    assert e.origin.size >= 1

test "null in arithmetic throws":
    v = null
    assert throws(v + 1) and throws(1 + v)
    assert throws(v - 1) and throws(1 - v)
    assert throws(v * 2) and throws(2 * v)
    assert throws(v / 2) and throws(2 / v)
    assert throws(v // 2) and throws(2 // v)
    assert throws(v /. 2) and throws(2 /. v)
    assert throws(v % 2) and throws(2 % v)
    assert throws(v ** 2) and throws(2 ** v)
    assert throws(v + 1.5) and throws(1.5f * v)
    assert throws(-v)
    assert throws(sqrt(v))
    assert throws(sin(v)) and throws(atan2(v, 1))

test "bit operators take numbers only":
    v = null
    assert throws(v & 1) and throws(1 & v)
    assert throws(v | 1) and throws(1 | v)
    assert throws(v ^ 1) and throws(1 ^ v)
    assert throws(v << 1) and throws(1 << v)
    assert throws(v >> 1) and throws(1 >> v)
    assert throws(v >>> 1) and throws(1 >>> v)
    assert throws(~v)

test "the error names the operator and both sides":
    assert errorOf(null + 1) == "'+' is not an operator for: null and 1"
    assert errorOf(2 * null) == "'*' is not an operator for: 2 and null"
    assert errorOf(-null) == "'-' is not an operator for: null"

test "null is no value to a List or itself, but adds nothing to Bytes":
    v = null
    assert throws(v + [1]) and throws([1] + v)
    assert v + Bytes(1) == Bytes(1) and Bytes(1) + v == Bytes(1)
    assert throws(v + v) and throws(v - v) and throws(v * v) and throws(v ** v)
    assert throws(v / v) and throws(v // v) and throws(v % v)

test "op-assign with a number needs a value to start from":
    var x
    assert throws(x += 1)
    var y = 0
    y += 1
    assert y == 1
    # a missing slot counts as null: a counter needs a default
    m = Map.mutable
    assert errorOf(m["a"] += 1) == "'+' is not an operator for: null and 1"
    counts = Map.mutable(default=0)
    counts["a"] += 1
    assert counts["a"] == 1
    lists = Map.mutable
    assert throws(lists["a"] += [1])
    lists = Map.mutable(default=[])
    lists["a"] += [1]
    assert lists["a"] == [1]

test "a postfix if or unless makes the whole op-assign conditional, not its value":
    # `c += 1 if done` is `(c += 1) if done`, not `c += (1 if done)`, which would add null
    var c = 0
    c += 1 if false
    c += 10 if true
    c += 100 unless true
    assert c == 10
    m = Map.mutable(default=0)
    m["a"] += 1 if false
    m["b"] += 2 if true
    assert m.toMap == [b=2]
    o = mutable {-> var n = 0 }()
    o.n += 1 if false
    o.n += 3 unless false
    assert o.n == 3
    # a plain assignment keeps the if on its value
    x = 1 if false
    assert isNull(x)

test "summing a list with null in it throws":
    assert throws([1, null].sum)
    assert [].sum == 0

test "methods on null or undefined throw":
    assert throws(null.size) and throws(undefined.size)
    assert errorOf(undefined.size) == "undefined has no 'size'"
    assert throws(null[1])

test "null and booleans are elements of a List like any value":
    xs = [null, false, true, null]
    assert xs.size == 4 and xs[1] == null and xs[2] == false
    assert xs.indexOf(null) == 1 and xs.indexOf(false) == 2
    assert [null] == [null] and [null] != [false] and [false] != [0] and [null] != []
    assert List(null, false).size == 2
    ml = List.mutable(null)
    ml.add(false)
    ml[4] = true
    assert ml.toList == [null, false, null, true]
    assert [1, 2].set(1, null) == [null, 2] and [1].add(null) == [1, null]
    assert [null, false, 0].count == 1    # count tests truthiness
    assert toString([null, false, true]) == "[null, false, true]"

test "null and booleans are Set elements, each different from 0, \"\" and the others":
    s = [|null, false, true, 0, ""|]
    assert s.size == 5
    assert s.has(null) and s.has(false) and s.has(true)
    assert not [|false|].has(0) and not [|0|].has(false) and not [|null|].has(false)
    assert not [|null|].has(0) and not [|null|].has("")
    assert [|null, null|].size == 1 and [|null|] == [|null|]
    ms = Set.mutable
    ms.add(null); ms.add(false); ms.add(null)
    assert ms.size == 2 and ms.has(null) and ms.has(false)
    assert [|true, null, 1, false|].sort == [null, false, true, 1]    # compare puts them first
    assert [|[null], [null]|].size == 1    # by value inside a list too

test "null and booleans are Map keys and values":
    m = Map([null, "n"], [false, "f"], [true, "t"], [0, "zero"])
    assert m.size == 4
    assert m[null] == "n" and m[false] == "f" and m[true] == "t" and m[0] == "zero"
    assert m.has(null) and m.keys.has(false)
    v = [a=null, b=false]
    assert v.size == 2 and v.has("a") and v["a"] == null and v["b"] == false
    assert v.get("a", 1) == null           # a stored null is a value: the default is not used
    assert [a=1].set("a", null) == [a=null]
    mm = Map.mutable
    mm[null] = 1; mm[false] = 2; mm[true] = 3; mm["x"] = null
    assert mm.size == 4 and mm[null] == 1 and mm[false] == 2 and mm[true] == 3
    assert mm.has("x") and mm["x"] == null
    assert Map([1, "a"], [null, "b"], [false, "c"]).keys.sort == [null, false, 1]
    assert [|[a=null], [a=null]|].size == 1
    assert toString([n=null, f=false]) == "[n=null, f=false]"

test "null and booleans are fields of an object":
    o = {x=null, y=false}
    assert o.x == null and o.y == false
    assert Object.keys(o).has("x")
    assert json.toString([a=null, b=[null, true]]) == "{\"a\":null,\"b\":[null,true]}"
