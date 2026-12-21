# the same small programs as bench.py, bench.rb and bench.lua; prints ms per benchmark
# run: ./tl test/bench/compare/bench.tl [name]

only = args[1]
bench = name, fn ->
    if only and only != name: return
    start = time()
    result = fn()
    print "$(name)\t$(((time() - start) * 1000).round)\t$result"

fib = n ->
    if n < 2: return n
    fib(n - 1) + fib(n - 2)
bench "fib", -> fib(30)

bench "loop", ->
    var s = 0
    var i = 0
    while i < 3_000_000:
        s += i * i % 7
        i += 1
    s

bench "sieve", ->
    n = 2_000_000
    flags = List.mutable()
    var k = 0
    while k <= n:
        flags.add(true)
        k += 1
    var count = 0
    var i = 2
    while i <= n:
        if flags[i]:
            count += 1
            var j = i * i
            while j <= n:
                flags[j] = false
                j += i
        i += 1
    count

bench "dict", ->
    counts = Map.mutable(default=0)
    var i = 0
    while i < 1_000_000:
        counts["k$(i % 1000)"] += 1
        i += 1
    counts.size

class Vec(x, y):
    add = o -> Vec(x + o.x, y + o.y)

bench "objects", ->
    var v = Vec(0, 0)
    d = Vec(1, 2)
    var i = 0
    while i < 1_000_000:
        v = v.add(d)
        i += 1
    v.x + v.y

bench "closures", ->
    xs = List.mutable()
    var i = 0
    while i < 300_000:
        xs.add(i)
        i += 1
    var total = 0
    5.times:
        total += xs.map(x -> x * 3).filter(x -> x % 2 == 0).reduce((a, b -> a + b), initial=0)
    total

bench "sort", ->
    xs = List.mutable()
    var r = 42
    var i = 0
    while i < 300_000:
        r = (r * 1103515245 + 12345) % 2147483648
        xs.add(r)
        i += 1
    s = xs.sort
    s[1] + s[-1]

bench "strings", ->
    var total = 0
    var i = 0
    while i < 300_000:
        line = "item $i, value $(i * 2), done"
        total += line.split(", ").size + line.size
        i += 1
    total
