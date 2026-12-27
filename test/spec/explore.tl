# Controlled task scheduler (_scheduler_new) and systematic schedule explorer (explore.check)

mutable class Fork(id):
    var holder = null
    pickUp = who ->
        holder = who
        args.block
        holder = null

class Philosopher(id, leftFork, rightFork):
    think = -> Task.yield
    dine = decideOrder ->
        first, second = decideOrder(leftFork, rightFork)
        think()
        first.pickUp id:
            think()
            second.pickUp id:
                think()
        "ate"

leftThenRight = a, b -> return a, b

lowerFirst = a, b ->
    { a.id < b.id }: return a, b
    {             }: return b, a

randomFirst = a, b ->
    { [false, true].random() }: return a, b
    {                        }: return b, a

test "controlled scheduler runs child tasks in chosen order and undoes via journal":
    log = List.mutable()
    j = _journal_new()
    s = _scheduler_new()

    root = Task.new(journal=j, scheduler=s).run:
        a = Task.new.run:
            log.add("a1")
            Task.yield
            log.add("a2")
        b = Task.new.run:
            log.add("b1")
            Task.yield
            log.add("b2")
        a.value
        b.value
        "done"

    r = s.step(root)
    assert r.event == "wait"
    assert s.ready.size == 2
    ta = s.ready[1]
    tb = s.ready[2]

    # Step b before a
    assert s.step(tb).event == "lock"
    assert s.step(tb).event == "yield"
    assert s.step(ta).event == "lock"
    assert s.step(ta).event == "yield"
    while not s.ready.isEmpty:
        s.step(s.ready[1])
    assert root.isDone and root.value == "done"
    assert log.toList[1] == "b1" and log.toList[2] == "a1"

    _journal_undo(j)
    assert log.toList == []

test "controlled scheduler can force random(n) outcomes":
    s = _scheduler_new()
    t = Task.new(scheduler=s).run:
        [false, true].random()
    r = s.step(t)
    assert r.event == "random" and r.target == 2
    assert s.pending(t).kind == "random" and s.pending(t).target == 2
    assert s.step(t, 1).target == true

test "controlled tasks interoperate safely with uncontrolled tasks on shared locks":
    mutable class Box():
        var v = 0
        hold = n ->
            v = n
            Task.yield
            args.block if args["block"]
            v

    box = Box()
    s = _scheduler_new()

    # Uncontrolled task holds box, controlled task waits on it
    u = !box.hold(42):
        5.times: Task.yield
    Task.yield
    assert _same(s.owner(box), u)

    c = Task.new(scheduler=s).run:
        box.hold(99)
    assert s.step(c).event == "lock"
    assert s.step(c).event == "wait"
    assert s.wait == true
    assert s.step(c).event == "yield"
    r = s.step(c)
    assert r.event == "done" and r.target == 99
    assert u.value == 42

    # Controlled task holds box, uncontrolled task waits on it
    c2 = Task.new(scheduler=s).run:
        box.hold(7):
            Task.yield
    assert s.step(c2).event == "lock"
    assert s.step(c2).event == "yield"
    assert _same(s.owner(box), c2)

    u2 = !box.hold(88)
    Task.yield
    assert not u2.isDone
    while not s.ready.isEmpty:
        s.step(s.ready[1])
    assert c2.value == 7 and u2.value == 88

test "journal undo restores mutable class fields":
    f = Fork(1)
    j = _journal_new()
    t = Task.new(journal=j).run:
        f.pickUp(99):
            assert f.holder == 99
            throw "boom"
    assert t.result == "boom"
    assert f.holder == 99
    _journal_undo(j)
    assert f.holder == null

test "explore finds deadlock in leftThenRight dining philosophers (N=5)":
    forks = List.fill(5): i -> Fork(i)
    phils = List.fill(5): i -> Philosopher(i, forks[i], forks.get(i + 1, wrap=true))
    r = explore.check:
        phils.map(p -> !p.dine(leftThenRight)).map(t -> t.result)
    assert not r.ok
    assert r.failures[1].failure.error isa DeadlockError
    forks.each: f -> assert f.holder == null

test "explore finds deadlock in leftThenRight even without Task.yield":
    class FastPhil(id, leftFork, rightFork):
        dine = decideOrder ->
            first, second = decideOrder(leftFork, rightFork)
            first.pickUp id:
                second.pickUp id:
                    "ate"
    forks = List.fill(5): i -> Fork(i)
    phils = List.fill(5): i -> FastPhil(i, forks[i], forks.get(i + 1, wrap=true))
    r = explore.check:
        phils.map(p -> !p.dine(leftThenRight)).map(t -> t.result)
    assert not r.ok
    assert r.failures[1].failure.error isa DeadlockError
    forks.each: f -> assert f.holder == null

test "explore finds deadlock in randomFirst dining philosophers (N=5)":
    forks = List.fill(5): i -> Fork(i)
    phils = List.fill(5): i -> Philosopher(i, forks[i], forks.get(i + 1, wrap=true))
    r = explore.check:
        phils.map(p -> !p.dine(randomFirst)).map(t -> t.value)
    assert not r.ok
    assert r.failures[1].failure.error isa DeadlockError
    forks.each: f -> assert f.holder == null

test "explore proves lowerFirst dining philosophers deadlock-free (N=5)":
    forks = List.fill(5): i -> Fork(i)
    phils = List.fill(5): i -> Philosopher(i, forks[i], forks.get(i + 1, wrap=true))
    r = explore.check:
        phils.map(p -> !p.dine(lowerFirst)).map(t -> t.value)
    assert r.ok and not r.truncated
    forks.each: f -> assert f.holder == null

test "explore finds rare deadlock gated behind random(4) == 3":
    a = Fork(1)
    b = Fork(2)
    r = explore.check:
        t1 = Task.new.run:
            a.pickUp 1:
                b.pickUp 1: "ok"
        t2 = Task.new.run:
            if random(4) == 3:
                b.pickUp 2:
                    a.pickUp 2: "ok"
            else:
                a.pickUp 2:
                    b.pickUp 2: "ok"
        t1.value
        t2.value
    assert not r.ok
    assert r.failures[1].failure.error isa DeadlockError

test "explore finds sneaky deadlock between lock holder waiting on task and immutable field read":
    f = Fork(1)
    r = explore.check:
        t2 = Task.new.run:
            f.id
        t1 = Task.new.run:
            f.pickUp 1:
                t2.value
        t1.value
        t2.value
    assert not r.ok
    assert r.failures[1].failure.error isa DeadlockError

test "explore finds data-dependent deadlock":
    mutable class Flag():
        var reversed = false
        flip = -> reversed = true
        isReversed = -> reversed
    flag = Flag()
    a = Fork(1)
    b = Fork(2)
    r = explore.check:
        t1 = Task.new.run:
            flag.flip()
            a.pickUp 1:
                b.pickUp 1: "ok"
        t2 = Task.new.run:
            if flag.isReversed():
                b.pickUp 2:
                    a.pickUp 2: "ok"
            else:
                a.pickUp 2:
                    b.pickUp 2: "ok"
        t1.value
        t2.value
    assert not r.ok
    assert r.failures[1].failure.error isa DeadlockError

test "explore detects non-lock stuck state (MsgQueue deadlock)":
    r = explore.check:
        Task.current.get
    assert not r.ok
    assert r.failures[1].failure.kind == "deadlock"

test "a scheduler that waits sees that what went on outside ended without waking a task":
    # in a program of its own: other specs can leave something going on, and this ended the program
    path = "/tmp/tl-explore-spec-$(_unique()).tl"
    io.File(path).write("""
        s = _scheduler_new()
        t = Task.new(scheduler=s).run: Task.current.get
        other = !Task.sleep(0.05)
        while not s.ready.isEmpty: s.step(s.ready[1])
        print "wait: \$(s.wait)"
        # io goes on after it
        print io.shell("echo hi").trim
        # and explore says the same as when nothing else goes on
        other2 = !Task.sleep(0.05)
        r = explore.check: Task.current.get
        print r.failures[1].failure.kind
        """)
    out = io.shell("'$(system.exe)' $path 2>&1; true").trim
    io.Path(path).unlink
    assert out == "wait: false\nhi\ndeadlock"
