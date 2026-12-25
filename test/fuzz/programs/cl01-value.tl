class P(x, y):
    add = o -> P(x + o.x, y + o.y)
    scale = n -> P(x * n, y * n)
    len2 = -> x * x + y * y
    toList = -> [x, y]
a = P(1, 2); b = P(3, 4)
print a, a.add(b), a.add(b).scale(2), b.len2
print a == P(1, 2), a != P(1, 2), a == b, a.add(b) == b.add(a)
s = [|a, P(1, 2), b|]
print s.size, s.has(P(3, 4))
m = [=].mutable
m[P(1, 1)] = "one"
m[P(1, 1)] = "two"
print m.size, m[P(1, 1)]
c = (catch: e -> return "throws"
     a.x = 5)
print c
class Q(local v):
    double = v * 2
    neg = { v < 0 }: "yes"
          { }: "no"
print Q(5), Q(-1).neg, Q(5) == Q(5)
class R(a, b(=a + 1)): sum = -> a + b
print R(1), R(1, 5).sum
class E
print E(), E() == E()
class N(v, next(=null)):
    sum = -> v + ({ next == null }: 0
                  { }: next.sum)
print N(1, N(2, N(3))).sum, N(1, N(2)) == N(1, N(2))
