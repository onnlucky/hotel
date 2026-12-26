# a mutable value works as if it has one lock around it: a method call on a mutable object
# is one message, it runs to completion before another task's call on it starts; the
# lock is hotel-level, a task waiting for it is queued, other tasks run meanwhile

mutable class Counter(var count(=0)):
    # read, let other tasks run, then write: without the lock the writes of others are lost
    incYield = ->
        c = count
        Task.yield
        count = c + 1
    incWait = ->
        c = count
        Task.sleep(0.001)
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

test "an error in a method lets go of the lock":
    mutable class Box(var n(=0)):
        fail = -> throw "no"
        inc = -> n += 1
    b = Box()
    assert try(b.fail, "failed") == "failed"
    t = !b.inc
    t.value
    assert b.n == 1

test "a return out of a method lets go of the lock":
    mutable class Box(var n(=0)):
        first = xs ->
            xs.each: x -> return x
            null
        inc = -> n += 1
    b = Box()
    assert b.first([5, 6]) == 5
    t = !b.inc
    t.value
    assert b.n == 1

test "two tasks that wait for the lock the other holds: one gets a deadlock error":
    mutable class Cell(var other(=null)):
        poke = -> 1
        hold = ->
            Task.sleep(0.01)
            other.poke
    a = Cell()
    b = Cell()
    a.other = b
    b.other = a
    ta = !a.hold
    tb = !b.hold
    results = [try(ta.value, "deadlock"), try(tb.value, "deadlock")]
    assert results.count(r -> r == "deadlock") == 1
    assert results.count(r -> r == 1) == 1

test "a native that goes on, like each, holds the lock while its block runs":
    xs = List.mutable(1, 2, 3)
    seen = List.mutable
    walk = ->
        xs.each: x ->
            Task.yield
            seen.add(x)
    w = !walk()
    a = !xs.add(4)
    w.value
    a.value
    assert seen.toList == [1, 2, 3]
    assert xs.toList == [1, 2, 3, 4]

# op-assign is one message: the value first, then the target read, changed and written, with no
# other task's write in between (a var: _opassign; x[k] and o.f: holding the lock of x and o)

slow = x ->
    var $i = 0
    30_000.times: $i += 1
    x

test "x op= v on a var evaluates v first, then reads x":
    var $n = 1
    $n += ($n = 10; 1)
    assert $n == 11

test "x op= v as a value gives the new value":
    var $n = 1
    assert [$n += 1, $n] == [2, 2]
    f = x -> x * 10
    assert f($n += 1) == 30

test "x op= v on a captured var loses no update when v lets other tasks run":
    var $n = 0
    runAll(10, -> $n += slow(1))
    assert $n == 10

test "x op= v on a captured var loses no update when tasks are preempted":
    var $n = 0
    runAll(10, -> 20_000.times: $n += 1)
    assert $n == 200_000

test "x[k] op= v on a MutableList loses no update when tasks are preempted":
    xs = List.mutable(0)
    runAll(10, -> 20_000.times: xs[1] += 1)
    assert xs[1] == 200_000

test "o.f op= v from another task is one message to o":
    c = Counter()
    runAll(10, -> c.count += slow(1))
    assert c.count == 10

class Yields(x):
    toString = ->
        Task.yield
        "<$x>"

test "x op= v keeps its result when the operator runs hotel code that yields":
    var $s = "a"
    $s += Yields(1)
    assert $s == "a<1>"
    var $t = "b"
    [1].each: $t += Yields(2)
    assert $t == "b<2>"

test "a deadlock error has the stack of each task, and prints them":
    mutable class Cell(var other(=null)):
        poke = -> 1
        hold = ->
            Task.yield
            other.poke
    a = Cell()
    b = Cell()
    a.other = b
    b.other = a
    ta = !a.hold
    tb = !b.hold
    f = ->
        catch: e -> return e
        ta.value
        tb.value
        null
    e = f()
    assert e.msg.startsWith("deadlock: task 1 waits for *Cell(") and e.msg.endsWith("held by task 1")
    assert e.stacks.size == 2
    text = "$e"
    assert text.startsWith("Error: deadlock: 2 tasks wait for each other")
    assert text.find("hold")

test "a deadlock error names each task in the circle, what it waits for and who holds that":
    mutable class Cell(var other(=null)):
        poke = -> 1
        hold = ->
            Task.yield
            other.poke
    a = Cell()
    b = Cell()
    a.other = b
    b.other = a
    ta = !a.hold
    tb = !b.hold
    f = ->
        catch: e -> return e
        ta.value
        tb.value
    e = f()
    # numbered from the task started first; each waits for what the next one holds
    assert e.cycle.map(c -> c.name) == ["task 1", "task 2"]
    assert _same(e.cycle[1].task, ta) and _same(e.cycle[2].task, tb)
    assert _same(e.cycle[1].waitsFor, b) and _same(e.cycle[2].waitsFor, a)
    assert e.cycle.count(c -> c.threw) == 1
    assert e.cycle[1].text.startsWith("task 1 waits for *Cell(") and e.cycle[1].text.endsWith("held by task 2")
    assert e.msg == "deadlock: " + e.cycle.map(c -> c.text).join("; ")
    assert e.cycle[1].stack.task == ta

test "a deadlock of tasks waiting for each other's result, or for its own":
    var $t2 = null
    t1 = !(Task.yield; $t2.value)
    $t2 = !(t1.value)
    e = (catch: e -> return e
         t1.value)
    assert e.msg == "deadlock: task 1 waits for the result of task 2; task 2 waits for the result of task 1"
    assert _same(e.cycle[1].waitsFor, $t2)
    assert _same($t2.result, e) # the one that waits gets the same error
    me = !(Task.current.value)
    e2 = (catch: e -> return e
          me.value)
    assert e2.msg == "deadlock: task 1 waits for its own result"
    assert "$e2".startsWith("Error: deadlock: a task waits for its own result")

test "reading a field waits while another task holds the object, then reads it as it is now":
    mutable class Slow():
        var n = 0
        change = ->
            n = 1
            Task.sleep(0.05)
            n = 2
    s = Slow()
    t = !s.change
    Task.sleep(0.01)
    assert s.n == 2
    t.value

test "a mutable class with no var fields still locks calls and detects deadlocks":
    mutable class Fork(id):
        pickUp = -> args.block
    f = Fork(1)
    var $active = 0
    var $overlap = false
    runAll(10, ->
        f.pickUp:
            $active += 1
            if $active > 1: $overlap = true
            Task.yield
            $active -= 1
    )
    assert not $overlap
    # two fieldless mutable objects acquired in opposite order deadlock
    a = Fork(1)
    b = Fork(2)
    t1 = !a.pickUp:
        Task.yield
        b.pickUp: "ok"
    t2 = !b.pickUp:
        Task.yield
        a.pickUp: "ok"
    results = [try(t1.value, "deadlock"), try(t2.value, "deadlock")]
    assert results.count(r -> r == "deadlock") == 1
    assert results.count(r -> r == "ok") == 1

# locks of MutableMap and MutableSet, see src/task.rs

test "_with_lock makes several steps on a MutableMap one message":
    m = Map.mutable(default=0)
    step = ->
        _with_lock(m):
            c = m["n"]
            Task.yield
            m["n"] = c + 1
    runAll(10, step)
    assert m["n"] == 10

test "a call on a MutableMap waits while another task holds its lock":
    m = Map.mutable
    order = List.mutable
    hold = ->
        _with_lock(m):
            Task.yield
            order.add("held")
    h = !hold()
    s = !(m["x"] = 1; order.add("set"))
    h.value
    s.value
    assert order.toList == ["held", "set"]

test "_with_lock makes several steps on a MutableSet one message":
    s = Set.mutable
    step = ->
        _with_lock(s):
            n = s.size
            Task.yield
            s.add(n)
    runAll(5, step)
    assert s.toList.sort == [0, 1, 2, 3, 4]

test "a task holds the lock of what _with_lock took, and lets go after":
    m = Map.mutable
    assert not _has_lock(m)
    _with_lock(m): assert _has_lock(m)
    assert not _has_lock(m)

test "x[k] op= v on a MutableMap loses no update when tasks are preempted":
    m = Map.mutable(default=0)
    runAll(10, -> 20_000.times: m["k"] += 1)
    assert m["k"] == 200_000

test "x[k] op= v on a MutableMap waits while another task holds its lock":
    m = Map.mutable(default=0)
    hold = ->
        _with_lock(m):
            c = m["k"]
            Task.yield
            m["k"] = c + 10
    h = !hold()
    a = !(m["k"] += 1)
    h.value
    a.value
    assert m["k"] == 11

test "x op= v loses no update when the operator runs hotel code that yields":
    var $s = ""
    runAll(10, -> $s += Yields(1))
    assert $s.size == 30

class Counted(calls):
    toString = ->
        calls.add(1)
        Task.yield
        "x"

test "x op= v runs an operator of hotel code once, however many tasks wait":
    calls = List.mutable
    var $s = ""
    runAll(10, -> $s += Counted(calls))
    assert $s.size == 10
    assert calls.size == 10

test "a store to a var waits while another task is in an op-assign on it":
    var $s = "a"
    t = !($s += Yields(1))
    Task.yield
    $s = "b"
    t.value
    assert $s == "b"

test "an op-assign whose operator waits for a task that stores to the var: a deadlock error":
    var $s = "a"
    class Waits():
        toString = ->
            other = !($s = "b")
            Task.yield
            other.value
            "w"
    f = ->
        catch: e -> return e.msg
        $s += Waits()
        null
    assert f() == "deadlock: task 1 waits for the result of task 2; task 2 waits for a var, held by task 1"

mutable class Turns():
    var order = List.mutable
    take = n ->
        Task.yield
        order.add(n)

test "tasks waiting for a lock get it in the order they came":
    o = Turns()
    ts = List.mutable
    20.times: i -> ts.add(!o.take(i))
    ts.each: t -> t.value
    expect = List.mutable
    20.times: i -> expect.add(i)
    assert o.order.toList == expect.toList

test "a task holding more locks than it keeps inline, with others waiting for each":
    xs = List.mutable
    10.times: xs.add(List.mutable(0))
    holdAll = ->
        _with_lock(xs[1], xs[2], xs[3], xs[4], xs[5], xs[6], xs[7], xs[8], xs[9], xs[10]):
            Task.yield
            xs.each: x -> x[1] += 1
    ts = List.mutable
    3.times: ts.add(!holdAll())
    xs.each: x -> ts.add(!(x[1] += 10))
    ts.each: t -> t.value
    assert xs.all(x -> x[1] == 13)

test "locks let go of out of order, then taken again":
    a = List.mutable(0)
    b = List.mutable(0)
    c = List.mutable(0)
    step = ->
        _with_lock(a):
            _with_lock(b):
                Task.yield
                b[1] += 1
            _with_lock(c):
                Task.yield
                c[1] += 1
            a[1] += 1
    ts = List.mutable
    5.times: ts.add(!step())
    ts.each: t -> t.value
    assert [a[1], b[1], c[1]] == [5, 5, 5]

test "an aborted task in line passes the lock on":
    o = Turns()
    first = !o.take(1)
    aborted = !o.take(2)
    last = !o.take(3)
    Task.yield
    aborted.abort
    first.value
    last.value
    try(aborted.value, null)
    assert o.order.toList == [1, 3]

test "a lock that went on to another task: waiting for one still in line for it is no deadlock":
    a = List.mutable
    var last = null
    first = !(
        _with_lock(a): Task.yield; Task.yield; Task.yield
        last.value
    )
    Task.yield
    second = !_with_lock(a): Task.sleep(0.01)
    last = !_with_lock(a): "last"
    assert first.value == "last"
    second.value

test "a lock that went on to another task, which waits for one still in line for it: a deadlock error":
    a = List.mutable
    var last = null
    first = !_with_lock(a): Task.sleep(0.01)
    Task.yield
    second = !_with_lock(a): last.value
    Task.yield
    last = !_with_lock(a): "last"
    assert try(second.value, "deadlock") == "deadlock"
    assert last.value == "last"
    first.value

test "_with_lock serializes tasks on Reader, Writer and TlsCodec":
    path = "/tmp/tl-lock-io-$(_unique())"
    io.File(path).write("hello")
    s = io.File(path).open(readonly=true)
    objs = List.mutable(s.file.reader, s.file.writer)
    codec = try(openssl.newCodec("example.com"), null)
    if codec: objs.add(codec)
    objs.each: obj ->
        log = List.mutable
        t1 = !(_with_lock(obj): log.add("a1"); Task.yield; log.add("a2"))
        t2 = !(_with_lock(obj): log.add("b1"); Task.yield; log.add("b2"))
        Task.waitAll(t1, t2)
        got = log.toList
        assert got == ["a1", "a2", "b1", "b2"] or got == ["b1", "b2", "a1", "a2"],
            "$obj did not serialize tasks: $got"
    s.close
    io.Path(path).unlink
