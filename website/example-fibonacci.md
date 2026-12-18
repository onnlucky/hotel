---
title: hotel — Fibonacci with graphics
heading: Fibonacci with graphics
footer: More examples: [Dining philosophers](example-philosophers.html) · [Game of Life](example-life.html)
---

All code blocks on this page share one live scope. Edit any block and the blocks below it update automatically.

First, define `fib` and compute the first 12 numbers. Click the run numbers after `fib`'s header line to inspect individual recursive calls.

```hotel title="1. fibonacci"
fib = n ->
    if n < 2: return n
    fib(n - 1) + fib(n - 2)

fibs = 1.to(12).map: n -> fib n
```

Next, define two immutable value classes: `Rect` draws a single bar and `Row` lays a list of them out horizontally. Constructor arguments become fields automatically; `gap(=4)` and `x(=0), y(=0)` give defaults; `var at = x` opts into a mutable local for stepping across the row.

```hotel title="2. layout classes"
class Rect(width, height, color):
    draw = c, x, y ->
        c.fillStyle = color
        c.fillRect(x, y, width, height)

class Row(items, gap(=4)):
    width = items.map(r -> r.width).sum + gap * (items.size - 1)
    height = items.map(r -> r.height).max
    draw = c, x(=0), y(=0) ->
        var at = x
        items.each: r ->
            r.draw(c, at, y + height - r.height)
            at += r.width + gap
```

Finally, turn `fibs` from block 1 into colored `Rect`s from block 2 and draw them on a browser `Canvas`. Hover `c`, click inside the overlay to pin it, then change `12` in block 1 or `gap` in block 2 to watch the chart redraw live.

```hotel title="3. canvas"
bars = Row(fibs.map: f, i -> Rect(20, f, "hsl($(i * 30), 70%, 55%)"))

c = Canvas.new(bars.width, bars.height)
bars.draw c
```
