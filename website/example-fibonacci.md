---
title: Hotel — Fibonacci Spiral
heading: Fibonacci Spiral
footer: More examples: [Dining philosophers](example-philosophers.html)
---

![Artistic impression of Fibonacci drawing a spiral from his sequence.](fibonacci.jpg)

The Fibonacci sequence is always fun to explore. Each number is the sum of the previous two: 1, 1, 2, 3, 5, 8, 13, and so on. Let's define it in code and assert that it works. You can see how often `fib` ran — click the numbers to inspect the values at each call.

```hotel title="1. Fibonacci"
fib = n ->
    if n < 2: return n
    fib(n - 1) + fib(n - 2)

assert fib(7) == 13
```

Fun fact: dividing a Fibonacci number by the previous one gives an ever better approximation of the golden ratio φ (≈ 1.618):

```hotel title="2. Golden Ratio"
show fib(4)/fib(3)
show fib(7)/fib(6)
show fib(17)/fib(16)
```

Now let's draw the Fibonacci spiral on an 800×500 canvas (close to the golden ratio). Starting from the largest Fibonacci number, each step draws a square and a quarter circle across it, then moves to the far corner and rotates 90° so the next smaller square fits right into the remaining space.

You can edit and experiment, the spiral will update as you type. To see how the spiral is drawn, set a breakpoint by clicking in the margin of line 10, then step through the code. Hover over and pin `c` to see how much of the spiral is drawn at each step.

```hotel title="3. Spiral"
fibs = 1.to(10).map(fib)

c = Canvas.new(800, 500)

width = fibs[-1] + fibs[-2]
scale = c.width / width

PI = 3.14159265
fibs.reverse.each: f, i ->
    s = f * scale
    c.fillStyle("hsl($(i * 38), 65%, 76%)").fillRect(0, 0, s, s)
    c.beginPath.arc(s, 0, s, PI / 2, PI).stroke
    c.translate(s, s).rotate(-PI / 2)

show c
```
