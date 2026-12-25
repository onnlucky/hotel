class A(x):
    name = -> "A$x"
    hi = -> "hi " + name
    twice = -> hi + "/" + hi
class B(local x, y):
    extend A(x + 1)
    name = -> "B$x,$y<" + super.name + ">"
class C(local x):
    extend B(x, x * 2)
    hi = -> "C:" + super.hi
print A(1).twice
print B(1, 2).twice
print C(5).twice
print C(5) isa C, C(5) isa B, C(5) isa A, A(1) isa B, C(5) == C(5), C(5)
mutable class Shape:
    var n = 0
    area = -> throw "abstract"
    bump = -> n += 1; area * n
mutable class Sq(w):
    extend Shape()
    area = -> w * w
s = Sq(3)
print s.bump, s.bump, s.n
print try(Shape().bump, "abs")
class Grid(w, h):
    static square = n -> Grid(n, n)
    static unit = 7
    class Cell(i):
        x = -> (i - 1) % w
        y = -> (i - 1) // w
        right = -> { x < w - 1 }: Cell(i + 1)
                   { }: null
    cells = -> 1.to(w * h).map(i -> Cell(i))
print Grid.square(3).cells.size, Grid.unit
g = Grid(2, 2)
print g.cells.map(c -> [c.x, c.y]), g.Cell(1).right.i, g.Cell(2).right
print g.Cell(1) == g.Cell(1), g == Grid(2, 2)
