test "return in a ( ) scope ends the scope, the function goes on":
    f = x ->
        v = (
            if x > 1: return "big"
            "small"
        )
        "$v!"
    assert f(1) == "small!" and f(2) == "big!"

test "return in a block still returns from the enclosing function":
    first = xs ->
        xs.each: x -> if x > 1: return x
        null
    assert first([1, 2, 3]) == 2 and first([1]) == null

    g = x ->
        if x: return "early"
        "late"
    assert g(true) == "early" and g(false) == "late"

test "a block inside a ( ) scope returns from the scope":
    f = xs ->
        found = (
            xs.each: x -> if x > 1: return x
            0
        )
        found * 10
    assert f([1, 2, 3]) == 20 and f([1]) == 0

    guarded = x ->
        v = (
            { x == 1 }: return "one"
            "other"
        )
        "$v."
    assert guarded(1) == "one." and guarded(2) == "other."

test "catch with return inside a ( ) scope gives a fallback value":
    parse = s ->
        n = (
            catch: e -> return -1
            if s == "": throw "empty"
            s.size
        )
        n + 100
    assert parse("abc") == 103 and parse("") == 99

test "return with several values from a ( ) scope":
    f = ->
        a, b = (return 1, 2)
        a + b
    assert f() == 3

test "a ( ) scope inside a loop block":
    var out = List.mutable
    [1, 2, 3].each: x ->
        v = (
            if x == 2: return "two"
            x
        )
        out.add(v)
    assert out.toList.join(",") == "1,two,3"

test "functions inside a ( ) scope return from themselves":
    f = ->
        v = (
            g = (y -> (return y * 2))
            g(5) + 1
        )
        v
    assert f() == 11

test "a single expression in ( ) is a scope when it has a return":
    f = x ->
        v = (if x: return "yes")
        "got $v"
    assert f(true) == "got yes"
    g = x ->
        v = ([1, 2, 3].each: y -> if y == x: return y * 100)
        v
    assert g(2) == 200
    plain = x -> (x + 1) * 2
    assert plain(1) == 4
