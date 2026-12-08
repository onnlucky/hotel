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

test "float stays float":
    big = 8543688244379927653322881
    assert isFloat(10 / 2)
    assert isFloat(big / 2)
    assert isFloat(10.0 * 256)
    assert isFloat(2.0**64)

test "times":
    res = Array.new
    10.times: n ->
        if n == 8: break
        if n == 3: continue
        res.add(n)
    assert res.size == 6
    assert res[1] == 1
    assert res[6] == 7

test "upto":
    res = Array.new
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

test "null is almost 0":
    assert isNull(null)
    assert isNull(null + null)
    assert isNull(null - null)
    assert 1 + null == 1
    assert null + 1 == 1
    assert 1 - null == 1
    assert null - 1 == -1

    assert isNull(null * null)
    assert not isNull(null * 1)
    assert null * 1 == 0
    assert null * 1.1 == 0
    assert 1.1 * null == 0

    assert sin(null) == sin(0)
    assert cos(null) == cos(0)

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
    off = big / 4 / 10 ** 29 - 2.5 # was 1.5e8: only the lowest 32 bits were converted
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
