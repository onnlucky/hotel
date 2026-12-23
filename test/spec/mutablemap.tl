test "map":
    map = Map.mutable
    map["a"] = "-1"
    map["b"] = "-2"
    ls = map.map(k, v, n -> k + v)
    assert ls.size == 2
    assert ls[1] == "a-1" or ls[2] == "b-2"

test "toMap":
    map = Map.mutable
    map["a"] = "-1"
    map["b"] = "-2"
    assert isMap(map.toMap)
    assert map.toMap["a"] == "-1"

test "toObject":
    map = Map.mutable
    map["a"] = "-1"
    map["b"] = "-2"
    assert isObject(map.toObject)
    assert map.toObject.a == "-1"

test "new with maps and objects":
    h = Map.mutable([a=1], {b=2})
    assert h.size == 2 and h["a"] == 1 and h["b"] == 2

test "get with a default":
    map = Map.mutable
    map["a"] = 1
    assert map.get("a", 0) == 1
    assert map.get("b", 0) == 0
    assert isUndefined(map.get("b"))
    assert isUndefined(map["b"])

test "default value":
    counts = Map.mutable(default=0)
    ["x", "y", "x"].each: k -> counts[k] += 1
    assert counts["x"] == 2 and counts["y"] == 1
    assert counts["z"] == 0
    assert counts.size == 2 and not counts.has("z")
    assert counts.get("z", 5) == 5

test "default block":
    groups = Map.mutable: List.mutable
    groups["a"].add(1)
    groups["a"].add(2)
    assert groups["a"].size == 2 and groups.size == 1
    upper = Map.mutable: k -> k.upper
    assert upper["abc"] == "ABC" and upper.size == 1

test "default block can recurse (memoize)":
    var fib
    fib = Map.mutable: n ->
        { n <= 2 }: 1
        {        }: fib[n - 1] + fib[n - 2]
    assert fib[50] == 12586269025
    assert fib.size == 50

test "default block that throws stores nothing":
    m = Map.mutable: k -> throw "no $k"
    assert try(m["a"], "fallback") == "fallback"
    assert m.size == 0

test "numbers that are equal are the same key":
    h = Map.mutable
    h[1] = "int"; h['c'] = "text"; h[2**70] = "big"; h[0] = "zero"
    assert h[1.0] == "int" and h["c"] == "text" and isUndefined(h[99])
    assert h[2**70] == "big" and h[2**69 * 2] == "big"
    assert h[-0.0] == "zero" and h[0.0] == "zero"
    assert isUndefined(h[0.5])

test "find, reduce, min, max, sort and toList on a MutableMap":
    c = Map.mutable(default=0)
    "abracadabra".each: ch -> c[ch] += 1
    k, v = c.max
    assert k == 'a' and v == 5
    assert [|'c', 'd'|].has(c.min)
    assert c.find(5) == 'a'
    total = c.reduce(0): acc, k, v -> acc + v
    assert total == 11
    assert c.sort == Map(['c', 1], ['d', 1], ['b', 2], ['r', 2], ['a', 5])
    assert c.toList.sort == [['a', 5], ['b', 2], ['c', 1], ['d', 1], ['r', 2]]
    assert c.count(k, v -> v == 1) == 2 and c.any(k, v -> v > 4) and c.all(k, v -> v > 0)
    assert not c.isEmpty and Map.mutable.isEmpty
