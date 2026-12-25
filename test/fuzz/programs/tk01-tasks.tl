slow = n -> (Task.yield; n * n)
ts = List.fill(10): i -> !slow(i)
print Task.waitAll(ts)
t = !(throw "bad")
print (catch: e -> return "err $e"; 1)
r = (catch: e -> return "err $e"
     t.value)
print r
mutable class Ctr(var n(=0)):
    inc = -> (v = n; Task.yield; n = v + 1)
c = Ctr()
Task.waitAll(List.fill(50): i -> !(10.times: c.inc))
print c.n
var tot = 0
Task.waitAll(List.fill(20): i -> !(20.times: (Task.yield; tot += i)))
print tot
q = Task.new(1000)
z = (catch: e -> return e.msg
     q.run: loop: 1 + 1
     q.value)
print z
d = Task.new(depth=100)
f = n -> 1 + f(n + 1)
d.run(-> f(0))
print try(d.value, "deep")
l = List.mutable
Task.waitAll(List.fill(5): i -> !(3.times: j -> (l.add(i * 10 + j); Task.yield)))
print l.size, l.toList.sort
p = !(
    catch: e -> "handled $e"
    throw "zz")
print p.value
nested = !(
    a = !slow(3)
    b = !slow(4)
    a.value + b.value)
print nested.value
