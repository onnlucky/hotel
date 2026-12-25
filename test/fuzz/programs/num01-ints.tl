xs = [0, 1, -1, 7, -7, 5, -3, 123456789012, -987654321987654321, 2 ** 64, -(2 ** 65) + 1, 9223372036854775807, -9223372036854775807 - 1]
xs.each: a ->
    xs.each: b ->
        print a + b, a - b, a * b, a < b, a == b, compare(a, b)
        if b != 0: print a // b, a % b
        if b >= 0 and b < 20: print a ** b
    print -a, a.abs, "$a".size
print gcd(2 ** 70, 6 ** 30), lcm(12, 18, 2 ** 40)
print 0xff, 0b1011, 1_000_000, 0xFFFFFFFFFFFFFFFFFF
