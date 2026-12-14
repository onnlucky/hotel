# objects and method calls: a desugared class (as in test/noboot/desugaredclasses.tl), a method
# that makes a new object each step, and field reads through the class chain
Point = {
    call = x, y -> { x = x, y = y, class = this.class }
    class = {
        move = dx, dy -> Object.set(this, { x = this.x + dx, y = this.y + dy })
        len = -> this.x + this.y
    }
}
var p = Point(0, 0)
var sum = 0
var i = 0
loop:
    if i >= 300_000: break
    p = p.move(1, 2)
    sum = (sum + p.len) % 1_000_003
    i += 1
out "methods: ", p.x, " ", p.y, " ", sum, "\n"
