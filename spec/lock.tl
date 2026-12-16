# a mutable value works as if it has one lock around it: a method call on an object with var
# fields is one message, it runs to completion before another task's call on it starts; the
# lock is hotel-level, a task waiting for it is queued, other tasks run meanwhile

class Counter(var count(=0)):
    # read, let other tasks run, then write: without the lock the writes of others are lost
    incYield = ->
        c = count
        Task.yield
        count = c + 1
    incWait = ->
        c = count
        io.wait(0.001)
        count = c + 1
    # no explicit yield: enough calls that the task's ticks run out and it is preempted
    incBusy = ->
        c = count
        var $n = 0
        30_000.times: $n += 1
        count = c + 1
    # a method calling another method on the same object holds the lock already
    incTwice = ->
        incYield
        incYield

runAll = n, fn ->
    ts = List.mutable
    n.times: ts.add(!fn())
    ts.each: t -> t.value

test "a method that yields is not interleaved with another task's call":
    c = Counter()
    runAll(10, -> c.incYield)
    assert c.count == 10

test "a method that waits is not interleaved with another task's call":
    c = Counter()
    runAll(10, -> c.incWait)
    assert c.count == 10

test "a method preempted by its ticks is not interleaved with another task's call":
    c = Counter()
    runAll(4, -> c.incBusy)
    assert c.count == 4

test "a method calling a method of its own object does not wait for itself":
    c = Counter()
    runAll(5, -> c.incTwice)
    assert c.count == 10

test "tasks that do not use the object run while it is locked":
    c = Counter()
    var $other = 0
    t = !c.incWait
    o = !($other = 1)
    o.value
    assert $other == 1
    t.value
    assert c.count == 1

test "_with_lock makes several steps on a MutableList one message":
    xs = List.mutable(0)
    step = ->
        _with_lock(xs):
            c = xs[1]
            Task.yield
            xs[1] = c + 1
    runAll(10, step)
    assert xs[1] == 10
