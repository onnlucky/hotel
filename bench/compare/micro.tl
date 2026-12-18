# cost per loop step, per operator, per call, per closure, in ns: compare with micro.py / micro.lua
N = 3_000_000
id = x -> x
bench = name, fn ->
    start = time()
    fn()
    print "$(name)\t$(((time() - start) * 1_000_000_000 / N).round) ns"
bench "empty loop", ->
    var i = 0
    while i < N: i += 1
bench "+ 1 add", ->
    var i = 0; var s = 0
    while i < N: s = s + i; i += 1
bench "+ 1 add (local)", ->
    var i = 0
    while i < N:
        a = i + 1
        i += 1
bench "+ 1 call", ->
    var i = 0
    while i < N: id(i); i += 1
bench "+ 1 if", ->
    var i = 0; var s = 0
    while i < N:
        if i < 0: s = 1
        i += 1
bench "+ 1 list index", ->
    xs = [1, 2, 3]
    var i = 0
    while i < N: xs[2]; i += 1
bench "+ 1 field", ->
    o = {x=1}
    var i = 0
    while i < N: o.x; i += 1
