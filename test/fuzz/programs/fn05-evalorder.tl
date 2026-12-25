var log = List.mutable
t = v -> log.add(v); v
flush = -> print log.toList.join(" "); log.clear
t(1) + t(2) * t(3) - t(4); flush()
[t(1), [t(2), t(3)], t(4)]; flush()
f = a, b, c -> log.add("f")
f(t(1), t(2), t(3)); flush()
f(c=t(1), a=t(2), b=t(3)); flush()
x = [1, 2, 3].mutable
x[t(1)] = t(2); flush()
x[t(1)] += t(5); flush()
print x.toList
t(1) < t(2) and t(3) > t(4) and t(5) == t(5); flush()
t(false) or t(0) or t(9); flush()
t(null) and t(1); flush()
t(1) xor t(2); flush()
"$(t(1)) $(t(2)) $(t(3))"; flush()
{x=t(1), y=t(2)}; flush()
[x=t(1), y=t(2)]; flush()
[|t(1), t(2)|]; flush()
t([1, 2, 3])[t(1):t(2)]; flush()
var n = 1
r = [n, n += 1, n, n += 5, n]
print r
var a = 1
print a + (a += 1) + a
var b = 10
b += (b += 1)
print b
h = -> (a = 100; a)
print a - h() - a
