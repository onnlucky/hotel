test "map":
    map = HashMap.new
    map["a"] = "-1"
    map["b"] = "-2"
    ls = map.map(k, v, n -> k + v)
    assert ls.size == 2
    assert ls[1] == "a-1" or ls[2] == "b-2"

test "toMap":
    map = HashMap.new
    map["a"] = "-1"
    map["b"] = "-2"
    assert isMap(map.toMap)
    assert map.toMap["a"] == "-1"

test "toObject":
    map = HashMap.new
    map["a"] = "-1"
    map["b"] = "-2"
    assert isObject(map.toObject)
    assert map.toObject.a == "-1"

test "new with maps and objects":
    h = HashMap.new([a=1], {b=2})
    assert h.size == 2 and h["a"] == 1 and h["b"] == 2

test "get with a default":
    map = HashMap.new
    map["a"] = 1
    assert map.get("a", 0) == 1
    assert map.get("b", 0) == 0
    assert isUndefined(map.get("b"))
    assert isUndefined(map["b"])

test "default value":
    counts = HashMap.new(default=0)
    ["x", "y", "x"].each: k -> counts[k] += 1
    assert counts["x"] == 2 and counts["y"] == 1
    assert counts["z"] == 0
    assert counts.size == 2 and not counts.has("z")
    assert counts.get("z", 5) == 5

test "default block":
    groups = HashMap.new: Array.new
    groups["a"].add(1)
    groups["a"].add(2)
    assert groups["a"].size == 2 and groups.size == 1
    upper = HashMap.new: k -> k.upper
    assert upper["abc"] == "ABC" and upper.size == 1

test "default block can recurse (memoize)":
    var fib
    fib = HashMap.new: n ->
        { n <= 2 }: 1
        {        }: fib[n - 1] + fib[n - 2]
    assert fib[50] == 12586269025
    assert fib.size == 50

test "default block that throws stores nothing":
    m = HashMap.new: k -> throw "no $k"
    assert try(m["a"], "fallback") == "fallback"
    assert m.size == 0

test "numbers that are equal are the same key":
    h = HashMap.new
    h[1] = "int"; h['c'] = "char"; h[2**70] = "big"; h[0] = "zero"
    assert h[1.0] == "int" and h[99] == "char" and h[99.0] == "char"
    assert h[2**70] == "big" and h[2**69 * 2] == "big"
    assert h[-0.0] == "zero" and h[0.0] == "zero"
    assert isUndefined(h[0.5])
