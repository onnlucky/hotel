# Spec for random(), random(n), random(a, b)

test "random() returns a Decimal in [0, 1) at Decimal.precision":
    _random_seed(42)
    200.times:
        v = random()
        assert isDecimal(v)
        assert v >= 0 and v < 1
        assert v.precision <= 6
    Decimal.precision(2):
        100.times:
            v = random()
            assert isDecimal(v)
            assert v >= 0 and v < 1
            assert v.precision <= 2
    Decimal.precision(20):
        10.times:
            v = random()
            assert isDecimal(v)
            assert v >= 0 and v < 1
            assert v.precision <= 20

test "random(n) for Int is exclusive [0, n)":
    _random_seed(123)
    assert random(0) == 0
    assert random(1) == 0
    seen = Set.mutable
    200.times:
        v = random(5)
        assert isInt(v)
        assert v >= 0 and v < 5
        seen.add(v)
    assert seen.size == 5
    # BigInt support
    big = 10 ** 30
    10.times:
        v = random(big)
        assert isNumber(v) and not isDecimal(v) and not isFloat(v)
        assert v >= 0 and v < big

test "random(a, b) for Int is inclusive [a, b]":
    _random_seed(99)
    assert random(7, 7) == 7
    assert random(-5, -5) == -5
    seen = Set.mutable
    300.times:
        v = random(1, 6)
        assert isInt(v)
        assert v >= 1 and v <= 6
        seen.add(v)
    assert seen.size == 6
    negSeen = Set.mutable
    200.times:
        v = random(-2, 1)
        assert isInt(v)
        assert v >= -2 and v <= 1
        negSeen.add(v)
    assert negSeen.size == 4
    # BigInt range
    base = 10 ** 30
    seenBig = Set.mutable
    100.times:
        v = random(base, base + 2)
        assert isNumber(v) and not isDecimal(v) and not isFloat(v)
        assert v >= base and v <= base + 2
        seenBig.add(v - base)
    assert seenBig.size == 3

test "random for Decimal is exclusive [a, b) and preserves scale":
    _random_seed(7)
    assert random(0.0) == 0.0 and isDecimal(random(0.0))
    assert random(2.50, 2.50) == 2.50 and random(2.50, 2.50).precision == 2
    100.times:
        v = random(10.0)
        assert isDecimal(v)
        assert v >= 0 and v < 10.0
    100.times:
        v = random(-1.5, 2.5)
        assert isDecimal(v)
        assert v >= -1.5 and v < 2.5
    # Mixed Int and Decimal returns Decimal
    100.times:
        v = random(1, 2.5)
        assert isDecimal(v)
        assert v >= 1 and v < 2.5
    # High input scale preserved
    10.times:
        v = random(0.00000001, 0.00000005)
        assert isDecimal(v)
        assert v >= 0.00000001 and v < 0.00000005

test "random for Float is exclusive [a, b)":
    _random_seed(11)
    assert random(0f) == 0f and isFloat(random(0f))
    assert random(3.5f, 3.5f) == 3.5f and isFloat(random(3.5f, 3.5f))
    100.times:
        v = random(10f)
        assert isFloat(v)
        assert v >= 0f and v < 10f
    100.times:
        v = random(-5f, 5f)
        assert isFloat(v)
        assert v >= -5f and v < 5f
    # Mixed Int/Decimal and Float returns Float
    50.times:
        v = random(0, 1f)
        assert isFloat(v)
        assert v >= 0f and v < 1f
        w = random(0.0, 1f)
        assert isFloat(w)
        assert w >= 0f and w < 1f

test "random throws on reversed ranges and bad arguments":
    assert try(random(-1), "err") == "err"
    assert try(random(-0.5), "err") == "err"
    assert try(random(-1f), "err") == "err"
    assert try(random(5, 1), "err") == "err"
    assert try(random(2.5, 1.5), "err") == "err"
    assert try(random(2f, 1f), "err") == "err"
    assert try(random("a"), "err") == "err"
    assert try(random(1, "b"), "err") == "err"
    assert try(random(1, 2, 3), "err") == "err"
    inf = 1f /. 0f
    nan = 0f /. 0f
    assert try(random(inf), "err") == "err"
    assert try(random(nan), "err") == "err"
    assert try(random(0f, inf), "err") == "err"

test "explore branches over inclusive random(a, b) for Ints":
    seen = Set.mutable
    _journal_exempt(seen)
    r = explore.check(->
        v = random(10, 12)
        seen.add(v)
    )
    assert r.ok
    assert seen.toSet == [|10, 11, 12|]
