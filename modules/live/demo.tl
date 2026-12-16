# A demo of the hotel language and its live editor. The code runs directly in the browser via wasm.
name = "world"
greeting = "hello $name"


# Functions show how often they ran. Click the numbers to inspect the values of that run.
fib = n ->
    if n < 2: return n
    fib(n - 1) + fib(n - 2)

fibs = 1.to(12).map: n -> fib n


# A rectangle class that can draws itself on a canvas.
class Rect(width, height, color):
    draw = c, x, y ->
        c.fillStyle = color
        c.fillRect(x, y, width, height)

# A row class that lays out and draws its elements.
class Row(items, gap(=4)):
    width = items.map(r -> r.width).sum + gap * (items.size - 1)
    height = items.map(r -> r.height).max
    draw = c, x(=0), y(=0) ->
        var at = x
        items.each: r ->
            r.draw(c, at, y + height - r.height)
            at += r.width + gap


# Transform the fibonacci list into a list of rectangles.
bars = Row(fibs.map: f, i -> Rect(20, f, "hsl($(i * 30), 70%, 55%)"))


# Create a canvas to render on and draw the bars to it.
# Hover the "c" variable to show it. Click to pin it. Edit anything above to see the changes live.
c = Canvas.new(bars.width, bars.height)
bars.draw c

