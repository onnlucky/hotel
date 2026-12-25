twice = -> args.block(1); args.block(2)
twice: x -> print "b", x
fw = -> twice(args["block"])
fw2 = ->
    b = args["block"]
    twice: x -> b(x + 100)
fw2: x -> print "fw", x
mapr = xs ->
    var r = List.mutable
    xs.each: x -> r.add(args.block(x)) if false
    b = args["block"]
    xs.each: x -> r.add(b(x))
    r.toList
print mapr([1, 2, 3], x -> x ** 2) if false
v = mapr [1, 2, 3]: x -> x ** 2
print v
w = mapr v.filter(x -> x > 1): x -> mapr [x]: y -> y + 1
print w
first = xs ->
    xs.each: x ->
        r = args.block
        x
print args.has("block")
q = -> args.has("block")
print q(), q(-> 1)
z = q: 1
print z
sum = xs -> xs.reduce(0): a, b -> a + b
print sum([1, 2, 3]), sum([])
r = [3, 1, 2].sort: a, b -> a > b
print r
print [1, 2, 3, 4].filter(x -> x % 2 == 0).map(x -> x * x).reduce(a, b -> a * b)
