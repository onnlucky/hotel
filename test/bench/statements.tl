# statements that do almost nothing, the worst case for what OP_STMT costs per statement
# run: ./tl test/bench/statements.tl [scale]
# prints the best of 3 runs of each benchmark, in milliseconds

scale = Number(args[1] or "1")
N = 300_000 * scale

bench = name, fn ->
    var best = 1_000_000
    var result = null
    3.times:
        start = time()
        result = fn()
        took = time() - start
        if took < best: best = took
    print "$(name)\t$((best * 1000).round) ms\t($(toString(result)))"

tiny = x ->
    a = x
    b = a
    c = b
    d = c
    e = d
    f = e
    g = f
    h = g
    h

bench "9 statements/call", ->
    var s = 0
    var i = 0
    while i < N:
        s = tiny(i)
        i += 1
    s

bench "var statements", ->
    var a = 0
    var i = 0
    while i < N:
        a = i
        a = a
        a = a
        a = a
        a = a
        a = a
        i += 1
    a
