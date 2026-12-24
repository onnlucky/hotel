# what the interpreter does itself, without making a call, does the same as the call

class P(x, y):
    sum = -> x + y * 2

test "operators as targets, arguments and elements":
    f = a, b -> [(a - b).abs, (a * b - 1).abs * 255, (a + b).abs].max
    assert f(3, 5) == 14 * 255
    assert f(1.5, 0.5) == 63.75
    g = xs, i -> [xs[i + 1], xs[(i - 1) * 2 % 3], "ab"[i % 2 + 1].size + i]
    assert g([1, 2, 3], 2) == [3, 2, 3]
    assert P(1, 2 * 3).sum == 13
    assert 2 == (P(1, 2).x + 1).abs

test "operators on ints of var, argument, and those of the functions around it":
    f = a ->
        var n = 10
        g = b -> [a + b * n, n % b - a, a < b, a == n, n - 1 >= b]
        g(4)
    assert f(3) == [43, -1, true, false, true]
    assert f(3.5) == [43.5, -1.5, true, false, true]

test "an int that gets too big, and a modulo by zero":
    f = a, b -> a * b + 1
    assert f(4_000_000_000, 4_000_000_000) == 16_000_000_000_000_000_001
    g = a, b -> 1 + a % b
    assert try(g(1, 0), "zero") == "zero"
    var n = 9_223_372_036_854_775_807
    n += 1
    assert n == 9_223_372_036_854_775_808

test "every endless program stops, at the same point each time":
    mutable class Counter(var n):
        inc = -> n += 1
    rec = n, tick ->
        tick()
        goto rec(n + 1, tick)
    deep = n, tick ->
        tick()
        1 + deep(n + 1, tick)
    # each calls tick now and then, so where it stops shows
    programs = [
        (tick -> (loop: tick())),
        (tick -> (var i = 0; loop: tick() if 0 == (i += 1) % 7)),
        (tick -> (var i = 0; while i >= 0: tick() if 0 == (i += 1) % 7)),
        (tick -> (var i = 0; while 0 < (i += 1): tick() if i % 7 == 0)),
        (tick -> (m = [1].mutable; loop: m[1] += 1; tick() if m[1] % 5 == 0)),
        (tick -> (c = Counter(1); loop: tick() if c.inc % 5 == 0)),
        (tick -> (loop: try([1].nosuch, tick()))),
        (tick -> (1.to(1_000_000_000): i -> tick() if i % 3 == 0)),
        (tick -> rec(1, tick)),
        (tick -> deep(1, tick))
    ]
    # how many ticks until it stopped, and how
    stops = program, t ->
        var n = 0
        t.run(-> program(-> n += 1))
        how = (catch: e -> return e.msg
               t.value)
        [n, how]
    programs.each: program ->
        first = stops(program, Task.new(1000))
        assert first[1] > 0 and first[2] == "Out of quota"
        assert stops(program, Task.new(1000)) == first
        assert stops(program, Task.new(1000, trace=_trace_new())) == first
        assert stops(program, Task.new(1000, journal=_journal_new())) == first
        assert stops(program, Task.new(time=0.01))[2] == "Out of time"

test "a loop whose body makes no call of its own stops, and lets others run":
    [(-> (loop: null)), (-> loop(identity)), (-> while(true, 5)), (-> while(true, identity)),
     (-> (while true: 1 + 1)), (-> (var i = 0; while i >= 0: i += 1))].each: endless ->
        assert try(Task.new(1000).run(endless).value, "stopped") == "stopped"
        assert try(Task.new(time=0.01).run(endless).value, "stopped") == "stopped"
        t = Task.new.run(endless)
        3.times: Task.yield
        t.abort
        assert try(t.value, "stopped") == "stopped"

test "== on what is not a number":
    eq = a, b -> [a == b, a != b]
    same = [true, false]
    other = [false, true]
    assert eq("ab", "a" + "b") == same
    assert eq("ab", "b") == other
    assert eq(null, false) == other
    assert eq(null, null) == same
    assert eq([1], "a") == other
    assert eq([1, "a"], [1, "a"]) == same
    assert eq(1, 1.0) == same
    m = [=]
    assert [m["a"] == undefined, m["a"] != undefined, m["a"] == null, 1 != m["a"]] == [true, false, false, true]

test "a missing member skips the calls on it":
    o = {a={b=1}}
    assert o?c?d == null
    assert o?c.d.e == null
    assert o?c.d(1 + 2, [3].size).e(4) == null
    assert o?a.b == 1
    assert [o?c.d, 1] == [null, 1]
    assert [{ o?c }: 1] == [null]
    assert 5 == (o?c or 5)
    # as a condition of guards it is false like any other, whatever the guards are a part of
    first = -> return { o?c }: 1
                      { }: 2
    assert first() == 2
    many = [{ o?c }: 1
            { }: 2]
    assert many == [2]
    several = { o?c }: 1
              { o?c.d }: 2
              { o?a.b }: 3
    assert several == 3
    joined = "k" + ({ o?c.d }: 1
                    { }: 2)
    assert joined == "k2"
    var n = 1
    n += ({ o?c.d }: 1
          { }: 2)
    assert n == 3

test "an operator with a call on its left reads its right side after it":
    var n = 1
    bump = -> (n += 1; n)
    assert (bump() + n) == 4
    assert (bump() * 2) == 6
    assert ("n" + bump() + n) == "n44"

test "an op-assign of what a call gives reads the var after the call":
    var n = 1
    set = -> (n = 10; 5)
    n += set()
    assert n == 15
    var s = "a"
    s += "b".upper
    assert s == "aB"

test "an index that is a var, on a list and a mutable one":
    xs = [1, 2, 3]
    ms = xs.mutable
    i = 2; last = -1; past = 4
    assert [xs[i], ms[i], xs[last], ms[last]] == [2, 2, 3, 3]
    assert isUndefined(xs[past])
    assert isUndefined(ms[past])

test "if gives what is chosen, however it is called":
    yes = -> true
    size = n ->
        if n > 10: "big"
        else if yes() and n > 5: "middle"
        else: "small"
    assert [size(11), size(6), size(1)] == ["big", "middle", "small"]
    assert if(1 > 2, "a", "b") == "b"
    assert if(yes(), "a") == "a"
    assert if(1 > 2, "a") == null
    assert if(1 > 2, block="a", else=(-> "c")) == "c"
    assert if(block="a", 1 < 2) == "a"
    assert isFunction(if(yes(), (-> 1)))
    assert if([1][2], "a", "b") == "b"
    several = n ->
        if n: return 1, 2
        else: return 3, 4
    a, b = several(true)
    c, d = several(false)
    assert [a, b, c, d] == [1, 2, 3, 4]
    # nested in a condition, an argument, a goto
    assert if(if(yes(), false, true), 1, if(yes(), 2, 3)) == 2
    down = n -> if(n > 0, (goto down(n - 1)), "done")
    assert down(20_000) == "done"

test "an if of another name or meaning is a call like any other":
    var seen = 0
    chosen = if
    assert chosen(true, seen += 1) == 1
    own = ->
        if = (cond, &then -> [cond, then()])
        r = if(1 > 2, seen += 1)
        r
    assert own() == [false, 2]

test "a block of an if has its own vars, for each time it runs":
    fs = List.mutable
    1.to(3): i ->
        if i != 2:
            var n = i * 10
            fs.add(-> n += 1)
            n += 5
    assert fs.map(f -> f()) == [16, 36]
    assert fs.map(f -> f()) == [17, 37]
    # and a catch; args are those of the function
    g = a ->
        if a > 0:
            catch: e -> "caught $e"
            throw "x"
            1
    f = a ->
        n = (if a > 0: args.size)
        got = g(a)
        [n, args.size, got]
    assert f(1, 2) == [2, 2, "caught x"]

test "an error in an if has the lines of its blocks and values":
    lines = f ->
        t = Task.new.run(f)
        t.result
        s = t.errorStack
        s.frame(1).line - s.frame(2).line
    block = ->
        if 1 > 0:
            [1].nosuch
    assert lines(block) == 1
    value = ->
        x = 1
        x.nosuch if x > 0
    assert lines(value) == 0

test "the function of a block that ran is there when asked for, one for each run":
    f = n ->
        if n > 0:
            var m = n
            f(n - 1)
            Error("end").throw
        { n == 0 }:
            Error("end").throw
    trace = (catch: e -> return e.stack
             f(1))
    fnOf = i -> Object.get(trace.frame(i), "fn")
    fns = 1.to(4).map(fnOf)
    assert fns.all(isFunction)
    assert 1.to(4).map(fnOf) == fns
    assert fns[1] != fns[3] and fns[2] == fns[4] # two blocks, f twice
    assert trace.frame(3).locals["m"] == 1

test "a block that only reads a value gives that":
    var v = 1
    f = a ->
        b = a + 1
        g = i ->
            { i == 1 }: a
            { i == 2 }: b
            { i == 3 }: i
            { i == 4 }: v
            { i == 5 }: "text"
            { i == 6 }: null
            { i == 7 }: true
            {        }: -1
        1.to(8).map: i -> g(i)
    assert f(1) == [1, 2, 3, 1, "text", null, true, -1]
    v = 5
    assert f(2)[4] == 5
    this_ = {x=3, get=(-> if(true, block=(-> this)))}
    assert this_.get.x == 3

test "a return goes to its function, from any block, value or loop":
    f = n, xs ->
        return if n == 0
        return n * 10 if n == 1
        if n == 2: return xs
        if n == 3:
            if xs: return 1, 2
        { n == 4 }: return "four"
        if n == 5:
            v = (if xs: return "inner"; 3)
            return v
        xs.each: x ->
            if x > 1:
                while true:
                    return x if n == 6
                    { x > 2 }: return -x
                    break
        if n == 7: catch: e -> return "caught $e"
        catch: e -> return "caught in f $e"
        throw "it" if n == 8
        "end"
    xs = [1, 2, 3]
    assert [f(0, xs), f(1, xs), f(2, xs), f(4, xs), f(5, xs)] == [null, 10, xs, "four", "inner"]
    a, b = f(3, xs)
    assert [a, b] == [1, 2]
    assert [f(6, xs), f(7, xs), f(8, []), f(9, [])] == [2, -3, "caught in f it", "end"]
    # from a block that is kept, after its function ended
    kept = -> (-> if true: return 5)
    assert kept()() == 5
    # from a block another function runs
    twice = (fn -> [fn(), fn()])
    g = -> twice(-> if true: return 1)
    assert g() == [1, 1]
    h = ->
        [1].each: x -> if true: return x
        2
    assert h() == 1

test "loops go on and stop from anywhere in them":
    seen = List.mutable
    var i = 0
    while i < 6:
        i += 1
        continue if i == 2
        if i == 3: continue
        { i == 5 }: break
        seen.add(i)
    assert seen.toList == [1, 4]
    # nested, each its own
    var out = ""
    [1, 2, 3].each: a ->
        [1, 2, 3].each: b ->
            break if b == a
            var n = 0
            loop:
                n += 1
                continue if n < b
                break
            out += "$a$b$n "
        continue
    assert out == "211 311 322 "
    # a condition that is more than an operator, that throws, or that is a value
    var left = 3
    more = -> (left -= 1) >= 0
    var rounds = 0
    while more() and rounds < 10: rounds += 1
    assert rounds == 3
    no = x -> throw x
    bad = ->
        catch: e -> "caught $e"
        while no("cond"): 1
    assert bad() == "caught cond"
    while null: throw "never"
    nothing = while false: 1
    assert nothing == null
    # vars of a block are new each round, also when kept
    fs = List.mutable
    var k = 0
    while k < 3:
        k += 1
        var own = k
        fs.add(-> own += 1)
    assert fs.map(f -> f()) == [2, 3, 4]
    assert fs.map(f -> f()) == [3, 4, 5]
    # a handler in a round is for that round, and sees a break of its own block
    var caught = 0
    var j = 0
    while j < 4:
        j += 1
        catch: e -> caught += 1
        throw "x" if j < 4
    assert [j, caught] == [4, 3]

test "and and or give a side as it is, and evaluate the right one only when it is needed":
    var asked = 0
    ask = v ->
        asked += 1
        v
    values = [true, false, null, 0, "", "a", 2]
    values.each: a ->
        values.each: b ->
            asked = 0
            both = a and ask(b)
            either = a or ask(b)
            assert [both, either, asked] == if(a, [b, a, 1], [a, b, 1])
    f = n ->
        n > 1 and n * 2 or n + 1 > 1 and "one" or "none"
    assert [f(2), f(1), f(0)] == [4, "one", "none"]
    g = n ->
        big = n > 1 or n > 0 and 5
        big
    assert [g(0), g(1), g(2)] == [false, 5, true]
    assert 5 == ([1][2] or 5)
    assert isUndefined([1][2] and 5)
    assert isUndefined(null or [1][2])

test "a constructor sets each field once, in order, with a value":
    class Both(x):
        x2 = x * 2
        y = [x, x2]
    b = Both(3)
    assert b.x == 3 and b.x2 == 6 and b.y == [3, 6]
    class Twice(local x):
        extend Both(x)
        x = 5
    e = try(Twice(1), null)
    assert e == null
    class Nothing(x):
        y = x.get(9)
    message = (catch: e -> return "$e"
               Nothing([1]))
    assert message.find("Nothing.y cannot be undefined")
    assert (try(Nothing([1]), "failed")) == "failed"

test "the value of a field runs code, before the field is there":
    class Early(x):
        a = this.x + 1
        b = (catch: e -> return "$e"
             this.c)
        c = [1, 2].map(n -> n + a)
        d = { x > 1 }: "many"
            {       }: "one"
    e = Early(1)
    assert e.a == 2 and e.c == [3, 4] and e.d == "one"
    assert e.b.find("Early.c is not set yet")
    assert Early(2).d == "many"

test "an object is freed as its constructor fails, and the class still works":
    class Fails(x, y):
        z = { x > y }: throw "no"
            {       }: x
    assert (try(Fails(2, 1), "failed")) == "failed"
    assert Fails(1, 2).z == 1
    assert "$(Fails(y=5, x=4))" == "Fails(x=4, y=5, z=4)"

test "a constructor under a quota and a depth stops as other calls do":
    class Node(n):
        next = { n > 0 }: Node(n - 1)
               {       }: null
    t = Task.new(200)
    t.run: 100.times: Node(3)
    assert (try(t.value, "stopped")) == "stopped"
    t2 = Task.new(depth=50)
    t2.run: Node(100)
    assert (try(t2.value, "deep")) == "deep"
    assert Node(100).next.next.n == 98

test "a method of a mutable object holds its lock till it returns or throws":
    mutable class Holder(var n(=0)):
        fail = -> throw "no"
        nested = -> (inc; inc; n)
        inc = -> n += 1
        slow = ->
            before = n
            Task.yield
            n = before + 1
    h = Holder()
    assert (try(h.fail, "failed")) == "failed"
    assert h.nested == 2
    Task.waitAll(List.fill(5): !h.slow)
    assert h.n == 7
    assert not _locked_by_other(h)

test "a constructor of a mutable class may start tasks that wait for the object":
    mutable class Waits(var n(=0)):
        t = !(inc)
        inc = -> n += 1
        this.n = 5
    w = Waits()
    w.t.value
    assert w.n == 6

test "a goto to the function of a loop gives its arguments to that round only":
    seen = List.mutable
    var n = 0
    f = x(=0), y(=0) ->
        n += 1
        seen.add([x, y, args.size])
        throw "stop" if n == 4
        if n == 1: goto f(5, 6)
    assert try(loop(f), "end") == "end"
    assert seen.toList == [[0, 0, 0], [5, 6, 2], [0, 0, 0], [0, 0, 0]]
    seen.clear
    n = 0
    g = x(=0) ->
        n += 1
        seen.add([x, args.size, args.get("x", null)])
        throw "stop" if n == 4
        if n == 2: goto g(x=7)
    assert try(while(true, g), "end") == "end"
    assert seen.toList == [[0, 0, null], [0, 0, null], [7, 0, 7], [0, 0, null]]
    seen.clear
    n = 0
    var holder = null
    h = ->
        n += 1
        seen.add(try("$(this)".startsWith("{"), null))
        throw "stop" if n == 4
        if n == 1: goto holder.h
    holder = {h=h}
    assert try(loop(h), "end") == "end"
    assert seen.toList == [seen[1], true, seen[1], seen[1]]
    assert seen[1] != true

test "a handler that is the function of the loop gets its error in that round only":
    seen = List.mutable
    var n = 0
    var f = null
    f = e(=null) ->
        n += 1
        seen.add(e)
        break if n == 5
        catch f
        throw "first" if n == 1
    loop(f)
    assert seen.toList == [null, "first", null, null, null]
