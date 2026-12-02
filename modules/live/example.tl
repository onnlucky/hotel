# hotel live: every top-level statement shows its value on the right, click one to inspect it
x = 40
y = x + 2

words = "the cat sat on the mat with the hat".split
counts = HashMap.new
words.each: w -> counts[w] = (counts[w] or 0) + 1
counts

Point = { this.x, this.y ->
    len = -> (this.x ** 2 + this.y ** 2) ** 0.5
}
p = Point(3, 4)
p.len
assert p.len == 5
assert Point(1, 1).len == 2

squares = [1, 2, 3, 4, 5].map(n -> n * n)
[sum=squares.sum, points=[p, Point(1, 1)], nested={a=[1, 2, [3, 4]]}]

# endless loops and recursion are stopped, not hanging the editor
loop: x + 1
f = n -> f(n + 1) + 1
f(0)
