# benchmarks for if, and, or, while and friends
# run: ./tl test/bench/controlflow.tl [scale]
# prints the best of 3 runs of each benchmark, in milliseconds

scale = Number(args[1] or "1")
N = 200_000 * scale

bench = name, fn ->
    var best = 1_000_000
    var result = null
    3.times:
        start = time()
        result = fn()
        took = time() - start
        if took < best: best = took
    print "$(name)\t$((best * 1000).round) ms\t($(toString(result)))"

bench "if (block)", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        if i > N: break
        if i % 3 == 0: c += 1
    c

bench "if/else", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        if i > N: break
        if i % 3 == 0: c += 1
        else: c -= 1
    c

bench "if/else if/else", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        if i > N: break
        if i % 3 == 0: c += 1
        else if i % 3 == 1: c += 2
        else: c -= 1
    c

bench "postfix if", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        if i > N: break
        c += 1 if i % 3 == 0
    c

bench "if value", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        if i > N: break
        v = if i % 3 == 0: 1
            else: 2
        c += v
    c

bench "and/or", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        if i > N: break
        if (i % 3 == 0 and i % 5 == 0) or i % 7 == 0: c += 1
    c

bench "guards (control)", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        { i > N }: break
        { i % 3 == 0 }: c += 1
    c

bench "while", ->
    var c = 0
    var i = 0
    while i < N:
        i += 1
        c += i % 3
    c

bench "fib(22)", ->
    fib = n ->
        if n < 2: return n
        fib(n - 1) + fib(n - 2)
    fib(22)

xs = List.mutable
(N // 4).times: n -> xs.add((n * 7919) % 10007)
list = xs.toList

bench "each/map/filter", ->
    list.map(x -> x * 2).filter(x -> x % 3 == 0).sum

bench "sort", ->
    list[:N // 10].sort.size

# side by side: the hotel versions init.tl used to define (see test/scripts/controlflow-hotel.tl) and the
# natives that replaced them; the loops exit with a guard so only the thing measured differs
print ""
hif = cond, &t, &f -> bool(cond, args.get("block", t), args.get("else", f))()
hand = left, &right ->
    if left: return right()
    return left
hor = left, &right ->
    if not left: return right()
    return left
hwhile = &cond ->
    block = args["block"]; if not block: throw "while expects a block"
    loop:
        if not cond(): break
        block()

bench "hotel if", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        { i > N }: break
        hif(i % 3 == 0, else=(-> c -= 1)): c += 1
    c
bench "native if", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        { i > N }: break
        if i % 3 == 0: c += 1
        else: c -= 1
    c

bench "hotel and/or", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        { i > N }: break
        { hor(hand(i % 3 == 0, i % 5 == 0), i % 7 == 0) }: c += 1
    c
bench "native and/or", ->
    var c = 0
    var i = 0
    loop:
        i += 1
        { i > N }: break
        { (i % 3 == 0 and i % 5 == 0) or i % 7 == 0 }: c += 1
    c

bench "hotel while", ->
    var c = 0
    var i = 0
    hwhile i < N:
        i += 1
        c += i % 3
    c
bench "native while", ->
    var c = 0
    var i = 0
    while i < N:
        i += 1
        c += i % 3
    c

null
