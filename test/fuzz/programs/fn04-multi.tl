mm = xs -> return xs.min, xs.max, xs.sum
a, b, c = mm([3, 1, 2])
print a, b, c
x = mm([5, 6])
print x
print [mm([5, 6]), 9]
p, q = mm([4])
print p, q
one = -> 1
r, s = one()
print r, isUndefined(s)
pass = xs -> mm(xs)
d, e, f = pass([7, 8])
print d, e, f
swap = a, b -> return b, a
var m = 1
var n = 2
m, n = swap(m, n)
print m, n
q2, r2 = 17 // 5
print q2, r2
q3, r3 = -17 // 5
print q3, r3
cond = c ->
    if c: return 1, 2
    return 3
g, h = cond(true)
i, j = cond(false)
print g, h, i, isUndefined(j)
viaBlock = -> [1].each: x -> return x, x + 1, x + 2
t, u, vv = viaBlock()
print t, u, vv
o = {x=0}
k, l = multi(10, 20)
print k + l
