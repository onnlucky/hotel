---
title: hotel — Conway's Game of Life
heading: Conway's Game of Life
footer: More examples: [Fibonacci with graphics](example-fibonacci.html) · [Dining philosophers](example-philosophers.html)
---

A sparse Game of Life board represented as an immutable `Set` of live `Cell`s, with no fixed grid bounds. All blocks below share one scope.

`Cell(x, y)` has no `var` fields, so it is a value class: `Cell(2, 3) == Cell(2, 3)` by value, and instances work directly as `Set` elements and `Map` keys. `step` tallies neighbor counts with `Map.mutable(default=0)` and `counts[n] += 1`.

```hotel title="1. rules"
class Cell(x, y):
    neighbors = ->
        out = List.mutable
        [-1, 0, 1].each: dx ->
            [-1, 0, 1].each: dy ->
                if dx != 0 or dy != 0: out.add(Cell(x + dx, y + dy))
        out.toList

step = alive ->
    counts = Map.mutable(default=0)
    alive.each: cell -> cell.neighbors.each: n -> counts[n] += 1
    next = Set.mutable
    counts.each: cell, k ->
        if k == 3 or (k == 2 and alive.has(cell)): next.add(cell)
    next.toSet
```

Simulate a glider for `steps` generations. After 4 steps (`history[5]`, 1-based), a glider shifts by `(+1, +1)`. Try changing `steps` or adding cells to `glider`.

```hotel title="2. simulation"
glider = [|Cell(2, 1), Cell(3, 2), Cell(1, 3), Cell(2, 3), Cell(3, 3)|]
steps = 12
history = List.mutable(glider)
steps.times: history.add(step(history.last))

assert history[5] == [|Cell(3, 2), Cell(4, 3), Cell(2, 4), Cell(3, 4), Cell(4, 4)|]
```

Draw the glider's trail across generations onto a `Canvas`. Hover `c`, click inside the overlay to pin it, then edit `steps` in block 2.

```hotel title="3. canvas"
size = 14
cell = 16
c = Canvas.new(size * cell, size * cell)
c.fillStyle = "#f4f1ea"
c.fillRect(0, 0, size * cell, size * cell)

history.each: board, gen ->
    alpha = { gen == history.size }: 1
            {                     }: 0.08 + 0.25 * (gen / history.size)
    c.fillStyle = "rgba(9, 105, 218, $alpha)"
    board.each: p ->
        if p.x >= 0 and p.x < size and p.y >= 0 and p.y < size:
            c.fillRect(p.x * cell + 2, p.y * cell + 2, cell - 4, cell - 4)
c
```
