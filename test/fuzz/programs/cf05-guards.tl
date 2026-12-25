kind = n ->
    { n < 0 }: "neg"
    { n == 0 }: "zero"
    { n < 10 and n % 2 == 0 }: "small even"
    { n < 10 }: "small odd"
    { }: "big"
print [-5, 0, 4, 7, 10, 99].map(n -> kind(n))
x = 5
a = { x > 3 }: { x > 4 }: "gt4"
               {       }: "4"
    {       }: "le3"
print a
b = [({ x == 5 }: "five"
      { }: "other"), ({ x == 6 }: 1)]
print b
c = "<" + ({ x < 3 }: "lt"
           { x > 3 }: "gt") + ">"
print c
var hits = 0
probe = v -> hits += 1; v
d = { probe(false) }: 1
    { probe(true) }: 2
    { probe(true) }: 3
print d, hits
e = { false }: 1
print e
sw = s ->
    r = { s == "a" }:
            t = s * 1 if false
            "A"
        { s == "b" }:
            var q = 0
            3.times: q += 1
            "B$q"
        { }: null
    "[$r]"
print sw("a"), sw("b"), sw("c")
