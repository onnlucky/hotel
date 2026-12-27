test "basic compare":
    assert 1 < 2
    assert 1 <= 2
    assert 2 > 1
    assert 2 >= 1

    assert not 1 > 1
    assert not 1 < 1
    assert 1 <= 1
    assert 1 >= 1

    assert "atom" < "you wish"
    assert "foo" > "alan"

test "comparing unrelated values throws":
    # an answer would be wrong: `if x < 1` would quietly take the else branch
    assert try(null < 1, "threw") == "threw"
    assert try(null <= 1, "threw") == "threw"
    assert try(null > 1, "threw") == "threw"
    assert try(null >= 1, "threw") == "threw"

    assert try("hello" < 1, "threw") == "threw"
    assert try("hello" <= 1, "threw") == "threw"
    assert try("hello" > 1, "threw") == "threw"
    assert try("hello" >= 1, "threw") == "threw"

test "total ordering":
    assert compare(1, 2) == -1
    assert compare(2, 1) == 1
    assert compare(null, 1) == -1 # smaller
    assert compare(1, "foo") == -1 # smaller
    assert compare("foo", 1) == 1
    assert compare("foo", "fo"+"o") == 0

test "compare is one order for all values":
    class P(x)
    f = x -> x
    sorted = [null, false, true, -1, 0.5, 2, 2.5f, 3.5, 2 ** 70, "a", "b"]
    1.to(20): assert sorted.randomize.sort == sorted
    rows = sorted.map(x -> [x, 1])
    1.to(20): assert rows.randomize.sort == rows
    all = sorted + rows + sorted.map(x -> {x=x}) + sorted.map(x -> P(x)) + [Float("nan"), f, [||], [=]]
    all.each: a ->
        all.each: b ->
            assert compare(a, b) == -compare(b, a)
            all.each: c -> assert compare(a, c) <= 0 if compare(a, b) <= 0 and compare(b, c) <= 0

test "sort on mixed array":
    # NOTE the exact order is undefined, it depends on the kind pointers ... should perhaps fix that one day
    res = ["hello", 1, 2, 3, "world", {a=1},{b=1}].sort
    #print repr res
    assert res.find(1) + 1 == res.find(2)
    assert res.find(2) + 1 == res.find(3)
    assert res.find("hello") + 1 == res.find("world")

test "max":
    assert [1,2,3,4].max == 4
    assert ["hello","world","zzz"].max == "zzz"
    assert [].max(42) == 42
    assert not isDefined([].max)

test "max on mixed array":
    res = ["hello", 4, 1, 2, 3, "zzz", "world"].max
    assert res == "zzz"

test "min":
    assert [1,2,3,4].min == 1
    assert ["hello","world","zzz"].min == "hello"

test "min on mixed array":
    res = ["hello", 4, 1, 2, 3, "zzz", "world"].min
    assert res == 1

test "sum, mean and median":
    assert [1, 2, 3].sum == 6 and [].sum == 0
    assert [1, 2, 3, 4].mean == 2.5 and [5].mean == 5
    assert [1, 2, 3].median == 2
    assert [3, 1, 2].median == 2
    assert [1, 2, 3, 4].median == 2.5
    assert [4, 1, 3, 2].median == 2.5
    assert [7].median == 7 and [7, 9].median == 8
    assert [1, 1, 5, 100, 100].median == 5
    assert [|5, 1, 3|].median == 3
    assert List.mutable(10, 30, 20).median == 20
    assert isUndefined([].median) and [].median(0) == 0
    assert isUndefined([].mean) and [].mean(0) == 0

test "number constructor":
    assert Number(1) == 1
    assert Number("1") == 1
    assert Number("001") == 1
    assert Number("0_1") == 1
    assert Number("0x1") == 1
    assert Number("0b1") == 1
    assert Number("12345678901234567890") == 12345678901234567890

test "number from char returns number only for 0-9":
    assert Number('1') == 1
    assert Number("12345"[1]) == 1
    assert Number(' ') == null
    assert Number('a') == null

test "number from bad things return null":
    assert Number("") == null
    assert Number("a") == null
    assert Number('a') == null
    assert Number("1,2,3") == null
    assert Number([1]) == null

test "hashcodes for all primitives":
    h1 = true.hash
    h2 = false.hash
    h3 = 0.hash
    h4 = 1.hash
    h5 = [true,42].hash
    h6 = Object.hash({a=true,b=42})

    assert h1 != h2
    assert h1 != h3
    assert h1 != h4
    assert h1 != h5
    assert h1 != h6

    assert h2 != h3
    assert h2 != h4
    assert h2 != h5
    assert h2 != h6

    assert h3 != h4
    assert h3 != h5
    assert h3 != h6

    assert h4 != h5
    assert h4 != h6

    assert h5 != h6

test "isa of built-in values":
    assert 1 isa Number and 1 isa Int and 1.5 isa Decimal and 1.5f isa Float and 1.5 isa Number
    assert not (1.5 isa Int) and not ("a" isa Number) and not (null isa Number) and not (true isa Number)
    assert {x=1} isa Object and "a" isa String and [1] isa List and not ([1] isa Object)
    assert Regex("a") isa Regex and Buffer.new isa Buffer and (!1) isa Task and not (1 isa Task)
    class P(x)
    assert P(1) isa P and not (1 isa P) and not (P(1) isa String)

test "values nested deep are compared and hashed as others":
    nest = n, end, fn ->
        var x = end
        n.times: x = fn(x)
        x
    class Node(value, next)
    kinds = [
        (x -> [x]), (x -> {next=x}), (x -> [a=x]), (x -> [|x|]), (x -> Node(1, x))
    ]
    kinds.each: fn ->
        a = nest(100_000, 1, fn)
        b = nest(100_000, 1, fn)
        c = nest(100_000, 2, fn)
        assert a == b
        assert a != c
        assert Set(a, b, c).size == 2
        assert compare(a, b) == 0
        assert compare(a, c) != 0 and compare(a, c) == 0 - compare(c, a)
        assert [c, a, b].sort.size == 3

test "objects of a mutable class that have themselves as a field have an order":
    mutable class Link(id, var prev(=null), var next(=null))
    ring = n, last ->
        links = List.fill(n): i -> Link(if(i == n, last, i))
        1.to(n): i ->
            links[i].next = links[i % n + 1]
            links[i].prev = links[(i - 2) % n + 1]
        links[1]
    a = ring(20, 20)
    b = ring(20, 21)
    assert compare(a, b) == -1
    assert compare(b, a) == 1
    assert compare(a, a) == 0
    same = ring(20, 20)
    assert a != same
    assert compare(a, same) != 0 and compare(a, same) == 0 - compare(same, a)

test "the text of values nested deep":
    nest = n, fn ->
        var x = 1
        n.times: x = fn(x)
        x
    class Node(x)
    class Own(x): toString = -> "own"
    n = 100_000
    assert toString(nest(n, (x -> [x]))) == "[".times(n) + "1" + "]".times(n)
    assert "$(nest(n, (x -> {n=x})))" == "{n=".times(n) + "1" + "}".times(n)
    assert nest(n, (x -> [a=x])).toString == "[a=".times(n) + "1" + "]".times(n)
    assert toString(nest(n, (x -> [|x|]))) == "[|".times(n) + "1" + "|]".times(n)
    assert toString(nest(n, (x -> Node(x)))) == "Node(x=".times(n) + "1" + ")".times(n)
    assert toString(nest(1000, (x -> [x, Own(x)]))) == "[".times(1000) + "1" + ", own]".times(1000)
    assert [nest(n, (x -> [x]))].join.size == 2 * n + 1

test "a text that is too much work is stopped by a limit":
    var x = [1]
    60.times: x = [x, x]
    t = Task.new(10_000)
    t.run: toString(x)
    assert try(t.value, "stopped") == "stopped"
    t = Task.new(time=0.05)
    t.run: toString(x)
    assert try(t.value, "stopped") == "stopped"

test "the text of a value that another task has locked waits for it":
    mutable class Slow(var n(=0)):
        toString = -> "slow $n"
        work = ->
            n = 1
            Task.sleep(0.02)
            n = 2
    s = Slow()
    t = !s.work
    Task.sleep(0.005)
    assert "$([s])" == "[slow 2]"
    t.value
    xs = [1].mutable
    t = !(_with_lock(xs): xs.add(2); Task.sleep(0.02); xs.add(3))
    Task.sleep(0.005)
    assert "$([xs])" == "[[1, 2, 3]]"
    t.value

test "the text of an object that another task is in waits for it":
    mutable class Pair(var a(=0), var b(=0), var other(=null)):
        step = ->
            a += 1
            Task.sleep(0.02)
            b += 1
    p = Pair()
    start = ->
        t = !p.step
        Task.sleep(0.005)
        t
    t = start()
    assert "$p" == "*Pair(a=1, b=1, other=null)"
    t.value
    t = start()
    assert toString([p, 3]) == "[*Pair(a=2, b=2, other=null), 3]"
    t.value
    # one that is in itself, and the text made by the task that is in it
    p.other = p
    t = start()
    assert "$p" == "*Pair(a=3, b=3, other=<circular>)"
    t.value
    mutable class Me(var n(=1)): text = -> "$this"
    assert Me().text == "*Me(n=1)"

test "a task that may look at locked values does not wait for their text":
    mutable class Box(var n(=0))
    b = Box()
    xs = [1].mutable
    t = !(_with_lock(xs, b): xs.add(2); Task.sleep(0.05); xs.add(3))
    Task.sleep(0.005)
    _peek_locks(true)
    text = "$xs $b"
    _peek_locks(false)
    assert text == "[1, 2] *Box(n=0)"
    t.value

test "an error in a toString inside a value is thrown on":
    class Fails(x): toString = -> throw "no text"
    text = v ->
        catch: e -> return "threw $e"
        toString(v)
    assert text([1, Fails(1)]) == "threw no text"

test "shared DAG values match unshared trees in equality, order, and hash":
    tree = n, leaf ->
        if n == 0: return [leaf]
        [tree(n - 1, leaf), tree(n - 1, leaf)]
    var dag = [1]
    5.times: dag = [dag, dag]
    plain = tree(5, 1)
    assert dag == plain and plain == dag
    assert dag.hash == plain.hash
    assert compare(dag, plain) == 0
    assert Set(dag, plain).size == 1

test "shared DAG values compare and hash in linear time":
    var a = [1]
    var b = [1]
    var c = [2]
    60.times:
        a = [a, a]
        b = [b, b]
        c = [c, c]
    start = time()
    eq = a == b
    neq = a != c
    ord = compare(a, b)
    lt = compare(a, c)
    ha = a.hash
    hb = b.hash
    s = Set(a, b)
    took = time() - start
    assert eq and neq and ord == 0 and lt < 0 and ha == hb and s.size == 1
    assert took < 0.05, "DAG eq/cmp/hash took $(took)s for 60-level DAG (exponential blowup)"
