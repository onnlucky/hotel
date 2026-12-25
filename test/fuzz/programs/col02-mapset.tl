m = [a=1, b=2, "c d"=3, 4="four", 2.5="dec"]
print m, m["a"], m[4], m["zz"] == undefined, m.get("zz", 9), m.size
print m.keys, m.values
print [b=2, a=3, c=1].sort, [b=2, a=1] == [a=1, b=2], [=], [=].size
mm = Map.mutable(default=0)
"mississippi".each: c -> mm[c] += 1
print mm.toMap.toList.sort, mm["q"], mm.has("q"), mm.size
g = Map.mutable: List.mutable
1.to(10): i -> g[i % 3].add(i)
print g.toList.sort.map(e -> e[1]), g[1], g[0]
k = Map.mutable()
k[[1, 2]] = "l"; k[[|1, 2|]] = "s"; k[1.0] = "one"; k[{x=1}] = "o"
print k[[1, 2]], k[[|2, 1|]], k[1], k[{x=1}], k.size
s = [|3, 1, 2, 3, 1|]
t = [|2, 4|]
print s, s | t, s & t, s - t, s.has(3), s.size, s == [|1, 2, 3|]
print s.union(t).toList.sort, s.subsetOf([|1, 2, 3, 4|]), s.disjoint([|9|])
ms = Set.mutable(1, 2)
ms.add(3, 1).del(2)
print ms, ms.size, ms.toSet == [|3, 1|]
print m.del("a").size, m.set("e", 5).keys.size, m.map(k, v -> k)
ks, vs = [x=5, y=9, z=1].max
print ks, vs
print([x=5, y=9].filter(k, v -> v > 5), [x=5, y=9].reduce(0): a, k, v -> a + v)
o = {b=1, a=2}
print o, Object.keys(o), o.a, o?zz, o == {a=2, b=1}
print [x=1, y=2].map(k, v -> v * 2), [a=[b=[1, 2]]]["a"]["b"][2]
var d = 0
[p=1, q=2].each: k, v -> d += v
print d
