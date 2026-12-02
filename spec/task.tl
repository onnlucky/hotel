errorOf = t ->
    catch: e -> return e.msg
    t.value
    return null

test "task quota stops endless loops":
    t = Task.new(100_000)
    t.run: loop: 1 + 1
    assert errorOf(t) == "Out of quota"

test "deep recursion does not overflow the C stack":
    f = n ->
        if n == 0: return 0
        f(n - 1) + 1
    t = Task.new
    t.run(-> f(50_000))
    assert t.value == 50_000

test "deep recursion works in tasks spawned with !":
    f = n ->
        if n == 0: return 0
        f(n - 1) + 1
    t = !f(20_000)
    assert t.value == 20_000

test "endless recursion is stopped by quota":
    f = n -> f(n + 1) + 1
    t = Task.new(200_000)
    t.run(-> f(0))
    assert errorOf(t) == "Out of quota"

test "endless recursion is stopped by depth":
    f = n -> f(n + 1) + 1
    t = Task.new(depth=1000)
    t.run(-> f(0))
    assert errorOf(t) == "Out of recursion"

test "depth limits recursion, not iteration":
    f = n ->
        if n == 0: return 0
        f(n - 1) + 1
    ok = Task.new(depth=100)
    ok.run(-> 1000.times(i -> f(50)))
    assert errorOf(ok) == null
    deep = Task.new(depth=100)
    deep.run(-> f(200))
    assert errorOf(deep) == "Out of recursion"

test "tasks inherit the depth limit":
    f = n -> f(n + 1) + 1
    t = Task.new(depth=500)
    t.run(->
        child = !f(0)
        child.value
    )
    assert errorOf(t) == "Out of recursion"

test "stacktraces of very deep stacks are shortened":
    f = n ->
        if n == 0: return Task.stacktrace
        f(n - 1)
    trace = Task.new(depth=10_000).run(-> f(5000)).value
    assert trace.size < 100
    file, fn, line = trace.get(51)
    assert file == "..."
