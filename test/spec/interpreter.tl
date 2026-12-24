# what the interpreter does itself, without making a call, does the same as the call

# the least quota that body runs in: how many calls it makes
callsOf = body ->
    1.to(1000): n ->
        t = Task.new(n)
        t.run(body)
        done = try((t.value; true), false)
        return n if done
    throw "it does not end"

class P(x, y):
    sum = -> x + y * 2

test "operators as targets, arguments and elements":
    f = a, b -> [(a - b).abs, (a * b - 1).abs * 255, (a + b).abs].max
    assert f(3, 5) == 14 * 255
    assert f(1.5, 0.5) == 63.75
    g = xs, i -> [xs[i + 1], xs[(i - 1) * 2 % 3], "ab"[i % 2 + 1].size + i]
    assert g([1, 2, 3], 2) == [3, 2, 3]
    assert P(1, 2 * 3).sum == 13
    assert 2 == (P(1, 2).x + 1).abs

test "operators on ints of var, argument, and those of the functions around it":
    f = a ->
        var n = 10
        g = b -> [a + b * n, n % b - a, a < b, a == n, n - 1 >= b]
        g(4)
    assert f(3) == [43, -1, true, false, true]
    assert f(3.5) == [43.5, -1.5, true, false, true]

test "an int that gets too big, and a modulo by zero":
    f = a, b -> a * b + 1
    assert f(4_000_000_000, 4_000_000_000) == 16_000_000_000_000_000_001
    g = a, b -> 1 + a % b
    assert try(g(1, 0), "zero") == "zero"
    var n = 9_223_372_036_854_775_807
    n += 1
    assert n == 9_223_372_036_854_775_808

test "they count as calls all the same":
    f = a, b ->
        var s = a
        s += a * b - 1
        s * 2 < a + b
    assert callsOf(-> f(2, 3)) == callsOf(-> f(2.5, 3.5))
    assert callsOf(-> P(1, 2).x) == callsOf(-> P(1.5, 2).x)
    assert callsOf(-> [1, 2].size == 2) == callsOf(-> ([1, 2].size) == 2.0)

test "== on what is not a number":
    eq = a, b -> [a == b, a != b]
    same = [true, false]
    other = [false, true]
    assert eq("ab", "a" + "b") == same
    assert eq("ab", "b") == other
    assert eq(null, false) == other
    assert eq(null, null) == same
    assert eq([1], "a") == other
    assert eq([1, "a"], [1, "a"]) == same
    assert eq(1, 1.0) == same
    m = [=]
    assert [m["a"] == undefined, m["a"] != undefined, m["a"] == null, 1 != m["a"]] == [true, false, false, true]

test "a missing member skips the calls on it":
    o = {a={b=1}}
    assert o?c?d == null
    assert o?c.d.e == null
    assert o?c.d(1 + 2, [3].size).e(4) == null
    assert o?a.b == 1
    assert [o?c.d, 1] == [null, 1]
    assert [{ o?c }: 1] == [null]
    assert 5 == (o?c or 5)
    # as a condition of guards it is false like any other, whatever the guards are a part of
    first = -> return { o?c }: 1
                      { }: 2
    assert first() == 2
    many = [{ o?c }: 1
            { }: 2]
    assert many == [2]
    several = { o?c }: 1
              { o?c.d }: 2
              { o?a.b }: 3
    assert several == 3
    joined = "k" + ({ o?c.d }: 1
                    { }: 2)
    assert joined == "k2"
    var n = 1
    n += ({ o?c.d }: 1
          { }: 2)
    assert n == 3

test "an operator with a call on its left reads its right side after it":
    var n = 1
    bump = -> (n += 1; n)
    assert (bump() + n) == 4
    assert (bump() * 2) == 6
    assert ("n" + bump() + n) == "n44"

test "an op-assign of what a call gives reads the var after the call":
    var n = 1
    set = -> (n = 10; 5)
    n += set()
    assert n == 15
    var s = "a"
    s += "b".upper
    assert s == "aB"

test "an index that is a var, on a list and a mutable one":
    xs = [1, 2, 3]
    ms = xs.mutable
    i = 2; last = -1; past = 4
    assert [xs[i], ms[i], xs[last], ms[last]] == [2, 2, 3, 3]
    assert isUndefined(xs[past])
    assert isUndefined(ms[past])
