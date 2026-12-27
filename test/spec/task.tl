errorOf = t ->
    catch: e -> return e.msg
    t.value
    return null

test "task quota stops endless loops":
    t = Task.new(100_000)
    t.run: loop: 1 + 1
    assert errorOf(t) == "Out of quota"

test "task time stops endless loops, also ones that allocate":
    t = Task.new(time=0.1)
    t.run: loop: 1 + 1
    assert errorOf(t) == "Out of time"
    s = Task.new(time=0.1)
    s.run:
        var $s = "x"
        loop: $s = $s + "y"
    assert errorOf(s) == "Out of time"

test "task time counts running, not waiting, and cannot be caught away":
    t = Task.new(time=0.05)
    t.run:
        Task.sleep(0.2)
        42
    assert t.value == 42
    c = Task.new(time=0.05)
    c.run:
        catch: e -> loop: 1 + 1
        loop: 1 + 1
    assert errorOf(c) == "Out of time"
    assert try(Task.new(time=-1), "error") == "error"

test "deep recursion does not overflow the stack":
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

# the stack of where a task threw, for any value thrown (Task.errorStack), with the frames
failed = work ->
    # a function written as the argument (`failed(-> f())`) comes as the block
    run = work or args["block"]
    t = Task.new(100_000)
    t.run(-> run())
    try(t.value)
    t

test "errorStack of a thrown value that is not an Error":
    inner = n ->
        k = n * 10
        throw "boom $n"
    t = failed(-> inner(3))
    s = t.errorStack
    assert s and s.size >= 1
    assert s.frame(1).locals["k"] == 30
    assert isNumber(s.frame(1).offset)

test "errorStack of an Error is its stack":
    t = failed(-> Error("bad").throw)
    assert t.errorStack and t.errorStack.size >= 1

test "a value thrown again in the handler that caught it keeps where it was first thrown":
    deep = ->
        inDeep = 1
        throw "deep"
    again = ->
        catch: e -> throw e
        deep()
    s = failed(again).errorStack
    assert s.frame(1).locals["inDeep"] == 1

test "the same value thrown again outside a handler gets a new stack":
    one = ->
        inOne = 1
        throw "same"
    two = ->
        inTwo = 2
        throw "same"
    t = failed(->
        try(one())
        two()
    )
    assert t.errorStack.frame(1).locals["inTwo"] == 2

test "waiting for a task that failed keeps its stack":
    inner = ->
        inInner = 1
        throw "inside"
    t = !inner()
    w = failed(-> t.value)
    assert w.errorStack.frame(1).locals["inInner"] == 1

test "break and continue do not make a stack":
    t = Task.new
    t.run(-> [1, 2, 3].each: x -> if x == 2: break)
    t.value
    assert t.errorStack == null

test "Task.waitAll":
    assert Task.waitAll(List.fill(3): i -> !(i * 2)) == [2, 4, 6]
    assert Task.waitAll(!1, !2) == [1, 2]
    assert Task.waitAll([!1].mutable) == [1]
    assert Task.waitAll([]) == [] and Task.waitAll() == []
    var $done = 0
    tasks = List.fill(5): !(Task.yield; $done += 1)
    Task.waitAll(tasks)
    assert $done == 5
    assert try(Task.waitAll(!1, !(throw "boom")), "threw") == "threw"

test "task.result returns value or thrown value passively":
    # normal return (parked and already done)
    ok = !(Task.yield; 42)
    assert ok.result == 42
    assert ok.result == 42

    # thrown Error returned as-is without throwing
    errTask = !(Task.yield; Error("boom").throw)
    r = errTask.result
    assert r.class == Error.class and r.msg == "boom"
    assert errTask.result.class == Error.class

    # thrown non-Error returned as-is without wrapping or throwing
    strTask = !(Task.yield; throw "plain")
    assert strTask.result == "plain"
    assert strTask.result == "plain"
    assert strTask.errorStack and strTask.errorStack.size >= 1

    # one passive waiter and one throwing waiter on the same failing task
    shared = !(Task.yield; Task.yield; throw "oops")
    wPassive = !(shared.result)
    wThrow = !(try(shared.value, "caught"))
    assert wPassive.value == "oops"
    assert wThrow.value == "caught"

    # deadlock detection still applies to task.result
    var $a = null
    var $b = null
    $a = !(Task.yield; $b.result)
    $b = !(Task.yield; $a.result)
    ra = $a.result
    rb = $b.result
    assert ra isa DeadlockError and rb isa DeadlockError

test "child tasks inherit the original quota and time limit":
    t = Task.new(50_000)
    t.run:
        child = !(loop: 1 + 1)
        child.value
    assert errorOf(t) == "Out of quota"

    t2 = Task.new(time=0.05)
    t2.run:
        child = !(loop: 1 + 1)
        child.value
    assert errorOf(t2) == "Out of time"

    # Task.new(null, time=null) opts out of inherited limits
    t3 = Task.new(50_000)
    t3.run:
        child = Task.new(null, time=null).run:
            var i = 0
            while i < 60_000: i += 1
            i
        child.value
    assert t3.value == 60_000

test "Task.sleep pauses this task while others go on":
    start = time()
    order = List.mutable
    slow = !(Task.sleep(0.1); order.add("slow"))
    quick = !(Task.sleep(0.02); order.add("quick"))
    Task.waitAll(slow, quick)
    assert order.toList == ["quick", "slow"]
    assert time() - start >= 0.09
    assert Task.sleep(0) == null

test "Task.sleep wants a number":
    ["1", null].each: v -> assert try(Task.sleep(v), "threw") == "threw"
    assert try(Task.sleep(), "threw") == "threw"

test "sleep and wait are Task.sleep now":
    ["sleep(1)", "wait(1)"].each: code ->
        msg = (catch: e -> return e.msg
            code.eval)
        assert msg.find("Task.sleep"), msg
    assert io?wait == null

test "abort cancels a Task.sleep":
    start = time()
    t = !(Task.sleep(30); "finished")
    2.times: Task.yield
    t.abort
    r = t.result
    assert time() - start < 2
    assert r != "finished"

test "Task.new takes the function to run":
    assert Task.new(-> 5).value == 5
    assert Task.new(1000, -> 5).value == 5
    t = Task.new(1000): 6
    assert t.value == 6
    t2 = Task.new(limit=500): loop: 1
    assert try(t2.value, "quota") == "quota"

test "Task.new with wrong parameters throws":
    msg = f -> (catch: e -> return e.msg
        f()
        "nothing thrown")
    assert msg(-> Task.new("abc")).startsWith("limit must be")
    assert msg(-> Task.new(-1)).startsWith("limit must be")
    assert msg(-> Task.new(1, 2)).startsWith("Task.new takes")
    assert msg(-> Task.new(1, limit=2)).find("twice")
    assert msg(-> Task.new(depht=5)).find("no option 'depht'")
    assert msg(-> Task.new(depth=1.5)).startsWith("depth must be")
    assert msg(-> Task.new(trace=1)).startsWith("trace must be")
    assert msg(-> Task.new(journal=1)).startsWith("journal must be")
    assert msg(-> Task.new.run(5)).startsWith("run expects a function")
    assert msg(-> Task.new.run).startsWith("run expects a function")

test "abort cancels a task waiting on Queue.get and does not steal values":
    q = Queue.new
    aborted = !q.get
    Task.yield
    aborted.abort
    Task.yield
    assert aborted.isDone, "aborted task waiting on Queue.get is still stuck"
    live = !q.get
    Task.yield
    q.add("important")
    assert live.value == "important"

test "abort cancels a task waiting on Queue.add and does not deliver its value":
    q = Queue.new
    aborted = !q.add("stale")
    Task.yield
    aborted.abort
    Task.yield
    assert aborted.isDone, "aborted task waiting on Queue.add is still stuck"
    assert q.poll == null

test "abort cancels a task waiting on MsgQueue.get":
    mq = MsgQueue.new
    aborted = !(m = mq.get; m.reply("wrong"))
    Task.yield
    aborted.abort
    Task.yield
    assert aborted.isDone, "aborted task waiting on MsgQueue.get is still stuck"
    live = !(m = mq.get; m.reply("ok:" + m[1]))
    Task.yield
    assert mq.input.ping("hi") == "ok:hi"
    live.value

test "abort cancels a task waiting on another task's value":
    slow = !Task.sleep(30)
    waiter = !slow.value
    2.times: Task.yield
    waiter.abort
    2.times: Task.yield
    done = waiter.isDone
    slow.abort
    assert done, "aborted task waiting on Task.value stayed stuck"
