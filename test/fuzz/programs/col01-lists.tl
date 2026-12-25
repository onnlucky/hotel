xs = [5, 3, 8, 1, 9, 2, 7]
print xs[1], xs[-1], xs[2:4], xs[:-3], xs[3:], xs[10] == undefined, xs[0] == undefined
print xs.sort, xs.sort.reverse, xs.sum, xs.min, xs.max, xs.size
print xs.find(8), xs.indexOf(100), xs.find(x -> x > 7)
print xs.filter(x -> x % 2 == 1), xs.map(x, i -> x * i)
print(xs.reduce(0): a, b -> a * 2 + b)
print xs.any(x -> x > 8), xs.all(x -> x > 0), xs.count(x -> x > 4)
print [1, [2, [3, [4]]]].flatten, [[1, 2], [3]].flatten
print xs.add(4), xs.prepend(0), xs.set(1, 0), xs
print xs + [1], [1, 2] == [1, 2], [1, 2] < [1, 3], [[1, 2], [0, 5], [1, 0]].sort
m = xs.mutable
m.add(1, 2).addAll([3, 4])
print m, m.remove(2), m, m.pop, m
m.sortInPlace.reverseInPlace
print m
m[15] = 1
print m
m.clear
print m, m.isEmpty, [].sum, [].max == undefined
print [3, 1, 2].sort(a, b -> a > b)
print [1, 2, 3, 4].mean, [1, 9, 3].median, [1, 2, 3, 4].median
print ["b", "a", "C"].sort, ["x", "y"].join("-"), [].join("-") + "|"
a = [1, 2, 3].mutable
b = a
b.add(4)
print a, a == b, a == [1, 2, 3, 4].mutable, a.toList == [1, 2, 3, 4]
g = List.fill(3): i -> List.fill(i, 0)
print g
