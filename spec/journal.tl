# undo journals: a task with a journal records the var slots, Arrays and HashMaps it changes,
# and _journal_undo puts them back

inJournal = j, block ->
    t = Task.new(journal=j)
    t.run(block)
    t.value

test "undo puts back an Array":
    xs = Array.new([1, 2, 3])
    j = _journal_new()
    inJournal(j, ->
        xs.add(4)
        xs[1] = 10
        xs.remove(2)
        xs.reverse
    )
    assert repr(xs.toList) == repr([4, 3, 10])
    assert _journal_size(j) == 1
    _journal_undo(j)
    assert repr(xs.toList) == repr([1, 2, 3])
    assert _journal_size(j) == 0

test "undo puts back a cleared and popped Array":
    xs = Array.new([1, 2, 3])
    j = _journal_new()
    inJournal(j, -> xs.pop; xs.clear; xs.add(9))
    assert repr(xs.toList) == repr([9])
    _journal_undo(j)
    assert repr(xs.toList) == repr([1, 2, 3])

test "undo puts back a HashMap":
    m = HashMap.new({a=1, b=2})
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

test "undo puts back a cleared HashMap and one filled by its block":
    m = HashMap.new({a=1})
    g = HashMap.new: k -> Array.new
    j = _journal_new()
    inJournal(j, ->
        m.clear
        g["x"].add(1)
    )
    assert m.size == 0 and g.size == 1
    _journal_undo(j)
    assert m["a"] == 1 and g.size == 0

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
        xs = Array.new
        m = HashMap.new
        var n = 0
        100.times: xs.add(1); m[n] = n; n += 1
        [xs, m, n]
    )
    assert res[1].size == 100 and res[2].size == 100 and res[3] == 100
    assert _journal_size(j) == 0

test "a value is recorded once per journal":
    xs = Array.new
    j = _journal_new()
    inJournal(j, -> 1000.times: xs.add(1))
    assert _journal_size(j) == 1
    _journal_undo(j)
    assert xs.size == 0

test "journals undo in reverse order step by step":
    xs = Array.new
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
    xs = inJournal(j1, -> Array.new([1]))
    j2 = _journal_new()
    inJournal(j2, -> xs.add(2))
    assert _journal_size(j2) == 1
    _journal_undo(j2)
    assert repr(xs.toList) == repr([1])

test "tasks started inside a journal record into it":
    xs = Array.new
    j = _journal_new()
    inJournal(j, -> (!xs.add(1)).value)
    assert xs.size == 1
    _journal_undo(j)
    assert xs.size == 0

test "without a journal, or with journal=null, nothing is recorded":
    xs = Array.new
    j = _journal_new()
    t = Task.new(journal=j)
    t.run(-> Task.new(journal=null).run(-> xs.add(1)).value)
    t.value
    assert xs.size == 1
    assert _journal_size(j) == 0
