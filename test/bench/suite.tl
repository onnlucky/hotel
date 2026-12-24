# the interpreter, over what scripts do: control flow, calls, closures, objects, collections, text,
# and the compiler itself. Prints the best time of each in milliseconds, with its result
# run: ./tl test/bench/suite.tl [name...]   (in wasm: node test/bench/wasm.mjs [name...];
# two builds side by side: node test/bench/ab.mjs, see there)

names = args[1:]
bench = name, fn ->
    if not names.isEmpty and not names.find(name): return
    var best = 1_000_000
    var result = null
    3.times:
        start = time()
        result = fn()
        took = time() - start
        if took < best: best = took
    print "$(name)\t$((best * 1_000_000).round / 1000)\t$(toString(result))"

fib = n ->
    if n < 2: return n
    fib(n - 1) + fib(n - 2)
bench "fib", -> fib(21)

gfib = n ->
    { n < 2 }: n
    {       }: gfib(n - 1) + gfib(n - 2)
bench "fib-guards", -> gfib(21)

bench "while", ->
    var s = 0
    var i = 0
    while i < 100_000:
        s += i * i % 7
        i += 1
    s

bench "loop-break", ->
    var s = 0
    var i = 0
    loop:
        i += 1
        if i > 50_000: break
        if i % 2 == 0: continue
        s += i
    s

bench "if-else", ->
    var c = 0
    var i = 0
    while i < 50_000:
        i += 1
        if i % 3 == 0: c += 1
        else if i % 3 == 1: c += 2
        else: c -= 1
    c

bench "and-or", ->
    var c = 0
    var i = 0
    while i < 50_000:
        i += 1
        if (i % 3 == 0 and i % 5 == 0) or i % 7 == 0: c += 1
    c

bench "times-each", ->
    var s = 0
    200.times: x -> 1.to(200): y -> s += x * y
    s

add3 = a, b, c -> a + b + c
bench "calls", ->
    var s = 0
    var i = 0
    while i < 50_000:
        s = add3(s, i, 1)
        i += 1
    s

bench "named-args", ->
    f = a, b(=2) -> a - b
    var s = 0
    var i = 0
    while i < 40_000:
        s += f(b=1, i)
        i += 1
    s

bench "sieve", ->
    n = 40_000
    flags = List.fill(n, true).mutable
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
    while i < 30_000:
        counts["k$(i % 1000)"] += 1
        i += 1
    counts.size

class Vec(x, y):
    add = o -> Vec(x + o.x, y + o.y)
    len2 = -> x * x + y * y
bench "objects", ->
    var v = Vec(0, 0)
    d = Vec(1, 2)
    var i = 0
    while i < 20_000:
        v = v.add(d)
        i += 1
    v.len2

mutable class Counter(var count(=0)):
    inc = n -> count += n
bench "mutable-objects", ->
    c = Counter()
    var i = 0
    while i < 30_000:
        c.inc(i)
        i += 1
    c.count

xs = List.fill(20_000): i -> i * 7919 % 10007
bench "map-filter-reduce", ->
    xs.map(x -> x * 3).filter(x -> x % 2 == 0).reduce(0): a, b -> a + b

bench "sort-by", ->
    xs[:4000].sort((a, b -> a > b))[1]

bench "list-add", ->
    var l = []
    var i = 0
    while i < 40_000:
        l = l.add(i)
        i += 1
    l.size

bench "strings", ->
    var total = 0
    var i = 0
    while i < 8_000:
        line = "item $i, value $(i * 2), done"
        total += line.split(", ").size + line.size
        i += 1
    total

bench "life", ->
    var cells = Set([1, 5], [2, 5], [3, 5], [3, 4], [2, 3])
    60.times:
        counts = Map.mutable(default=0)
        cells.each: c ->
            [-1, 0, 1].each: dx ->
                [-1, 0, 1].each: dy ->
                    if dx != 0 or dy != 0: counts[[c[1] + dx, c[2] + dy]] += 1
        cells = counts.toMap.filter(k, n -> n == 3 or (n == 2 and cells.has(k))).keys
    cells.size

tree = d ->
    if d == 0: return null
    [tree(d - 1), tree(d - 1)]
count = t ->
    if not t: return 1
    count(t[1]) + count(t[2])
bench "trees", -> count(tree(14))

grid = List.fill(60): y -> List.fill(60): x -> (x * 31 + y * 17) % 9 + 1
bench "grid-bfs", ->
    seen = Set.mutable([1, 1])
    var front = [[1, 1]]
    var steps = 0
    while not front.isEmpty:
        next = List.mutable
        front.each: p ->
            x = p[1]; y = p[2]
            [[x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]].each: q ->
                row = grid[q[2]]
                if q[1] > 0 and q[2] > 0 and row and row[q[1]] and row[q[1]] != 5:
                    if not seen.has(q):
                        seen.add(q)
                        next.add(q)
        front = next.toList
        steps += 1
    [seen.size, steps]

source = List.fill(150, "f = a, b ->\n    if a > b: return a * 2\n    [a, b].map(x -> x + 1).sum\nf(1, 2)\n").join("")
bench "eval", -> source.eval
bench "json", ->
    s = json.toString(xs[:3000].map(x -> [x, {a=x}]))
    json.parse(s).size
null
