
# writes to a MutableList that the interpreter does itself (Vm::quick_whole), and what it leaves to the natives

test "set an element":
    xs = [1, 2, 3].mutable
    xs[1] = "a"
    xs[-1] = "c"
    assert xs.toList == ["a", 2, "c"]
    i = 1
    xs[i + 1] = i * 5
    assert xs.toList == ["a", 5, "c"]
    xs.set(2, null)
    assert xs.toList == ["a", null, "c"]
    y = (xs[1] = 7)
    assert y == 7 and xs.set(1, 8) == 8

test "past the end":
    xs = List.mutable(1)
    xs[2] = 2
    xs[4] = 4
    assert xs.toList == [1, 2, null, 4]

test "errors":
    message = fn ->
        catch: e -> return e.toString
        fn()
        "no error"
    xs = [1, 2].mutable
    assert message(-> xs[0] = 1).find("index out of range")
    assert message(-> xs[-3] = 1).find("index out of range")
    list = [1, 2]
    assert message(-> list[1] = 1).find("a List cannot change")
    assert message(-> xs[1] = list[9]).find("undefined")
    assert message(-> xs.add(list[9])).find("undefined")
    nope = undefined
    assert message(-> nope[1] = 2).find("undefined")
    assert message(-> nope.add(2)).find("undefined")
    assert xs.toList == [1, 2]

test "add":
    xs = List.mutable
    ys = xs.add(1)
    list, at = xs.add(2)
    assert ys == xs and list == xs and at == 2
    xs.add(xs.size + 1)
    xs.add(xs)
    assert xs.size == 4 and xs[3] == 3 and xs[4] == xs

test "other targets":
    m = Map.mutable
    m["a"] = 1
    k = "b"
    m[k] = 2
    assert m.toMap == [a=1, b=2]
    old = [1]
    new = old.add(2)
    assert old == [1] and new == [1, 2] and [1, 2].set(1, 5) == [5, 2]
    mutable class Log():
        var got = null
        set = k, v -> got = [k, v]
        add = v -> got = v
    log = Log()
    log[3] = 4
    assert log.got == [3, 4]
    log.add(5)
    assert log.got == 5

test "an element that goes is let go of":
    weak = WeakMap.new
    xs = List.mutable(List.mutable(1))
    weak.set(xs[1], true)
    assert weak.size == 1
    xs[1] = 0
    assert weak.size == 0

test "waits for the lock":
    xs = [1, 2].mutable
    change = ->
        xs[1] = 10
        xs.add(3)
        1
    var t = null
    _with_lock(xs):
        t = !change()
        Task.sleep(0.01)
        assert xs.toList == [1, 2]
    assert t.value == 1 and xs.toList == [10, 2, 3]

test "a quota stops it":
    xs = [1].mutable
    t = Task.new(1000)
    forever = ->
        loop:
            xs[1] = 2
            xs.add(1)
    failed = (
        catch: e -> return e.toString
        t.run(forever).value
    )
    assert failed.find("Out of quota")
    assert xs.size < 1000

test "a journal undoes it":
    xs = [1, 2].mutable
    change = ->
        xs[1] = 5
        xs.add(6)
        0
    j = _journal_new()
    Task.new(journal=j).run(change).value
    assert xs.toList == [5, 2, 6]
    _journal_undo(j)
    assert xs.toList == [1, 2]
    version = _mutable_version(xs)
    xs[1] = 1
    assert _mutable_version(xs) > version

test "a readonly journal refuses it":
    xs = [1, 2].mutable
    [(-> xs[1] = 5), (-> xs.add(5))].each: fn ->
        t = Task.new(journal=_journal_new(readonly=true))
        failed = (
            catch: e -> return true
            t.run(fn).value
            false
        )
        assert failed
    assert xs.toList == [1, 2]
