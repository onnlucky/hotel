f = a, b(=2), c(=a * 10 + b) -> "$a $b $c"
print f(1)
print f(1, 5)
print f(1, c=3)
print f(c=3, a=9, b=8)
print f(b=1, 7)
print try(f(1, undefined, 4), "undefined throws")
g = -> "$(args.size) $(args[1]) $(args[2:]) $(args.get("name", "none"))"
print g(1, 2, 3)
print g(1, name="x")
print g()
h = x -> isUndefined(x)
print h(), h(null), h(1)
o = x(=null) -> x == null
print o(), o(3)
lz = &x, n -> (var s = 0; n.times: s += x(); s)
var ev = 0
print lz((ev += 1), 4), ev
pick = c, &a, &b -> if(c, a(), b())
print pick(true, 1, (throw 2)), pick(false, (throw 2), 3)
