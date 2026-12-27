test "iterate":
    [a=42,b=100].each: k, v, n ->
        assert n == 1 or n == 2
        assert k == "a" or k == "b"
        assert v == 42 or v == 100


test "get with a default":
    m = [a=1]
    assert m.get("a", 0) == 1
    assert m.get("b", 0) == 0
    assert isUndefined(m.get("b"))

test "integer keys in a literal":
    n = 5
    m = [1="one", 2=n, -3=n * 2, 0x10="hex", 0b11="bin", 0="zero", a="name", "b c"=4]
    assert m.size == 8
    assert m[1] == "one" and m[2] == 5 and m[-3] == 10 and m[1 + 1] == 5
    assert m[16] == "hex" and m[3] == "bin" and m[0] == "zero"
    assert m["a"] == "name" and m["b c"] == 4
    assert isUndefined(m["1"]) and isUndefined(m[4])
    assert [1=1, "1"=2].size == 2
    assert [1=1, 1=2][1] == 2
    assert isUndefined([1=n, {n}][n])
    assert [1=n, {n}]["n"] == 5

test "any number is a key in a literal, objects only take names":
    m = [1.5="f", 1180591620717411303424="big", 1="int"]
    assert m[1.5] == "f" and m[2**70] == "big" and m[1.0] == "int"
    assert try(eval("{1=1}"), "nope") == "nope"

test "keys are compared by value":
    m = Map([[1, 2], "list"], [[a=1], "map"])
    assert m[[1, 2]] == "list" and m[[a=1]] == "map"

test "mutable keys are compared by identity":
    a = List.mutable(1)
    b = List.mutable(1)
    m = Map([a, "a"], [b, "b"])
    assert m.size == 2 and m[a] == "a" and m[b] == "b" and not m.has([1])
    assert [x=1].set(a, 2)[a] == 2
    h = Map.mutable
    h[a] = 1
    h[b] = 2
    h[a] += 10
    assert h[a] == 11 and h[b] == 2 and h.size == 2 and not h.has(List.mutable(1))
    h.del(a)
    assert h.size == 1 and h.has(b)

test "entries keep the order they were added in":
    m = [b=1, a=2, 3=3]
    assert m.keys.toList == ["b", "a", 3]
    assert m.values == [1, 2, 3]
    assert m.set("a", 9).keys.toList == ["b", "a", 3]
    assert m.set("z", 9).keys.toList == ["b", "a", 3, "z"]
    assert m.del("a").keys.toList == ["b", 3]
    assert [a=1, a=2].values == [2]

test "equal maps are equal in any order":
    assert [a=1, b=2] == [b=2, a=1]
    assert [a=1, b=2].hash == [b=2, a=1].hash
    assert [a=1] != [a=2]
    assert Set([a=1], [a=1]).size == 1

test "has, set, del":
    m = [a=1]
    assert m.has("a") and not m.has("b")
    assert m.set("b", 2) == [a=1, b=2]
    assert m == [a=1]
    assert m.del("a") == [=]
    assert m.del("x") == m

test "Map() takes maps, objects, pairs and names":
    assert Map(a=1, b=2) == [a=1, b=2]
    assert Map([1, "one"], {x=1}, [y=2]) == [1="one", x=1, y=2]
    assert Map() == [=]

test "toObject needs names":
    assert [a=1].toObject == {a=1}
    assert try([1=1].toObject, "nope") == "nope"

test "repr is the literal":
    assert repr([b=1, "x y"=2, 1="one"]) == "[b=1,\"x y\"=2,1=\"one\"]"
    assert repr([=]) == "[=]"

test "== inside brackets is a list":
    a = 1
    assert [1 == 1] == [true]
    assert [a == 1] == [true]

test "Map.mutable takes maps, pairs, names, and a default or block":
    m = Map.mutable([a=1], [5, 6], b=2)
    assert m isa MutableMap and m["a"] == 1 and m[5] == 6 and m["b"] == 2 and m.size == 3
    counts = Map.mutable(default=0)
    counts["x"] += 1
    assert counts["x"] == 1 and counts["y"] == 0 and counts.size == 1
    groups = Map.mutable: k -> List.mutable
    groups["a"].add(1)
    assert groups["a"].toList == [1] and groups.size == 1
    sets = Map.mutable: Set.mutable
    sets[7].add(1)
    assert sets.keys == [|7|] and sets[7].toList == [1]

test "a default is not stored when read, so it cannot be mutable; a block's value is stored":
    flags = Map.mutable(default=false)
    if flags["x"]: assert false
    assert not flags.has("x") and flags.size == 0
    assert Map.mutable(default=[1, 2])["x"] == [1, 2]
    assert try(Map.mutable(default=List.mutable), "refused") == "refused"
    assert try(Map.mutable(default=Set.mutable), "refused") == "refused"
    assert try(Map.mutable(default=Map.mutable), "refused") == "refused"
    # a value from the block is stored on the first read, so changing it changes the map
    groups = Map.mutable: List.mutable
    groups["a"]
    assert groups.has("a")
    # get with its own default does not store
    assert groups.get("b", false) == false and not groups.has("b")

test "mutable gives a MutableMap copy":
    m = [a=1]
    c = m.mutable
    c["b"] = 2
    assert m == [a=1] and c.toMap == [a=1, b=2]
    d = Map.mutable(default=7, x=1)
    e = d.mutable
    e["x"] = 2
    assert d["x"] == 1 and e["x"] == 2 and e["nope"] == 7

test "filter and setAll":
    m = [a=1, b=2, c=3]
    assert m.filter(k, v -> v > 1) == [b=2, c=3]
    assert m.filter(k, v -> v > 1).keys.toList == ["b", "c"]
    assert m.setAll([d=4], {a=0}) == [a=0, b=2, c=3, d=4]
    mm = Map.mutable(default=0, a=1, b=2)
    f = mm.filter(k, v -> v > 1)
    assert f == [b=2] and isMap(f) and mm.size == 2
    assert mm.filterInPlace(k, v -> v > 1) == mm and mm.toMap == [b=2] and mm["x"] == 0
    mm.filterInPlace: k, v -> false
    assert mm.isEmpty

test "a MutableMap has keys as a Set and values":
    mm = Map.mutable(a=1)
    assert mm.keys == Set("a") and mm.values == [1]

test "find, first and last give the key and value":
    m = [a=3, b=1, c=2]
    assert m.find(2) == "c"
    k, v = m.find(k, v -> v < 3)
    assert k == "b" and v == 1
    assert m.find(9) == null
    k1, v1 = m.first
    assert k1 == "a" and v1 == 3
    k2, v2 = m.last
    assert k2 == "c" and v2 == 2
    assert isUndefined([=].first)

test "reduce":
    m = [a=3, b=1, c=2]
    total = m.reduce(0): acc, k, v -> acc + v
    assert total == 6
    assert m.reduce(acc, k, v -> acc + v) == 6
    assert m.reduce(initial="", (acc, k, v -> acc + k)) == "abc"
    assert [a=1].reduce(acc, k, v -> 99) == 1

test "min, max and sort compare values":
    m = [a=3, b=1, c=2, d=1]
    assert m.min == "b" and m.max == "a"
    k, v = m.max
    assert k == "a" and v == 3
    assert isUndefined([=].min) and [=].max(0) == 0
    assert m.sort == [b=1, d=1, c=2, a=3]
    assert m.sort.toList == [["b", 1], ["d", 1], ["c", 2], ["a", 3]]
    assert m.sort(x, y -> x[1] > y[1]).keys.toList == ["d", "c", "b", "a"]

test "toList, any, all, count and isEmpty":
    m = [a=1, b=2, c=3]
    assert m.toList == [["a", 1], ["b", 2], ["c", 3]]
    assert [=].toList == []
    # without a predicate the values are tested
    assert [a=1, b=null].any and not [a=1, b=null].all and [a=1, b=null].count == 1
    assert m.any(k, v -> v > 2) and not m.any(k, v -> k == "z")
    assert m.all(k, v -> v > 0) and not m.all(k, v -> v > 1)
    assert m.count(k, v -> v > 1) == 2
    assert [a=null, b=1].count == 1
    assert [=].isEmpty and not m.isEmpty

test "toString":
    assert [=].toString == "[=]"
    assert [a=1, 2="b", "x y"=[3], _c$=null].toString == "[a=1, 2=\"b\", \"x y\"=[3], _c\$=null]"
    assert Map.mutable(a=[|1|]).toString == "[a=[|1|]]"
    assert toString([a=1]) == "[a=1]"
    m = Map.mutable()
    m["self"] = m
    assert m.toString == "[self=<circular>]"

test "del takes any number of keys":
    assert [a=1, b=2, c=3].del("a", "c") == [b=2]
    m = [a=1, b=2, c=3].mutable
    x, y, z = m.del("a", "none", "c")
    assert x == 1 and isUndefined(y) and z == 3 and m.toMap == [b=2]
    assert m.del("b") == 2 and m.isEmpty and isUndefined(m.del("b")) and isUndefined(m.del())

test "MutableMap views, re-insertion, and journal undo after many deletes":
    m = Map.mutable
    1.to(200): i -> m[i] = i * 2
    1.to(150): i -> m.del(i)
    assert m.size == 50 and m.keys.size == 50 and m.values.size == 50
    assert m.toList.size == 50 and m.toMap.size == 50
    var seen = 0
    m.each: k, v -> seen += 1; assert v == k * 2
    assert seen == 50
    # re-inserting deleted keys works cleanly
    m[1] = 999
    assert m[1] == 999 and m.size == 51
    # journal undoes deletes and updates
    j = _journal_new()
    Task.new(journal=j).run(-> m.del(1, 160, 200); m[170] = -1).value
    assert m.size == 48 and not m.has(160) and m[170] == -1
    _journal_undo(j)
    assert m.size == 51 and m[1] == 999 and m[160] == 320 and m[170] == 340 and m[200] == 400

test "MutableMap.setAll accepts self and is atomic on bad arguments":
    m = Map.mutable(a=1, b=2)
    assert m.setAll(m) == m and m.toMap == [a=1, b=2]
    assert try(m.setAll([c=3], 42), "err") == "err" and not m.has("c")
