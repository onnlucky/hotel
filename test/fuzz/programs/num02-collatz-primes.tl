sieve = n ->
    m = List.fill(n, true).mutable
    m[1] = false
    var i = 2
    while i * i <= n:
        if m[i]:
            var j = i * i
            while j <= n:
                m[j] = false
                j += i
        i += 1
    1.to(n).filter(i -> m[i])
ps = sieve(1000)
print ps.size, ps.sum, ps[-5:]
collatz = n ->
    var s = 0
    var x = n
    while x != 1:
        x = { x % 2 == 0 }: x // 2
            { }: 3 * x + 1
        s += 1
    s
best = 1.to(3000).map(n -> [collatz(n), n]).max
print best
modpow = b, e, m ->
    { e == 0 }: 1
    { e % 2 == 1 }: b * modpow(b, e - 1, m) % m
    { }: (h = modpow(b, e // 2, m); h * h % m)
print modpow(3, 10 ** 30, 10 ** 9 + 7), modpow(2, 1000, 97)
fact = n -> { n < 2 }: 1
            { }: n * fact(n - 1)
print fact(60), "$(fact(200))".size
digits = n -> "$n".map(c -> Number(c)).sum
print digits(fact(100))
fibs = List.mutable(1, 1)
100.times: fibs.add(fibs[-1] + fibs[-2])
print fibs[-1], fibs[50:52]
