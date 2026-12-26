# tracing (src/trace.rs): a task with a trace records the runs of the bodies registered with
# _code_trace, the live editor's view of what the functions and blocks of a script did

# load source; trace each body given as offset -> [body, values, modes, errors, params] (see
# _code_trace) and the module's own code with sites (print sites per statement)
traced = source, bodies, sites(=null) ->
    m = compiler.load(source, _env)
    _module_codes(m.module).each: c ->
        { c[4] }: if sites: _code_trace(c[1], null, null, null, null, sites, null)
        {}:
            b = bodies.get(c[2], null)
            if b: assert _code_trace(c[1], b[1], b[2], b[3], b[4], null, b.get(5, null))
    m.frame.run

# run block in a task with a new trace: [value, runs]
inTrace = block ->
    t = _trace_new()
    task = Task.new(trace=t)
    task.run(block)
    v = try(task.value, "threw")
    return v, _trace_runs(t), t

test "_module_codes gives the code of each body, where it starts and its statements":
    m = compiler.load("x = 1\nf = n ->\n    a = n\n    a\nf", _env)
    codes = _module_codes(m.module)
    assert codes.map(c -> [c[2], c[3], c[4]]).sort == [[0, 3, true], [10, 2, false]]

test "a run records the value of each statement, and its parameters":
    f = traced("f = n ->\n    a = n * 2\n    b = a + 1\n    b * 10\nf", [4=[7, [11, 12, 13], [1, 1, 1], [11, 12, 13], [["n", 10]]]])
    v, runs = inTrace(-> f(3))
    assert v == 70
    run = runs[7][2]
    assert run[1].toMap == [10=3, 11=6, 12=7, 13=70]
    assert run[3] == 1 and run[4] == null and run[5] == 7

test "a body is traced only in a task with a trace":
    f = traced("f = n ->\n    n + 1\nf", [4=[7, [11], [1], [11]]])
    assert f(1) == 2
    _, runs = inTrace(-> f(1))
    assert runs[7][1] == 1

test "the first three and the last three runs are kept":
    f = traced("f = n ->\n    n * 10\nf", [4=[7, [11], [1], [11]]])
    v, runs = inTrace(-> 8.times(i -> f(i)))
    r = runs[7]
    assert r[1] == 8
    assert [r[2], r[3], r[4], r[5], r[6], r[7]].map(run -> run[1][11]) == [10, 20, 30, 60, 70, 80]
    # runs are numbered as they start
    assert r[7][7] == r[6][7] + 1 and r[7][7] == _trace_seq()

test "a block is a run in the run of the function it is in, also when a native calls it":
    source = "f = xs ->\n    ys = xs.map: x -> x + 1\n    ys.sum\nf"
    f = traced(source, [4=[7, [11, 12], [1, 1], [11, 12]], 25=[8, [21], [1], [21], [["x", 20]]]])
    v, runs = inTrace(-> [f([1, 2]), f([5])])
    assert v == [5, 6]
    first = runs[7][2]
    second = runs[7][3]
    assert first[2][8][1] == 2 and second[2][8][1] == 1
    assert first[2][8][2][1].toMap == [20=1, 21=2]
    assert second[2][8][2][1].toMap == [20=5, 21=6] and second[2][8][2][4] == second
    assert not runs.has(8)

test "the last statement keeps all its values when asked":
    f = traced("g = -> return 1, 2\nf = ->\n    g()\nf", [23=[7, [11], [2], [11]]])
    _, runs = inTrace(-> f())
    assert runs[7][2][1].toMap == [11=[1, 2], -11=2]

test "a return records what it returns":
    f = traced("f = n ->\n    if n > 2: return n, 0\n    n\nf", [4=[7, [11, 12], [1, 1], [11, 12]], 21=[8, [21], [3], [21]]])
    _, runs = inTrace(-> [f(5), f(1)])
    returned = runs[7][2][2][8][2]
    assert returned[1].toMap == [21=[5, 0], -21=2]
    assert runs[7][3][1][12] == 1

test "undefined is recorded as -point, in a list, with its cause":
    f = traced("f = ->\n    [1][5]\nf", [4=[7, [11], [1], [11]]])
    _, runs = inTrace(-> f())
    values = runs[7][2][1]
    assert values.keys.toList == [-11] and isUndefined(values[-11][1])
    why, _ = _undefined_cause(values[-11][1])
    assert why == "no index 5, the list has 1 element"

test "an error that unwinds a run is recorded at the statement it was at":
    source = "f = n ->\n    if n > 3: throw \"big: \$n\"\n    n\ng = n ->\n    f(n) + 1\n[f, g]"
    fg = traced(source, [4=[7, [0, 11], [0, 1], [10, 11]], 49=[8, [21], [1], [21]]])
    g = fg[2]
    v, runs = inTrace(-> [1, 5, 2, 3, 4].map(n -> try(g(n), 0)))
    assert v == [2, 0, 3, 4, 0]
    fruns = runs[7]
    # the runs that threw are kept besides the first and last three
    assert fruns[1] == 5 and fruns[8].keys == [|2, 5|]
    # [error, origin] at the error point of the statement: thrown in f, passed on by g
    assert fruns[8][2][9].toMap == [10=["big: 5", true]]
    assert runs[8][8][2][9].toMap == [21=["big: 5", false]]
    assert fruns[2][9] == null

test "break and continue are not recorded as errors":
    f = traced("f = ->\n    [1, 2, 3].each: x ->\n        if x == 1: continue\n        break\n    1\nf", [4=[7, [0, 11], [0, 1], [10, 11]], 25=[9, [0, 0], [0, 0], [20, 21]]])
    v, runs = inTrace(-> f())
    assert v == 1
    blocks = runs[7][2][2][9]
    assert blocks[1] == 2 and blocks[2][9] == null and blocks[3][9] == null

test "_trace_trap stops a task where a run starts, past its catch handlers":
    f = traced("f = n ->\n    n\nf", [4=[7, [11], [1], [11]]])
    _trace_trap([[7, 3]])
    v, runs = inTrace(->
        catch: e -> "caught"
        5.times: i -> f(i)
        "not trapped"
    )
    assert v == "threw" # the task waiting for it can catch it
    run = _trace_trapped()
    assert run[3] == 3 and runs[7][1] == 3 and run[1].isEmpty # stopped before its first statement
    assert _trace_trapped() == null
    _trace_trap(null)

test "a stopped trace records nothing more":
    f = traced("f = n ->\n    n\nf", [4=[7, [11], [1], [11]]])
    t = _trace_new()
    task = Task.new(trace=t)
    task.run: f(1)
    task.value
    _trace_stop(t)
    task2 = Task.new(trace=t)
    task2.run: f(2)
    task2.value
    assert _trace_runs(t)[7][1] == 1

test "tasks a traced task starts trace into the same trace":
    f = traced("f = n ->\n    n\nf", [4=[7, [11], [1], [11]]])
    _, runs = inTrace(-> (!f(1)).value + f(2))
    assert runs[7][1] == 2

test "_trace_returned tells a return from the code of a module":
    source = "f = -> return 1\nf()\nreturn 2\n3"
    m = compiler.load(source, _env)
    t = _trace_new()
    task = Task.new(trace=t)
    task.run: m.frame.run
    assert task.value == 2 and _trace_returned(t)
    m2 = compiler.load("f = -> return 1\nf()", _env)
    t2 = _trace_new()
    task2 = Task.new(trace=t2)
    task2.run: m2.frame.run
    assert task2.value == 1 and not _trace_returned(t2)

test "_trace_here gives the run and print site of the code that called the function calling it":
    here = _trace_here
    source = "f = ->\n    a = 1\n    here()\nf"
    m = compiler.load(source, {here=(-> _trace_here())}, _env)
    _module_codes(m.module).each: c ->
        if not c[4]: _code_trace(c[1], 7, [11, 12], [1, 1], [11, 12], [0, 5], null)
    f = m.frame.run
    v, runs = inTrace(-> f())
    assert isList(v) and v[2] == 5 and _same(v[1], runs[7][2])
    assert here() == null # this code has no trace

test "_values_of gives all values":
    two = -> return 1, 2
    assert _values_of(two()) == [1, 2]
    assert _values_of(3) == [3]

test "a frame of a stack has its run":
    f = traced("f = n ->\n    throw \"no\"\nf", [4=[7, [11], [1], [11]]])
    t = _trace_new()
    task = Task.new(trace=t)
    task.run: f(1)
    try(task.value, null)
    assert _same(task.errorStack.frame(1).run, _trace_runs(t)[7][2])

# load source with its bodies registered (as traced does), and breakpoints in front of statements:
# breaks offset -> [statement numbers]
withBreaks = source, bodies, breaks ->
    m = compiler.load(source, _env)
    _module_codes(m.module).each: c ->
        if c[4]: continue
        b = bodies.get(c[2], null)
        if not b: continue
        _code_trace(c[1], b[1], b[2], b[3], b[4], null, b.get(5, null), b.get(6, null), b.get(7, false))
        stmts = breaks.get(c[2], null)
        if stmts: _code_break(c[1], stmts)
    m.frame.run

test "a breakpoint stops a traced task in front of a statement, and it steps in, over and out":
    source = "f = n ->\n    a = n + 1\n    a * 2\ng = n ->\n    x = f(n)\n    x + 1\n[f, g]"
    fg = withBreaks(source, [4=[7, [11, 12], [1, 1], [11, 12]], 37=[8, [21, 22], [1, 1], [21, 22]]], [37=[1]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> fg[2](1))
    _break_wait()
    at = _break_stopped()
    # in front of g's first statement: its run has not recorded anything yet
    assert _same(at[1], t) and at[3] == 8 and at[4] == 1 and at[5] == 1
    assert at[2][1].isEmpty
    assert _break_stack().frame(1).function == "g" and _same(_break_stack().frame(1).run, at[2])
    # in: the first statement of f
    _break_set(1)
    _break_resume()
    _break_wait()
    at = _break_stopped()
    assert at[3] == 7 and at[4] == 1 and at[5] == 2
    # over: its next statement, the value of the one before is recorded
    _break_set(2, at[5])
    _break_resume()
    _break_wait()
    at = _break_stopped()
    assert at[3] == 7 and at[4] == 2 and at[2][1][11] == 2
    # out: back in g, after f returned
    _break_set(3, at[5])
    _break_resume()
    _break_wait()
    at = _break_stopped()
    assert at[3] == 8 and at[4] == 2 and at[5] == 1 and at[2][1][21] == 4
    # continue: no breakpoint is hit again, the task ends
    _break_set(0)
    _break_resume()
    assert t.value == 5 and _break_stopped() == null
    _break_set()

test "a deadlock stops a traced task as at a breakpoint, where it waits; it throws when it goes on":
    f = withBreaks("f = box ->\n    Task.yield\n    box[1].value\nf", [4=[7, [11, 12], [1, 1], [11, 12]]], [=])
    _break_set(0)
    b1 = List.mutable()
    b2 = List.mutable()
    t1 = Task.new(trace=_trace_new(true))
    t2 = Task.new(trace=_trace_new(true))
    t1.run(-> f(b2))
    t2.run(-> f(b1))
    b1.add(t1)
    b2.add(t2)
    _break_wait()
    at = _break_stopped()
    # t1 waits for t2, then t2 would wait for t1: it stops in front of its second statement
    assert _same(at[1], t2) and at[6] == "deadlock" and at[3] == 7 and at[4] == 2
    e = at[7][1]
    assert e.msg == "deadlock: task 1 waits for the result of task 2; task 2 waits for the result of task 1"
    assert _break_stack().frame(1).function == "f"
    assert not t1.isDone and not t2.isDone
    _break_set()
    _break_resume()
    thrown = t -> (catch: e -> return e
                   t.value)
    assert thrown(t2).msg == e.msg and thrown(t1).msg == e.msg

test "continue stops at the breakpoint again, in its next run":
    f = withBreaks("f = n ->\n    a = n * 2\n    a\nf", [4=[7, [11, 12], [1, 1], [11, 12]]], [4=[2]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> [1, 2, 3].map(f))
    seen = List.mutable()
    3.times:
        _break_wait()
        at = _break_stopped()
        seen.add(at[2][1][11])
        _break_resume()
    assert t.value == [2, 4, 6] and seen.toList == [2, 4, 6]
    _break_set()

test "stepping over a call that hits a breakpoint stops there":
    source = "f = n ->\n    a = n\n    a\ng = n ->\n    x = f(n)\n    x\n[f, g]"
    fg = withBreaks(source, [4=[7, [11, 12], [1, 1], [11, 12]], 29=[8, [21, 22], [1, 1], [21, 22]]], [29=[1], 4=[2]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> fg[2](1))
    _break_wait()
    at = _break_stopped()
    _break_set(2, at[5])
    _break_resume()
    _break_wait()
    at = _break_stopped()
    assert at[3] == 7 and at[4] == 2
    _break_set()
    _break_resume()
    assert t.value == 1

test "stepping never stops in front of a quiet statement, one not in the source":
    f = withBreaks("f = n ->\n    a = n\n    b = a\n    b\nf", [4=[7, [11, 12, 13], [1, 1, 1], [11, 12, 13], null, [2]]], [4=[1]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> f(1))
    _break_wait()
    at = _break_stopped()
    assert at[4] == 1
    _break_set(2, at[5])
    _break_resume()
    _break_wait()
    at = _break_stopped()
    assert at[4] == 3
    _break_set()
    _break_resume()
    assert t.value == 1

test "a disarmed breakpoint, a task without a trace or of a trace not made to break does not stop":
    f = withBreaks("f = n ->\n    a = n\n    a\nf", [4=[7, [11, 12], [1, 1], [11, 12]]], [4=[1]])
    _break_set()
    t = Task.new(trace=_trace_new())
    t.run(-> f(1))
    assert t.value == 1
    _break_set(0)
    t2 = Task.new
    t2.run(-> f(2))
    assert t2.value == 2
    t3 = Task.new(trace=_trace_new())
    t3.run(-> f(3))
    assert t3.value == 3
    _break_set()

test "stepping over the last statement of a function stops at its end, with what it returns":
    # ends: stepping stops at the end of f (the 8th of its registration)
    f = withBreaks("f = n ->\n    a = n + 1\n    a * 2\nf", [4=[7, [11, 12], [1, 1], [11, 12], null, null, true]], [4=[2]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> f(1))
    _break_wait()
    at = _break_stopped()
    assert at[4] == 2 and at[6] == null
    _break_set(2, at[5])
    _break_resume()
    _break_wait()
    at = _break_stopped()
    # after the last statement: one more than it has, its value recorded, what it returns
    assert at[4] == 3 and at[6] == "end" and at[7] == [4] and at[2][1][12] == 4
    _break_set(2, at[5])
    _break_resume()
    assert t.value == 4 and _break_stopped() == null
    _break_set()

test "stepping does not stop at the end of a body that does not end so (a block)":
    f = withBreaks("f = n ->\n    a = n + 1\n    a * 2\nf", [4=[7, [11, 12], [1, 1], [11, 12]]], [4=[2]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> f(1))
    _break_wait()
    _break_set(2, _break_stopped()[5])
    _break_resume()
    assert t.value == 4 and _break_stopped() == null
    _break_set()

test "a breakpoint at the end of a body stops there, every run":
    f = withBreaks("f = n ->\n    a = n + 1\n    a * 2\nf", [4=[7, [11, 12], [1, 1], [11, 12]]], [4=[3]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> [1, 2].map(f))
    seen = List.mutable()
    2.times:
        _break_wait()
        at = _break_stopped()
        assert at[4] == 3 and at[6] == "end"
        seen.add(at[7][1])
        _break_resume()
    assert t.value == [4, 6] and seen.toList == [4, 6]
    _break_set()

test "stepping over a return stops when it worked out what it returns, then it returns":
    g = withBreaks("g = n ->\n    return n * 3, 1\n    0\ng", [4=[7, [11, 12], [3, 1], [11, 12], null, null, true]], [4=[1]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> g(2))
    _break_wait()
    at = _break_stopped()
    assert at[4] == 1 and at[6] == null
    _break_set(2, at[5])
    _break_resume()
    _break_wait()
    at = _break_stopped()
    assert at[4] == 1 and at[6] == "return" and at[7] == [6, 1] and at[5] == 1
    _break_set(2, at[5])
    _break_resume()
    assert t.value == 6 and _break_stopped() == null
    _break_set()

test "a task stopped at a return goes on when disarmed, and does not stop again":
    g = withBreaks("g = n ->\n    return n * 3\n    0\ng", [4=[7, [11, 12], [3, 1], [11, 12], null, null, true]], [4=[1]])
    _break_set(0)
    t = Task.new(trace=_trace_new(true))
    t.run(-> [g(2), g(3)])
    _break_wait()
    _break_set(1)
    _break_resume()
    _break_wait()
    assert _break_stopped()[6] == "return"
    _break_set()
    _break_resume()
    assert t.value == [6, 9] and _break_stopped() == null

codeOf = m -> _module_codes(m.module).filter(c -> c[2] == 4)[1][1]

test "a task with swap runs other code for a function, also when it calls itself":
    f = compiler.load("f = n ->\n    if n <= 0: return 0\n    n + f(n - 1)\nf", _env).frame.run
    g = compiler.load("f = n ->\n    if n <= 0: return 0\n    2 * n + f(n - 1)\nf", _env)
    t = Task.new(swap=[[f, codeOf(g)]])
    t.run(-> f(3))
    assert t.value == 12
    # the tasks it starts swap too, other tasks run the code as it was
    t2 = Task.new(swap=[[f, codeOf(g)]])
    t2.run(-> (!f(2)).value)
    assert t2.value == 6 and f(3) == 6

test "swap to a String throws it":
    f = compiler.load("f = n -> n + 1\nf", _env).frame.run
    t2 = Task.new(swap=[[f, "'f' is not known"]])
    t2.run(-> f(1))
    assert try(t2.value, "x") == "x" and t2.errorStack
    assert try(Task.new(swap=[[1, 2]]), "bad") == "bad"
