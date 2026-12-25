var log = []
1.to(5): i ->
    1.to(5): j ->
        if j == i: continue
        if j > 3: break
        log = log.add(i * 10 + j)
    if i == 4: break
print log
var n = 0
var s = 0
while n < 20:
    n += 1
    continue if n % 2 == 0
    continue unless n % 3 != 0
    break if n > 15
    s += n
print n, s
var k = 0
loop:
    k += 1
    { k < 3 }: continue
    { k == 7 }: break
    { k % 2 == 0 }: print "even $k"
    {           }: print "odd $k"
print "k", k
[1, 2, 3, 4].each: x ->
    var t = 0
    while t < x:
        t += 1
        if t == 2: continue
        if t == 3: break
        print x, t
    print "done", x, t
10.times: i ->
    if i < 4: continue
    print "t", i
    if i > 6: break
