# hotel live: every top-level statement shows its value on the right, click one to inspect it
x = 40
y = x + 2

words = "the cat sat on the mat with the hat".split
counts = HashMap.new
words.each: w -> counts[w] = (counts[w] or 0) + 1
counts

# a class: its arguments are fields; fields and methods are names inside it, so x is this.x
class Point(x, y):
    len = -> (x ** 2 + y ** 2) ** 0.5
p = Point(3, 4)
p.len
assert p.len == 5
assert Point(1, 1).len == 2
assert Point(1, 2) == Point(1, 2) # a value class, compared by its fields

# a mutable class has identity, locks on calls, and may have var fields: *Counter(count=2)
mutable class Counter:
    var count = 0
    inc = -> count += 1
c = Counter()
c.inc
c.inc
c

squares = [1, 2, 3, 4, 5].map(n -> n * n)
[sum=squares.sum, points=[p, Point(1, 1)], nested={a=[1, 2, [3, 4]]}]

# endless loops and recursion are stopped, not hanging the editor
loop: x + 1
f = n -> f(n + 1) + 1
f(0)
