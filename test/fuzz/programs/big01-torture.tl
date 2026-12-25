# deep recursion, many objects in cycles, a large generated function, a list changed while iterating
sum = n -> if(n == 0, 0, n + sum(n - 1))
print sum(200000)
even = n -> { n == 0 }: true
            {        }: goto odd(n - 1)
odd = n -> { n == 0 }: false
           {        }: goto even(n - 1)
print even(300001), odd(300001)
ack = m, n -> { m == 0 }: n + 1
              { n == 0 }: ack(m - 1, 1)
              {        }: ack(m - 1, ack(m, n - 1))
print ack(2, 300)

mutable class Node(i, var next(=null)):
    var other = null
var left = 0
60000.times: i ->
    a = Node(i); b = Node(i + 1, a)
    a.next = b
    a.other = [b, {x=b}]
    left += b.next.other[2].x.i - a.i
print left

line = i -> { i == 1 }: "    a1 = x\n"
            {        }: "    a$i = a$(i - 1) + $i\n"
src = "f = x ->\n" + List.fill(3000, line).join + "    a3000\nf(1)"
print src.eval
deep = "(".times(300) + "7" + ")".times(300)
long = List.fill(3000, 1).join(" + ")
print deep.eval, long.eval
var nested = []
100000.times: nested = [nested]
print nested.size, nested == nested
nested = null
xs = [1, 2, 3].mutable
var seen = 0
xs.each: x ->
    seen += 1
    xs.add(x) if xs.size < 10
print seen >= 3, xs.size
