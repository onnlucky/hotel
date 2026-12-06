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

test "integer keys in a literal are small integers":
    assert try(eval("[1.5=1]"), "nope") == "nope"
    assert try(eval("[1_073_741_824=1]"), "nope") == "nope"
    assert try(eval("{1=1}"), "nope") == "nope"

test "== inside brackets is a list":
    a = 1
    assert [1 == 1] == [true]
    assert [a == 1] == [true]
