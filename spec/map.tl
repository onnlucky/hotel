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
