# undo journals: a task with a journal records the var slots, MutableLists and MutableMaps it changes,
# and _journal_undo puts them back

inJournal = j, block ->
    t = Task.new(journal=j)
    t.run(block)
    t.value

test "undo puts back a MutableList":
    xs = List.mutable(1, 2, 3)
    j = _journal_new()
    inJournal(j, ->
        xs.add(4)
        xs[1] = 10
        xs.remove(2)
        xs.reverseInPlace
    )
    assert repr(xs.toList) == repr([4, 3, 10])
    assert _journal_size(j) == 1
    _journal_undo(j)
    assert repr(xs.toList) == repr([1, 2, 3])
    assert _journal_size(j) == 0

test "undo puts back a cleared and popped MutableList":
    xs = List.mutable(1, 2, 3)
    j = _journal_new()
    inJournal(j, -> xs.pop; xs.clear; xs.add(9))
    assert repr(xs.toList) == repr([9])
    _journal_undo(j)
    assert repr(xs.toList) == repr([1, 2, 3])

test "undo puts back a MutableMap":
    m = Map.mutable({a=1, b=2})
    j = _journal_new()
    inJournal(j, ->
        m["a"] += 10
        m["c"] = 3
        m.del("b")
    )
    assert m["a"] == 11 and m["c"] == 3 and not m.has("b")
    _journal_undo(j)
    assert m["a"] == 1 and m["b"] == 2 and not m.has("c")
    assert m.size == 2

test "undo puts back a cleared MutableMap and one filled by its block":
    m = Map.mutable({a=1})
    g = Map.mutable: k -> List.mutable
    j = _journal_new()
    inJournal(j, ->
        m.clear
        g["x"].add(1)
    )
    assert m.size == 0 and g.size == 1
    _journal_undo(j)
    assert m["a"] == 1 and g.size == 0

test "undo puts back a MutableSet":
    s = Set.mutable(1, 2, 3)
    big = Set.mutable
    1.to(20): n -> big.add(n)
    j = _journal_new()
    inJournal(j, ->
        s.add(4)
        s.del(1)
        big.clear
    )
    assert s.toList == [2, 3, 4]
    assert big.size == 0
    _journal_undo(j)
    assert s.toList == [1, 2, 3]
    assert big.size == 20 and big.has(17) and big[20] == 20

test "undo puts back var slots":
    var n = 1
    var s = "a"
    j = _journal_new()
    inJournal(j, ->
        n += 1
        n += 1
        s = "b"
    )
    assert n == 3 and s == "b"
    _journal_undo(j)
    assert n == 1 and s == "a"

test "values created while recording are not recorded":
    j = _journal_new()
    res = inJournal(j, ->
        xs = List.mutable
        m = Map.mutable
        var n = 0
        100.times: xs.add(1); m[n] = n; n += 1
        [xs, m, n]
    )
    assert res[1].size == 100 and res[2].size == 100 and res[3] == 100
    assert _journal_size(j) == 0

test "a value is recorded once per journal":
    xs = List.mutable
    j = _journal_new()
    inJournal(j, -> 1000.times: xs.add(1))
    assert _journal_size(j) == 1
    _journal_undo(j)
    assert xs.size == 0

test "journals undo in reverse order step by step":
    xs = List.mutable
    var n = 0
    j1 = _journal_new()
    inJournal(j1, -> xs.add(1); n += 1)
    j2 = _journal_new()
    inJournal(j2, -> xs.add(2); n += 1)
    j3 = _journal_new()
    inJournal(j3, -> xs.add(3); n += 1)
    assert repr(xs.toList) == repr([1, 2, 3]) and n == 3
    _journal_undo(j3)
    assert repr(xs.toList) == repr([1, 2]) and n == 2
    _journal_undo(j2)
    assert repr(xs.toList) == repr([1]) and n == 1
    # and record again after an undo
    j4 = _journal_new()
    inJournal(j4, -> xs.add(4); n += 1)
    assert repr(xs.toList) == repr([1, 4]) and n == 2
    _journal_undo(j4)
    _journal_undo(j1)
    assert xs.size == 0 and n == 0

test "a value created in one journal and changed in the next":
    j1 = _journal_new()
    xs = inJournal(j1, -> List.mutable(1))
    j2 = _journal_new()
    inJournal(j2, -> xs.add(2))
    assert _journal_size(j2) == 1
    _journal_undo(j2)
    assert repr(xs.toList) == repr([1])

test "tasks started inside a journal record into it":
    xs = List.mutable
    j = _journal_new()
    inJournal(j, -> (!xs.add(1)).value)
    assert xs.size == 1
    _journal_undo(j)
    assert xs.size == 0

test "without a journal, or with journal=null, nothing is recorded":
    xs = List.mutable
    j = _journal_new()
    t = Task.new(journal=j)
    t.run(-> Task.new(journal=null).run(-> xs.add(1)).value)
    t.value
    assert xs.size == 1
    assert _journal_size(j) == 0

test "an exempt value is never recorded":
    m = _journal_exempt(Map.mutable)
    xs = _journal_exempt(List.mutable)
    j = _journal_new()
    inJournal(j, -> m["a"] = 1; xs.add(1))
    assert _journal_size(j) == 0
    _journal_undo(j)
    assert m["a"] == 1 and xs.size == 1

# ---- tapes: outside effects done once, replayed after an undo ----

FILE = "/tmp/tl-spec-tape-$(io.pid).txt"

# run block like the live editor runs a statement: with a fresh journal, on the tape
statement = tape, block ->
    j = _journal_new()
    t = Task.new(journal=j, tape=tape)
    t.run(block)
    catch: e -> return "error: $(e?msg or e)", j
    return t.value, j

test "a file read is replayed after an undo, also when the file changed":
    io.File(FILE).write("one")
    tape = _tape_new()
    v1, j1 = statement(tape, -> io.File(FILE).readString)
    assert v1 == "one"
    assert _journal_stats(j1).live == 1
    _journal_undo(j1)
    io.File(FILE).write("two")
    v2, j2 = statement(tape, -> io.File(FILE).readString)
    assert v2 == "one"
    assert _journal_stats(j2).replayed == 1 and _journal_stats(j2).live == 0
    # without the undo it is a new read
    v3, j3 = statement(tape, -> io.File(FILE).readString)
    assert v3 == "two"

test "without a tape a read is done for real":
    io.File(FILE).write("one")
    v1, j1 = statement(null, -> io.File(FILE).readString)
    io.File(FILE).write("two")
    _journal_undo(j1)
    v2, j2 = statement(null, -> io.File(FILE).readString)
    assert v1 == "one" and v2 == "two"

test "stream reads replay as far as they were read, then read on":
    io.File(FILE).write("a\nb\nc\nd\n")
    tape = _tape_new()
    s = io.File(FILE).open(readonly=true)
    v1, j1 = statement(tape, -> [s.readLine, s.readLine])
    assert v1 == ["a", "b"]
    _journal_undo(j1)
    v2, j2 = statement(tape, -> [s.readLine, s.readLine, s.readLine])
    assert v2 == ["a", "b", "c"]
    assert _journal_stats(j2).replayed == 2 and _journal_stats(j2).live == 1
    v3, j3 = statement(tape, -> s.readLine)
    assert v3 == "d"
    s.close

test "an error is replayed":
    io.Path(FILE).unlink
    tape = _tape_new()
    v1, j1 = statement(tape, -> io.File(FILE).readString)
    assert v1.startsWith("error:")
    _journal_undo(j1)
    io.File(FILE).write("there now")
    v2, j2 = statement(tape, -> io.File(FILE).readString)
    assert v2 == v1

test "a write is done once, a different write is done again":
    tape = _tape_new()
    v1, j1 = statement(tape, -> io.File(FILE).write("mine"))
    _journal_undo(j1)
    io.File(FILE).write("theirs")
    v2, j2 = statement(tape, -> io.File(FILE).write("mine"))
    assert io.File(FILE).readString == "theirs"
    assert v2 == v1
    _journal_undo(j2)
    v3, j3 = statement(tape, -> io.File(FILE).write("other"))
    assert io.File(FILE).readString == "other"

test "commands run once":
    tape = _tape_new()
    v1, j1 = statement(tape, -> io.shell("echo $$RANDOM$$RANDOM"))
    _journal_undo(j1)
    v2, j2 = statement(tape, -> io.shell("echo $$RANDOM$$RANDOM"))
    assert v1 == v2
    assert _journal_stats(j2).replayed == 1

test "random numbers and time are the same after an undo":
    tape = _tape_new()
    v1, j1 = statement(tape, -> [random(1000_000), random(1000_000), [5, 6, 7, 8].randomize, time()])
    assert _journal_stats(j1).random >= 5
    _journal_undo(j1)
    v2, j2 = statement(tape, -> [random(1000_000), random(1000_000), [5, 6, 7, 8].randomize, time()])
    assert repr(v1) == repr(v2)
    v3, j3 = statement(tape, -> [random(1000_000), random(1000_000), time()])
    assert repr(v3) != repr(v2[:2] + [v2[4]])

test "io.effect records anything":
    tape = _tape_new()
    v1, j1 = statement(tape, -> io.effect(["mine", 1], -> "result"))
    _journal_undo(j1)
    v2, j2 = statement(tape, -> io.effect(["mine", 1], -> "other"))
    assert v1 == "result" and v2 == "result"
    assert _journal_stats(j2).replayed == 1

test "effects inside an effect are not recorded themselves":
    io.File(FILE).write("inner")
    tape = _tape_new()
    v1, j1 = statement(tape, -> io.effect(["outer"], -> io.File(FILE).readString))
    assert v1 == "inner" and _journal_stats(j1).live == 1
    # so reading the file in a later statement is its first read
    io.File(FILE).write("later")
    v2, j2 = statement(tape, -> io.File(FILE).readString)
    assert v2 == "later"

test "cleanup":
    io.Path(FILE).unlink

test "a paused journal stops its tasks until resumed":
    j = _journal_new()
    var $n = 0
    t = Task.new(journal=j)
    t.run(->
        !(loop: $n += 1; Task.yield)
        null
    )
    t.value
    5.times: Task.yield
    assert $n > 0
    _journal_pause(j)
    3.times: Task.yield
    at = $n
    5.times: Task.yield
    assert $n == at
    assert _journal_parked(j) == 1
    assert _journal_resume(j) == 1
    5.times: Task.yield
    assert $n > at
    _journal_pause(j) # leave it stopped

# runs the block in a task with a read-only journal: its value, or "threw"
readOnly = fn ->
    t = Task.new(100_000, journal=_journal_new(readonly=true))
    t.run(fn)
    try(t.value, "threw")

test "a read-only journal lets a task change only what it made itself":
    assert readOnly(-> xs = [1].mutable; xs.add(2); xs.toList) == [1, 2]
    assert readOnly(-> var n = 1; n += 1; n) == 2
    assert readOnly(-> m = Map.mutable; m["a"] = 1; m.toMap) == [a=1]
    assert readOnly(-> s = Set.mutable; s.add(3); s.toSet) == [|3|]

test "a read-only journal refuses changes to values from before it":
    xs = [1].mutable
    m = Map.mutable
    s = Set.mutable
    var $n = 0
    C = mutable { -> var count = 0 }
    c = C()
    assert readOnly(-> xs.add(2)) == "threw"
    assert readOnly(-> m["a"] = 1) == "threw"
    assert readOnly(-> s.add(1)) == "threw"
    assert readOnly(-> $n += 1) == "threw"
    assert readOnly(-> c.count = 1) == "threw"
    assert readOnly(-> io.effect(["x"], -> 1)) == "threw"
    assert xs.toList == [1] and m.isEmpty and s.isEmpty and $n == 0 and c.count == 0

test "random numbers in a read-only journal leave the state alone":
    _random_seed(42)
    a = random(1000)
    _random_seed(42)
    readOnly(-> random(1000))
    assert random(1000) == a

test "_mutable_version changes with every change":
    xs = [1].mutable
    v = _mutable_version(xs)
    xs.add(2)
    assert _mutable_version(xs) > v
    assert _mutable_version([1]) == null
    m = Map.mutable
    w = _mutable_version(m)
    m["a"] = 1
    assert _mutable_version(m) > w

test "journals track started tasks and can abort unfinished ones":
    j = _journal_new()
    var $c = null
    root = Task.new(journal=j).run:
        a = !1
        b = !2
        $c = !(Task.sleep(30); 3)
        a.value + b.value
    assert root.value == 3
    ts = _journal_tasks(j)
    # root + a + b + $c = 4 tasks started under j
    assert ts.size == 4
    2.times: Task.yield
    assert ts.count(t -> not t.isDone) == 1
    assert not $c.isDone
    aborted = _journal_abort(j)
    assert aborted == 1
    $c.result
    assert $c.isDone
    assert ts.count(t -> not t.isDone) == 0

test "limit pause resumes from quota without restarting":
    j = _journal_new()
    _journal_limit_pause(j, true)
    var $steps = 0
    var $starts = 0
    root = Task.new(300, journal=j).run:
        $starts += 1
        var i = 0
        while i < 400:
            $steps += 1
            i += 1
        $steps
    hit = _journal_wait(j, root)
    assert hit == "quota"
    assert $starts == 1
    mid = $steps
    assert mid > 0 and mid < 400
    assert not root.isDone
    # grant more quota until finished
    var $resumed = 0
    while true:
        $resumed += _journal_grant(j, 300, 0)
        w = _journal_wait(j, root)
        if w == "done": break
        assert w == "quota"
    assert $resumed >= 1
    assert root.value == 400
    assert $starts == 1
    assert $steps == 400

test "limit pause resumes from time limit without restarting":
    j = _journal_new()
    _journal_limit_pause(j, true)
    var $n = 0
    var $go = false
    root = Task.new(time=0.02, journal=j).run:
        while not $go: $n += 1
        $n += 1
    hit = _journal_wait(j, root)
    assert hit == "time"
    mid = $n
    assert mid > 0
    assert not root.isDone
    $go = true
    _journal_grant(j, 0, 1.0)
    assert _journal_wait(j, root) == "done"
    # the round it stopped in, if it was past the condition, and the last add
    assert root.value == mid + 1 or root.value == mid + 2

test "limit pause catches child task quota and resumes":
    j = _journal_new()
    _journal_limit_pause(j, true)
    var $n = 0
    root = Task.new(200, journal=j).run:
        child = !(
            var i = 0
            while i < 200:
                $n += 1
                i += 1
            $n
        )
        child.value
    hit = _journal_wait(j, root)
    assert hit == "quota"
    mid = $n
    assert mid > 0 and mid < 200
    while true:
        _journal_grant(j, 500, 0)
        if _journal_wait(j, root) == "done": break
    assert root.value == 200

test "aborting a limit-paused journal unwinds and undoes cleanly":
    j = _journal_new()
    _journal_limit_pause(j, true)
    var $n = 10
    root = Task.new(200, journal=j).run:
        loop: $n += 1
    assert _journal_wait(j, root) == "quota"
    assert $n > 10
    assert _journal_abort(j) == 1
    root.result
    assert root.isDone
    _journal_undo(j)
    assert $n == 10

test "explicit child limit inside limit-pausing journal still throws":
    j = _journal_new()
    _journal_limit_pause(j, true)
    root = Task.new(100_000, journal=j).run:
        inner = Task.new(50).run: loop: 1
        catch: e -> return e.msg
        inner.value
    assert _journal_wait(j, root) == "done"
    assert root.value == "Out of quota"

test "limit pause works across nested journal and scheduler (explore.check)":
    j = _journal_new()
    _journal_limit_pause(j, true)
    mutable class Box:
        var v = 0
        inc = -> v += 1
    root = Task.new(400, journal=j).run:
        explore.check(->
            b = Box()
            [!(b.inc), !(b.inc)]
        )
    var $pauses = 0
    while true:
        w = _journal_wait(j, root)
        if w == "done": break
        assert w == "quota"
        $pauses += 1
        _journal_grant(j, 500, 0)
    assert $pauses >= 1
    res = root.value
    assert res.ok and res.runs == 2

test "granting null calls removes call quota and leaves only time limit":
    j = _journal_new()
    _journal_limit_pause(j, true)
    root = Task.new(100, time=0.05, journal=j).run:
        var i = 0
        while i < 1000:
            i += 1
        i
    assert _journal_wait(j, root) == "quota"
    _journal_grant(j, null, 1.0)
    assert _journal_wait(j, root) == "done"
    assert root.value == 1000
