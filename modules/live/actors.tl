# A demo of concurrency in hotel.
#
# Its easy to create a new task that will run together with all other tasks
# using the `!` syntax. All mutable structures behave like an actor, processing
# one method call at the time, letting all other method calls queue behind.

# Imagine a large book, split up in sections, and counting word frequencies concurrently.
book = "the cat sat on the mat and the dog sat on the log".split(" ")
counts = Map.mutable(default=0)
countWords = -> 100.times: book.each: w -> counts[w] += 1

readers = List.fill(10): !countWords()
Task.waitAll(readers)
assert counts["the"] == 10 * 100 * 4


# Five philosophors, five forks, they need two forks to eat.
class Fork(n):
    var holder = null
    use = who ->
        holder = who
        Task.yield
        eaten = args.block.call
        holder = null
        eaten

table = order ->
    forks = List.fill(5): i -> Fork(i)
    meals = Map.mutable(default=0)
    dine = i ->
        first, second = order(forks[i], forks[i % 5 + 1])
        first.use i: second.use i: meals[i] += 1
    philosophers = List.fill(5): i -> !dine(i)
    outcome = t ->
        catch: e -> return e.msg
        t.value
        "ate"
    philosophers.map(outcome)

# Everyone holds their left fork and waits for the right one: each waits for the next, all the
# way around. The last one to reach gets a DeadlockError instead of waiting forever; its left
# fork comes free, and the others eat.
leftThenRight = (a, b -> return a, b)
naive = table(leftThenRight)

# The classic fix: take the fork with the lower number first, so nobody waits in a circle.
lowerFirst = a, b ->
    { a.n < b.n }: return a, b
    {           }: return b, a
fixed = table(lowerFirst)
assert fixed.all(o -> o == "ate")


# 3. A method is a message, also when it takes a while. Cars are tasks; the bridge has one lane.
# `cross` drives a car over it, step by step, and while it does, the cars that call it wait their
# turn: in the order they came, from either side. Nothing here says lock or queue.
# Hover `c` below and click it to pin it, then press Re-run (above) to watch the traffic again.
W = 640
H = 160
START = 260     # where the bridge starts and ends
END = 380

class Car(n, from):
    var x = { from == "left" }: -24
            {                }: W
    var state = "driving"       # then "waiting", "crossing", and "done"
    step = { from == "left" }: 4
           {                }: -4
    # not yet at x, in the direction it drives
    before = at -> (at - x) * step > 0

# Looking at the bridge (bridge.anything) while a car crosses is a message to it too: it waits until
# the car is across, then sees the bridge as it is. What the cars and the painter need to see
# all along is kept outside it, in lists of their own.
class Bridge(crossed):
    var crossing = null
    cross = car, line ->
        assert line[1] == car           # whose turn it is: the first in line
        line.remove(1)
        crossing = car
        car.state = "crossing"
        car.x = { car.step > 0 }: START
                {              }: END - 24
        while START <= car.x and car.x <= END - 24:
            car.x += car.step
            io.wait(0.025)
        crossed.add(car.n)
        car.state = "driving"
        crossing = null

# where the i-th car in line at side waits
slot = side, i ->
    { side == "left" }: START - 30 * i
    {                }: END + 6 + 30 * (i - 1)

drive = car, bridge, lines, arrived, delay ->
    io.wait(delay)
    line = lines[car.from]
    # up to the end of the line, which moves up as cars get on the bridge
    while car.before(slot(car.from, line.size + 1)):
        car.x += car.step
        io.wait(0.025)
    arrived.add(car.n)
    line.add(car)
    car.state = "waiting"
    bridge.cross(car, line)
    while -24 <= car.x and car.x <= W:
        car.x += car.step
        io.wait(0.025)
    car.state = "done"

paint = c, cars, lines, arrived, crossed ->
    c.clearRect(0, 0, W, H)
    c.fillStyle = "#cfe6fb"
    c.fillRect(START, 0, END - START, H)
    c.fillStyle = "#d8d8d8"
    c.fillRect(0, 50, START, 72)
    c.fillRect(END, 50, W - END, 72)
    c.fillStyle = "#b98a52"
    c.fillRect(START, 74, END - START, 26)
    c.font = "11px sans-serif"
    cars.each: car ->
        if car.state == "done": continue
        x = { car.state == "waiting" }: slot(car.from, lines[car.from].indexOf(car))
            {                        }: car.x
        y = { car.state == "crossing" }: 79
            { car.from == "left"      }: 98
            {                         }: 58
        c.fillStyle = { car.from == "left" }: "tomato"
                      {                    }: "royalblue"
        c.fillRect(x, y, 24, 16)
        c.fillStyle = "white"
        c.fillText("$(car.n)", x + 8, y + 12)
    c.fillStyle = "#555"
    c.fillText("arrived: $(arrived.join(" "))", 8, 146)
    c.fillText("crossed: $(crossed.join(" "))", END + 8, 146)

c = Canvas.new(W, H)

traffic = n ->
    lines = [left=List.mutable, right=List.mutable]
    arrived = List.mutable
    crossed = List.mutable
    bridge = Bridge(crossed)
    cars = List.fill(n): i ->
        from = { i % 3 == 0 }: "right"
               {            }: "left"
        Car(i, from)
    drivers = cars.map: car -> !drive(car, bridge, lines, arrived, car.n * 0.4)
    painter = !(loop:
        paint(c, cars, lines, arrived, crossed)
        if cars.all(car -> car.state == "done"): break
        io.wait(0.025))
    Task.waitAll(drivers)
    painter.value
    {arrived=arrived, crossed=crossed}

# the cars drive in a task of their own, so the editor goes on while they do; hover `show` when
# they are across for the order they came in and the order they crossed in
show = !traffic(8)
