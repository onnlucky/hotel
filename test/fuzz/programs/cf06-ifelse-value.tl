f = n ->
    v = if n > 10: "big"
        else if n > 5:
            t = n * 2
            "mid$t"
        else if n > 0: "small"
        else: "none"
    v
print [0, 3, 7, 11].map(n -> f(n))
g = n ->
    if n > 0:
        if n > 5: "a"
        else:
            if n == 3: "b"
            else: "c"
    else: "d"
print g(9), g(3), g(1), g(0)
h = n -> if(n > 2, "yes", "no")
print h(1), h(3)
var c = 0
c += 1 if c == 0
c += 1 unless c == 0
c -= 10 if c > 1
print c
x = if false: 1
print x
z = (if true: "in parens")
print z
y = (if c == 9: "p"
     else: "q")
print y
print 5 if not false
print 6 unless true
