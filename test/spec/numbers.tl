test "toString(base)":
    assert 999.toString() == "999"
    assert 999.toString(16) == "3e7"
    assert 999.toString(2) == "1111100111"
    assert 999.toString(8) == "1747"
    assert 8.toString(8) == "10"
    assert try(999.toString(3), "error") == "error"

    assert Number(999.toString()) == 999
    assert Number("0x"+ 999.toString(16)) == 999
    assert Number("0b"+ 999.toString(2)) == 999

test "large numbers":
    x = 8543688244379927653322881
    assert Number(x.toString()) == x
    assert Number("0x"+ x.toString(16)) == x
    assert Number("0b"+ x.toString(2)) == x
    assert x.toString(8) == "3421144422151563076410610201"
    assert try(x.toString(3), "error") == "error"

test "stay int dispite operations":
    big = 8543688244379927653322881
    assert isInt(10 // 2)
    assert isBignum(big // 2)
    assert isInt(2**31)
    assert isBignum(2**64)

test "float only when asked for, and it stays float":
    big = 8543688244379927653322881
    assert not isFloat(10 / 2) and 10 / 2 == 5 and isInt(10 / 2)
    assert isInt(big / big) and big / 2 == big // 2 + 0.5
    assert isDecimal(10.0 * 256) and 10.0 * 256 == 2560
    assert isFloat(Float(10) / 2)
    assert isFloat(Float(big) / 2)
    assert isFloat(Float(10.0) * 256)
    assert isFloat(Float(2.0) ** 64)
    assert isFloat(1 + Float(1)) and isFloat(Float(1) + 0.5)
    assert isFloat(sin(Float(1))) and isFloat(sqrt(Float(2)))
    assert isFloat(1 /. 2) and 1 /. 2 == 0.5
    assert Float(0.1) + Float(0.2) != 0.3
    assert Float(0.5) == 0.5 and Float(2) == 2
    assert Float("1.5") == 1.5 and Float("x") == null

test "times":
    res = List.mutable
    10.times: n ->
        if n == 8: break
        if n == 3: continue
        res.add(n)
    assert res.size == 6
    assert res[1] == 1
    assert res[6] == 7

test "upto":
    res = List.mutable
    10.to(50): n ->
        r = { n % 3 == 0 and n % 5 == 0 }: "fizz buzz"
            { n % 3 == 0                }: "fizz"
            { n % 5 == 0                }: "buzz"
            {                           }: continue
        res.add(r)
    assert res[1] == "buzz" # 10
    assert res[2] == "fizz" # 12
    assert res[3] == "fizz buzz" # 15
    assert res[-1] == "buzz" # 50
    assert res.size < 20

test "to without a block is a List":
    assert 1.to(4) == [1, 2, 3, 4]
    assert 3.to(3) == [3]
    assert 5.to(3) == [3, 4, 5]     # counts up, as with a block
    assert 1.to(10).map(i -> i * i).sum == 385
    assert try(1.to("a"), "threw") == "threw"

test "math functions take numbers only (null and undefined: spec/null.tl)":
    assert try(sin("a"), "threw") == "threw"
    assert try(cos(null), "threw") == "threw"
    assert try(atan2(1, "a"), "threw") == "threw"
    assert sin(0) == 0

test "large literals compile to the right value":
    # each literal is compared with the same digits parsed at runtime
    assert 2147483647 == Number("2147483647") and 2147483648 == Number("2147483648")
    assert 4294967295 == Number("4294967295") and 4294967296 == Number("4294967296")
    assert 9007199254740993 == Number("9007199254740993")
    assert 36028797018963967 == Number("36028797018963967")    # 2^55 - 1
    assert 36028797018963968 == Number("36028797018963968")    # 2^55
    assert 1000000000000000000 == Number("1000000000000000000")
    assert 2880067194370816120 == Number("2880067194370816120")
    assert 4611686018427387903 == Number("4611686018427387903")  # 2^62 - 1, largest Int
    assert 4611686018427387904 == Number("4611686018427387904")  # 2^62
    assert 9223372036854775807 == Number("9223372036854775807")  # 2^63 - 1
    assert 9223372036854775808 == Number("9223372036854775808")  # 2^63
    assert 18446744073709551616 == Number("18446744073709551616")  # 2^64
    assert 123456789012345678901234567890 == Number("123456789012345678901234567890")
    assert -1000000000000000000 == Number("-1000000000000000000")
    assert -9223372036854775808 == Number("-9223372036854775808")
    assert toString(2880067194370816120) == "2880067194370816120"
    assert -4611686018427387904 == Number("-4611686018427387904")  # smallest Int
    assert -4611686018427387905 == Number("-4611686018427387905")
    assert -18446744073709551616 == Number("-18446744073709551616")
    assert -123456789012345678901234567890 == Number("-123456789012345678901234567890")

test "abs and negation do not overflow at the Int limits":
    min = Number("-4611686018427387904")
    assert min.abs == Number("4611686018427387904")
    negmin = -min
    assert negmin == Number("4611686018427387904")
    big = Number("-18446744073709551616")
    assert big.abs == Number("18446744073709551616")
    negbig = -big
    assert negbig.abs == big.abs and negbig == big.abs

test "large small ints mix with bignums":
    big = 10 ** 30
    assert 1099511627776 * big == (2 ** 40) * big
    assert big + 2 ** 40 - big == 2 ** 40
    assert big / 4 / 10 ** 29 == 2.5 # exact now
    off = Float(big) / 4 / 10 ** 29 - 2.5 # was 1.5e8: only the lowest 32 bits were converted
    assert off.abs < 0.000001

test "modulo and integer division are floored":
    # the remainder has the sign of the divisor, as in Python: wrapping around just works
    assert 7 % 3 == 1
    assert -7 % 3 == 2
    assert 7 % -3 == -2
    assert -7 % -3 == -1
    assert -1 % 5 == 4
    assert 7 // 2 == 3
    assert -7 // 2 == -4
    assert 7 // -2 == -4
    assert -7 // -2 == 3
    # small ints, bignums and floats agree
    big = 10 ** 30
    nbig = -(big + 1)
    pbig = big + 1
    assert nbig % 3 == 1
    assert pbig % -3 == -1
    assert -1 % big == big - 1
    assert nbig // 2 == -(big // 2) - 1
    assert -1 // big == -1
    assert -7.5 % 2 == 0.5
    assert 7.5 % -2 == -0.5
    assert -7.5 // 2 == -4
    assert 7 // 0.5 == 14
    # a == (a // b) * b + a % b
    [[-7, 3], [7, -3], [-(big + 5), 7], [big + 5, -7]].each: p ->
        assert p[1] == (p[1] // p[2]) * p[2] + p[1] % p[2]
    assert try(7 % 0, "error") == "error"
    assert try(7 // 0, "error") == "error"
    assert try(7.5 % 0.0, "error") == "error"

test "gcd and lcm":
    assert gcd(12, 18) == 6
    assert gcd(12, 18, 8) == 2
    assert gcd(-12, 18) == 6
    assert gcd(0, -5) == 5
    assert gcd(0, 0) == 0
    assert gcd() == 0
    assert gcd(10 ** 30, 4 * 10 ** 20) == 4 * 10 ** 20
    assert gcd(6.0, 4) == 2
    assert try(gcd(6.5, 4), "error") == "error"
    assert try(gcd("a", 4), "error") == "error"
    assert lcm(4, 6) == 12
    assert lcm(4, 6, 10) == 60
    assert lcm(-4, 6) == 12
    assert lcm(0, 6) == 0
    assert lcm() == 1
    assert lcm(2 ** 40, 3 ** 30) == 2 ** 40 * 3 ** 30
    assert lcm(10 ** 30, 7) == 7 * 10 ** 30
    all = [18, 14, 22].reduce(1): a, b -> lcm(a, b)
    assert all == 1386

test "1f and 1.1f are Floats, read straight from the text":
    assert isFloat(1f) and isFloat(1.1f) and isFloat(-2.5f) and isFloat(0.5f)
    assert 1f == 1 and 1.1f == Float(1.1) and 1.1f == Float("1.1")
    assert 0.1f + 0.2f != 0.3 and 0.1 + 0.2 == 0.3
    assert 2.5f.floor == 2 and isFloat(2 * 1.5f)
    assert 0.1f == Float(0.1)      # the nearest double, not through a Decimal
    assert isInt(0xff) and 0xff == 255

test "a Float is written plain, and as code with an f":
    x = 1.5f
    assert "$x" == "1.5" and toString(x) == "1.5" and "$(2f)" == "2"
    assert repr(x) == "1.5f" and repr(-2f) == "-2f"
    assert [1.5f, 2f, 0.1, 3].toString == "[1.5f, 2f, 0.1, 3]"
    assert [|0.5f|].toString == "[|0.5f|]" and [a=1.5f].toString == "[a=1.5f]"
    assert toString({x=2f}) == "{x=2f}"
    # no literal for an exponent, inf or nan
    assert repr(Float(10 ** 20)) == "Float(\"1e+20\")" and repr(Float(1) /. 0) == "Float(\"inf\")"
    # code reads back as the same values, so does the serialized form
    xs = [1.5f, 2f, 0.1, Float(10 ** 20), -0.25f]
    back = xs.toString.eval
    assert back == xs and back.map(isFloat) == [true, true, false, true, true]
    data = _from_repr(_to_repr(xs))
    assert data == xs and data.map(isFloat) == [true, true, false, true, true]

test "decimals are exact":
    assert 0.1 + 0.2 == 0.3
    assert 0.3 - 0.1 == 0.2
    assert 1.1 * 1.1 == 1.21
    assert 0.1 * 3 == 0.3
    assert isDecimal(0.5) and isNumber(0.5) and not isFloat(0.5) and not isInt(0.5)
    assert 0.5 == 1 / 2 and 1.0 == 1 and 0.50 == 0.5 and -0.5 == -1 / 2
    assert 1_000.5 == 1000.5 and 0.000_1 == 0.0001
    var sum = 0
    10.times: sum += 0.1
    assert sum == 1 and toString(sum) == "1.0"

test "the digits after the point are kept, and are the precision":
    assert toString(0.10) == "0.10" and 0.10.precision == 2
    assert toString(2.50 + 1) == "3.50"
    assert toString(2.50 * 2) == "5.00"
    assert toString(0.5 * 0.2) == "0.1"      # at least 1 digit, more only when needed
    assert toString(1.5 * 1.5) == "2.25"
    assert toString(10.00 / 4) == "2.50"
    assert toString(1.0) == "1.0" and toString(-0.05) == "-0.05" and toString(0.001) == "0.001"
    assert 5.precision == 0 and Float(1).precision == null
    assert "$(1.50)" == "1.50"

test "division is exact up to the precision, then rounded half away from zero":
    assert 1 / 4 == 0.25 and isInt(6 / 3)
    assert 1 / 3 == 0.333333 and 2 / 3 == 0.666667 and -2 / 3 == -0.666667
    assert 1 / 8 == 0.125 and 1 / 64 == 0.015625 and 1 / 128 == 0.007813
    assert 10.00 / 3 == 3.333333
    assert 0.0000001 / 3 == 0.0000000 and 0.00000010 / 3 == 0.00000003    # an operand's precision wins
    assert try(1 / 0, "error") == "error" and try(1.5 / 0.0, "error") == "error"

test "division gives the leftover as second result":
    q, r = 10.00 / 3
    assert q == 3.333333 and r == 0.000001 and q * 3 + r == 10
    q2, r2 = 7 / 2
    assert q2 == 3.5 and r2 == 0
    q3, r3 = 2 / 3
    assert q3 == 0.666667 and r3 == -0.000001
    q4, m4 = 7 // 2
    assert q4 == 3 and m4 == 1
    q5, m5 = -7.5 // 2
    assert q5 == -4 and m5 == 0.5
    assert [7 / 2] == [3.5]   # elsewhere only the quotient

test "Decimal.precision":
    assert Decimal.precision == 6
    assert(Decimal.precision(2): 10.00 / 3 == 3.33)
    v = Decimal.precision(2):
        q, r = 10.00 / 3
        [q, r]
    assert v == [3.33, 0.01]
    assert Decimal.precision == 6
    assert(Decimal.precision(2): 19.99 * 1.21 == 24.19)
    assert(Decimal.precision(2): 0.0825 * 19.99 == 1.6492)    # the rate has 4 digits, so has the result
    assert(Decimal.precision(10): 1 / 3 == 0.3333333333)
    assert(Decimal.precision(0): 7 / 2 == 4)
    # an error in the block puts the precision back
    try(Decimal.precision(2): throw "x")
    assert Decimal.precision == 6
    # and a non-local return too
    f = ->
        Decimal.precision(1): return 1 / 3
        0
    assert f() == 0.3 and Decimal.precision == 6
    # a task started inside gets the precision
    third = -> !(1 / 3)
    t = Decimal.precision(3): third()
    assert t.value == 0.333
    # a block that pauses (yields, waits) comes back to the precision it set, and puts it back after
    v2 = Decimal.precision(3):
        Task.yield
        x = 1 / 3
        Task.yield
        [x, 1 / 3]
    assert v2 == [0.333, 0.333] and Decimal.precision == 6
    old = Decimal.precision(4)
    assert old == 6 and 1 / 3 == 0.3333
    Decimal.precision(old)
    assert 1 / 3 == 0.333333

test "rounding":
    assert 2.5.round == 3 and (-2.5).round == -3 and 2.4.round == 2 and isInt(2.5.round)
    assert 3.14159.round(2) == 3.14 and toString(3.14159.round(2)) == "3.14"
    assert 0.125.round(2) == 0.13 and (-0.125).round(2) == -0.13
    assert toString(5.round(2)) == "5.00" and toString(2.5.round(3)) == "2.500"
    assert 2.7.floor == 2 and (-2.7).floor == -3 and 2.1.ceil == 3 and (-2.1).ceil == -2
    assert 2.7.trunc == 2 and (-2.7).trunc == -2
    assert 2.5 == (-2.5).abs and toString((-2.50).abs) == "2.50"
    assert Float(2.5).round == 3 and Float(3.14159).round(2) == Float(3.14)

test "decimals compare and hash by value with other numbers":
    assert 0.5 < 1 and 1 > 0.5 and 0.5 > 1 / 3 and 0.30 == 0.3 and compare(0.3, 0.30) == 0
    assert 2.0 == 2 and [2.0] == [2] and [|1.5, 1.50, 3 / 2|].size == 1
    m = Map.mutable()
    m[0.5] = 1
    m[1 / 2] += 1
    m[2.0] = "a"
    assert m[0.50] == 2 and m[2] == "a"
    big = 10 ** 30
    assert big + 0.5 > big and (big + 0.5) * 2 == 2 * big + 1
    assert [|big, big + 0.0|].size == 1
    assert [3.5, 1, 2.25, -0.5].sort == [-0.5, 1, 2.25, 3.5]
    assert [1.5, 2.5].sum == 4 and [1, 2].mean == 1.5
    assert ["a", "b", "c"][2.0] == "b"

test "powers, roots and other math":
    assert 1.5 ** 2 == 2.25 and 0.1 ** 3 == 0.001 and 2 ** -1 == 0.5 and 2 ** -2 == 0.25
    assert 3 ** -1 == 0.333333 and isInt(2 ** 2.0)
    assert 1.05 ** 10 == 1.628895
    assert 2 ** 0.5 == 1.414214 and 4 ** 0.5 == 2
    assert sqrt(2) == 1.414214 and sqrt(16) == 4 and isInt(sqrt(16)) and sqrt(2.25) == 1.5
    assert toString(sqrt(2.25)) == "1.50" and sqrt(0.0001) == 0.01
    assert(Decimal.precision(20): sqrt(2) == 1.41421356237309504880)
    assert try(sqrt(-1), "error") == "error"
    assert sin(0) == 0 and cos(0) == 1 and sin(1) == 0.841471 and atan2(1, 1) == 0.785398
    assert gcd(6.0, 4) == 2 and lcm(1.0, 3) == 3

test "Decimal() and Number() make decimals":
    assert Decimal(Float(0.1)) == 0.1 and Decimal(Float(0.1)).precision == 1
    assert Decimal(Float(1) / 3) == Decimal("0.3333333333333333")
    assert toString(Decimal(1, 2)) == "1.00" and Decimal(3.14159, 2) == 3.14
    assert Decimal("12.50").precision == 2 and Decimal("1e-3") == 0.001 and Decimal("1.5e3") == 1500
    assert Decimal("abc") == null
    assert Number("0.001") == 0.001 and isDecimal(Number("0.5")) and Number("12.50").precision == 2
    assert json.parse("[0.1, 1e-2, 2.50]") == [0.1, 0.01, 2.5]
    assert json.toString([0.1, 2.50]) == "[0.1,2.50]"

test "a decimal literal keeps its digits through the compiler":
    assert toString(0.50) == "0.50" and toString(0.5) == "0.5"
    assert toString(-0.50) == "-0.50"
    assert 123456789012345678901234567890.5 * 2 == 246913578024691357802469135781
    assert toString(0.000000000000000000001) == "0.000000000000000000001"

test "small and big numbers give the same results, in every rounding mode":
    # the same numbers scaled into bignums go the slow way; results must agree
    big = 10 ** 30
    _random_seed(42)
    ["half", "even", "floor", "ceil", "trunc"].each: mode ->
        Decimal.rounding(mode):
            200.times:
                a = (random(20001) - 10000) / 10 ** random(5)
                b = (random(20001) - 10000) / 10 ** random(5)
                assert a + b == (a + big) + b - big
                assert a - b == (a + big) - b - big
                assert(Decimal.precision(10): a * b * big == (a * big) * b)   # exact at 10 digits
                assert compare(a, b) == compare(a + big, b + big)
                if b != 0:
                    q, r = a / b
                    qb, rb = (a * big) / (b * big)
                    assert q == qb and r * big == rb
                    # the leftover is exact; q * b itself is rounded at 6 digits, so check it with more
                    assert(Decimal.precision(30): q * b + r == a)
                    assert a // b == (a * big) // (b * big)
                    mb = (a * big) % (b * big)
                    assert mb == (a % b) * big

test "rounding modes":
    assert Decimal.rounding == "half"
    modes = ["half", "even", "floor", "ceil", "trunc"]
    assert modes.map(m -> 2.5.round(rounding=m)) == [3, 2, 2, 3, 2]
    assert modes.map(m -> (-2.5).round(rounding=m)) == [-3, -2, -3, -2, -2]
    assert modes.map(m -> 3.5.round(rounding=m)) == [4, 4, 3, 4, 3]
    assert modes.map(m -> 0.125.round(2, rounding=m)) == [0.13, 0.12, 0.12, 0.13, 0.12]
    assert modes.map(m -> (-0.125).round(2, rounding=m)) == [-0.13, -0.12, -0.13, -0.12, -0.12]
    assert modes.map(m -> 2.7.round(rounding=m)) == [3, 3, 2, 3, 2]
    assert modes.map(m -> Decimal(1.005, 2, rounding=m)) == [1.01, 1.00, 1.00, 1.01, 1.00]
    assert modes.map(m -> Float(2.5).round(rounding=m)) == [3, 2, 2, 3, 2]
    assert modes.map(m -> Float(-2.5).round(rounding=m)) == [-3, -2, -3, -2, -2]
    assert try(Decimal.rounding("up"), "error") == "error" and Decimal.rounding == "half"
    assert try(2.5.round(rounding="up"), "error") == "error"
    assert 7.89.round(1, "floor") == 7.8 and Decimal(7.89, 1, "floor") == 7.8
    assert try(2.5.round(0, "up"), "error") == "error"

test "the rounding mode applies to all results":
    assert(Decimal.rounding("even"): 2.5.round == 2)
    assert(Decimal.rounding("even"): Decimal.precision(2): 1 / 8 == 0.12)
    assert(Decimal.precision(2): 1 / 8 == 0.13)
    assert(Decimal.rounding("even"): Decimal.precision(2): 0.25 * 0.5 == 0.12)
    assert(Decimal.rounding("floor"): 2 / 3 == 0.666666)
    assert(Decimal.rounding("ceil"): sqrt(2) == 1.414214)
    assert(Decimal.rounding("floor"): sqrt(2) == 1.414213)
    assert(Decimal.rounding("trunc"): -2 / 3 == -0.666666)
    assert(Decimal.rounding("floor"): -2 / 3 == -0.666667)
    assert(Decimal.rounding("floor"): sin(1) == 0.841470)

test "with floor rounding the leftover of a division is never negative":
    q, r = 20.00 / 3
    assert q == 6.666667 and r == -0.000001
    v = Decimal.rounding("floor"):
        Decimal.precision(2):
            q2, r2 = 20.00 / 3
            [q2, r2]
    assert v == [6.66, 0.02]
    w = Decimal.rounding("floor"):
        q3, r3 = -20.00 / 3
        [q3, r3]
    assert w == [-6.666667, 0.000001]

test "Decimal.rounding blocks and tasks":
    # a block puts the mode back, also after an error; a task started inside gets it
    try(Decimal.rounding("even"): throw "x")
    assert Decimal.rounding == "half"
    half = -> !(2.5.round)
    t = Decimal.rounding("even"): half()
    assert t.value == 2
    # rounding and precision blocks each put back only their own setting
    r = Decimal.rounding("even"):
        Decimal.precision(2):
            Decimal.rounding("floor")     # for the rest of the task: until the "even" block ends
        [Decimal.rounding, Decimal.precision]
    assert r == ["floor", 6] and Decimal.rounding == "half"
    old = Decimal.rounding("ceil")
    assert old == "half" and 1 / 3 == 0.333334
    Decimal.rounding(old)
    assert 1 / 3 == 0.333333

test "precision and rounding for a function":
    assert Decimal.precision(2, -> 10.00 / 3) == 3.33
    assert Decimal.precision == 6
    assert Decimal.rounding("floor", -> 20.00 / 3) == 6.666666
    assert Decimal.rounding == "half"
    assert try(Decimal.precision(2, 5), "bad") == "bad"
    assert Decimal.precision == 6

test "min and max of more than two":
    assert max(1, 2, 5) == 5 and max(5, 1) == 5 and max(1, 9, 3, 2) == 9
    assert min(3, 1, 2) == 1 and min(4, 3, 2, 9) == 2

test "// and % of floats go together":
    tenth = Float("0.1")
    q, m = 16f // tenth
    assert q == 159 and m < tenth and 16f % tenth == m
    assert 2f ** 44 % Float("1e-9") < Float("1e-9")
    assert -1f % 3f == 2f and -1f // 3f == -1 and 1f % -3f == -2f and 7f // 2 == 3 and 7.5f % 2 == 1.5f

test "exact bignum operations enforce size and precision bounds":
    # pow amplification: (2 ** 10_000) ** 200 = 2_000_000 bits (> 1_000_000 bit cap)
    big = 2 ** 10_000
    assert try(big ** 200, "too-big") == "too-big"
    # repeated squaring past the bit cap throws instead of exhausting memory
    sq = ->
        var x = 2 ** 1000
        11.times: x = x * x
        x
    assert try(sq(), "too-big") == "too-big"
    # round with huge positive or negative digits throws instead of allocating pow10(digits)
    assert try(1.round(50_000), "too-big") == "too-big"
    assert try(1.round(-50_000), "too-big") == "too-big"
