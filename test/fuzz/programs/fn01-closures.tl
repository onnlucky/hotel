counter = start ->
    var n = start
    inc = by(=1) -> n += by
    get = -> n
    return inc, get
i1, g1 = counter(5)
i2, g2 = counter(0)
i1(); i1(10); i2(-3)
print g1(), g2()
var fs = []
1.to(4): i ->
    var c = i * 10
    fs = fs.add(-> c += 1)
print fs.map(f -> f()), fs.map(f -> f())
var ws = []
var k = 0
while k < 3:
    k += 1
    j = k
    ws = ws.add(-> j * 100 + k)
print ws.map(f -> f())
compose = f, g -> (x -> f(g(x)))
add1 = x -> x + 1
dbl = x -> x * 2
print compose(add1, dbl)(5), compose(dbl, add1)(5)
curry = f -> (a -> (b -> (c -> f(a, b, c))))
print curry(a, b, c -> a * 100 + b * 10 + c)(1)(2)(3)
Y = f -> (x -> x(x))(x -> f(y -> x(x)(y)))
print Y(self -> (n -> if(n < 2, 1, n * self(n - 1))))(20)
isEven = n -> { n == 0 }: true
              { }: isOdd(n - 1)
isOdd = n -> { n == 0 }: false
             { }: isEven(n - 1)
print isEven(1000), isOdd(777)
