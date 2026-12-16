# locks of the mutable values the C VM cannot lock (MutableMap, MutableSet), see task.rs:
# rustvm/target/release/tlr runspec.tl ../rustvm/tests/lock

runAll = n, fn ->
    ts = List.mutable
    n.times: ts.add(!fn())
    ts.each: t -> t.value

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

class Yields(x):
    toString = ->
        Task.yield
        "<$x>"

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
    assert f() == "deadlock"
