# null and undefined
# undefined: no value is possible here (an index past the end, a key a map does not have)
# null: there could be a value here, but there is none now (`var x`, a slot a MutableList grew
# past, a guard with no branch taken)
# neither is a number: arithmetic with a number throws; a String joins them as `"$x"` writes them

# the message of the error e throws, or "no error"
errorOf = &e ->
    catch: err -> return err.msg
    e()
    "no error"

throws = &e -> errorOf(e()) != "no error"

# calls the block with null and with undefined
nothings = { each = block -> (block(null); block(undefined)) }

test "undefined is what has no value possible":
    assert isUndefined(undefined)
    assert isUndefined([1, 2][3]) and isUndefined([1, 2][-3])
    assert isUndefined([1, 2].get(3))
    assert isUndefined(List.mutable(1, 2)[3])
    assert isUndefined("ab"[3])
    assert isUndefined(Bytes(1)[2])
    assert isUndefined([a=1]["b"]) and isUndefined([a=1].get("b"))
    assert isUndefined(Map.mutable(a=1)["b"])
    g = -> args["missing"]
    assert isUndefined(g())

test "null is what has no value now":
    assert isNull(null) and not isUndefined(null)
    var x
    assert isNull(x)
    xs = List.mutable(1)
    xs[3] = 3
    assert isNull(xs[2]) and xs.toList == [1, null, 3]
    f = a -> a
    assert isNull(f())
    v = { false }: 1
    assert isNull(v)
    class P(var a)
    assert isNull(P().a)

test "get with a default gives the default where there is no value":
    assert [1, 2].get(3, 0) == 0
    assert [a=1].get("b", 0) == 0
    assert Map.mutable(default=0)["b"] == 0

test "null and undefined are false, and the logic operators take them":
    assert not null and not undefined
    assert (null or 1) == 1 and (undefined or 1) == 1
    assert isNull(null and 1)
    assert (null xor true) == true
    assert bool(null, 1, 2) == 2 and bool(undefined, 1, 2) == 2

test "null equals only null":
    assert null == null and not (null != null)
    assert null != undefined
    assert null != 0 and null != false and null != "" and null != []
    assert undefined != 0 and undefined != false

test "arithmetic with a number and null or undefined throws":
    nothings.each: v ->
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
    nothings.each: v ->
        assert throws(v & 1) and throws(1 & v)
        assert throws(v | 1) and throws(1 | v)
        assert throws(v ^ 1) and throws(1 ^ v)
        assert throws(v << 1) and throws(1 << v)
        assert throws(v >> 1) and throws(1 >> v)
        assert throws(v >>> 1) and throws(1 >>> v)
        assert throws(~v)

test "the error names the operator and both sides":
    assert errorOf(null + 1) == "'+' is not an operator for: null and 1"
    assert errorOf(2 * undefined) == "'*' is not an operator for: 2 and undefined"
    assert errorOf(-null) == "'-' is not an operator for: null"

test "a String joins null and undefined as interpolation writes them":
    assert "a" + null == "anull" and null + "a" == "nulla"
    assert "a" + undefined == "aundefined" and undefined + "b" == "undefinedb"
    n = null
    assert "n is $n" == "n is null" and "$(undefined)" == "undefined"
    assert repr(null) == "null" and repr(undefined) == "undefined"

test "null and undefined are no value to a List, Bytes or each other":
    nothings.each: v ->
        assert throws(v + [1]) and throws([1] + v)
        assert throws(v + Bytes(1)) and throws(Bytes(1) + v)
        assert throws(v + v) and throws(v - v) and throws(v * v) and throws(v ** v)
        assert throws(v / v) and throws(v // v) and throws(v % v)
    assert throws(null + undefined) and throws(undefined - null)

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
    o = {-> var n = 0 }()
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
