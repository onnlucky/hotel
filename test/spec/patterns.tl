# several values, `..` (spread and rest), and patterns that take a value apart

fails = code ->
    catch: e ->
        if isString(e): return e
        return e.msg
    code.eval
    null

test "several values are assigned at once":
    a, b = 1, 2
    assert a == 1 and b == 2
    var x = 1; var y = 2
    x, y = y, x
    assert x == 2 and y == 1
    n = List.mutable
    v = i -> n.add(i); i
    p, q, r = v(1), v(2), v(3)
    assert [p, q, r] == [1, 2, 3] and n.toList == [1, 2, 3]
    f, g = 1, x -> x + 1
    assert f == 1 and Object.get({g=g}, "g")(2) == 3
    t, u = !v(4), 5
    assert t.value == 4 and u == 5
    m, k = 1, { p == 1 }: "one"
    assert k == "one"
    c, d =
        1,
        2
    assert d == 2

test "a call gives only its first value among several":
    two = -> return 1, 2
    a, b = two(), 3
    assert a == 1 and b == 3
    a2, b2 = two()
    assert b2 == 2

test "as many values as names":
    assert fails("a, b = 1, 2, 3") == "2 names but 3 values on line 1: take the others with `..rest`"
    assert fails("a, b, c = 1, 2") == "3 names but 2 values on line 1"
    assert fails("a, b = [1, 2]").startsWith("did you mean `= ..[` on line 1?")
    assert fails("a, b = 1, 2 if true").find("no `if` after several values")
    assert fails("x = 1, 2").startsWith("parse error")

test "a name that gets no value is undefined, and knows why":
    a, b = (-> 1)()
    assert a == 1 and isUndefined(b)
    assert fails("a, b = ..[1]\nprint(b < 2)") == "cannot compare undefined < 2 (undefined: no value 2, there is 1)"
    assert fails("f = -> [1, 2]\na, b = f()\nprint(b < 2)").find("write `..` in front of it")

test "elements and fields as targets":
    xs = [1, 2, 3].mutable
    xs[1], xs[3] = xs[3], xs[1]
    assert xs.toList == [3, 2, 1]
    m = Map.mutable
    m["a"], b = 1, 2
    assert m["a"] == 1 and b == 2
    mutable class C(var n, var k)
    c = C(1, 2)
    c.n, c.k = c.k, c.n
    assert c.n == 2 and c.k == 1
    [c.n, xs[2]] = [8, 9]
    assert c.n == 8 and xs[2] == 9

test "spread in a call":
    f = a, b, c(=0) -> [a, b, c]
    xs = [1, 2]
    assert f(..xs) == [1, 2, 0]
    assert f(0, ..xs) == [0, 1, 2]
    assert f(..xs, 3) == [1, 2, 3]
    assert f(..[], ..xs, ..[|7|]) == [1, 2, 7]
    assert f(..xs.mutable) == [1, 2, 0]
    assert f(..[b=2, a=1]) == [1, 2, 0]
    assert f(..{c=5}, 1, 2) == [1, 2, 5]
    assert max(..[3, 9, 4]) == 9
    assert [3, 1].mutable.add(..xs).toList == [3, 1, 1, 2]
    o = {f=f}
    assert o.f(..xs) == [1, 2, 0]
    assert null?f(..xs) == null
    t = !f(..xs)
    assert t.value == [1, 2, 0]
    class P(x, y)
    assert P(..xs) == P(1, 2)
    assert P(..{y=1, x=2}) == P(2, 1)

test "spread evaluates in order, once":
    n = List.mutable
    v = i -> n.add(i); i
    f = -> args.size
    assert f(v(1), ..v([2, 3]), v(4)) == 4
    assert n.toList == [1, [2, 3], 4]

test "a wrapper passes everything on with ..args":
    f = a, b(=2) -> [a, b, args.has("block") and args.block(1)]
    g = -> f(..args)
    assert g(1) == [1, 2, false]
    assert g(b=5, 1) == [1, 5, false]
    r = g(1): x -> x + 1
    assert r == [1, 2, 2]

test "spread with a block, a lazy parameter and undefined":
    f = a, b -> args.block(a + b)
    r = f(..[1, 2]): x -> x * 2
    assert r == 6
    xs = [1, 2]
    s = xs.reduce(..[10]): acc, x -> acc + x
    assert s == 13
    lazy = &a, b -> [a(), b]
    assert lazy(..[1, 2]) == [1, 2]
    assert fails("f = a, b -> a\nf([][1], ..[1])").startsWith("cannot pass undefined to 'f'")
    assert fails("f = a -> a\nf(..[][1])").startsWith("cannot spread undefined")

test "spread in extend and super":
    class A(a, b):
        sum = c, d -> a + b + c + d
    class B(..xs):
        extend A(..xs)
        sum = c, d -> super.sum(..[c, d]) * 10
    assert B(1, 2).sum(3, 4) == 100

test "spread in literals":
    xs = [1, 2]
    assert [..xs] == [1, 2]
    assert [0, ..xs, 3, ..[|4|]] == [0, 1, 2, 3, 4]
    assert [|..xs, 2, 3|] == [|1, 2, 3|]
    m = [a=1, b=2]
    assert [..m, "b"=3] == [a=1, b=3]
    assert ["b"=3, ..m] == [b=2, a=1]
    assert [=, ..m, ..{c=3}] == [a=1, b=2, c=3]
    o = {x=1, y=2}
    assert {..o, x=5} == {x=5, y=2}
    assert {x=5, ..o} == {x=1, y=2}
    assert {..o} == o
    assert [
        0
        ..xs
    ] == [0, 1, 2]

test "what cannot be spread":
    assert fails("[..null]") == "cannot spread null: `..` takes a list or set here"
    assert fails("[..5]").startsWith("cannot spread 5")
    assert fails("[..\"abc\"]").find("`..s.toList`")
    assert fails("[..[a=1]]").find("write `[=, ..m]`")
    assert fails("[=, ..[1]]").startsWith("cannot spread [1]")
    assert fails("max(..3)").startsWith("cannot spread 3")
    assert fails("f = a -> a\nf(..[1=2])").startsWith("cannot pass key 1 as a named argument")
    assert fails("assert ..[true]") == "assert on line 1 cannot take `..`"

test "return a spread list":
    f = -> return ..[1, 2]
    a, b = f()
    assert [a, b] == [1, 2]
    g = xs -> (xs.each: x -> return ..[x, x + 1])
    a2, b2 = g([4])
    assert [a2, b2] == [4, 5]

test "a mutable value another task is in a call on: `..` and patterns wait their turn":
    # what f sees of v while another task changes it in two steps
    during = v, change, f ->
        t = !(_with_lock(v): (change(v, 3); Task.sleep(0.02); change(v, 4)))
        Task.sleep(0.005)
        res = f(v)
        t.value
        res
    add = xs, n -> xs.add(n)
    count = -> args.size
    assert during([1, 2].mutable, add, (xs -> [..xs])) == [1, 2, 3, 4]
    assert during([1, 2].mutable, add, (xs -> count(0, ..xs, ..xs))) == 9
    assert during([1, 2].mutable, add, (xs -> [0].cat(..[xs.toList]))) == [0, 1, 2, 3, 4]
    assert during([1, 2].mutable, add, (xs -> [9].mutable.add(..xs).size)) == 5
    assert during([1, 2].mutable, add, (xs -> ([a, ..b] = xs; b))) == [2, 3, 4]
    assert during([1, 2].mutable, add, (xs -> ([[a, ..b]] = [xs]; b))) == [2, 3, 4]
    assert during([|1, 2|].mutable, add, (xs -> [..xs].size)) == 4
    put = m, n -> m[n] = n
    assert during(Map.mutable, put, (m -> [=, ..m])) == [3=3, 4=4]
    assert during(Map.mutable, put, (m -> ([3=x, 4=y] = m; x + y))) == 7
    mutable class C(var n)
    set = c, n -> c.n = n
    assert during(C(1), set, (c -> {..c})) == {n=4}
    assert during(C(1), set, (c -> ({{n}} = c; n))) == 4

test "the rest of the arguments":
    f = a, ..r -> [a, r]
    assert f(1) == [1, []]
    assert f(1, 2, 3) == [1, [2, 3]]
    assert f(2, 3, a=1) == [1, [2, 3]]
    g = ..all -> all
    assert g() == [] and g(1, 2) == [1, 2]
    h = a, b(=2), ..r -> [a, b, r]
    assert h(1) == [1, 2, []] and h(1, 5, 6) == [1, 5, [6]]
    # in a closure, and a block
    k = ..r -> (-> r.size)()
    assert k(1, 2) == 2
    b = (-> args.block(1, 2, 3))(): x, ..r -> r
    assert b == [2, 3]
    class C(x, ..more)
    assert C(1, 2, 3).more == [2, 3]
    assert C(1, 2) == C(1, 2) and C(1, 2) != C(1, 3)

test "the rest of an assignment":
    xs = [1, 2, 3, 4]
    a, ..r = ..xs
    assert a == 1 and r == [2, 3, 4]
    ..init, last = ..xs
    assert init == [1, 2, 3] and last == 4
    first, .., end = ..xs
    assert first == 1 and end == 4
    b, ..none = ..[1]
    assert none == []
    ..all = (-> return 1, 2)()
    assert all == [1, 2]

test "misplaced rests are errors":
    assert fails("f = *r -> r").startsWith("did you mean `..r` on line 1?")
    assert fails("f = ..r, a -> a") == "`..r` on line 1 has to be the last parameter"
    assert fails("[a, ..b, ..c] = [1]").startsWith("a second `..` on line 1")

test "take a list apart":
    [a, b] = [1, 2]
    assert a == 1 and b == 2
    [x, [y, z], ..more] = [1, [2, 3], 4, 5]
    assert [x, y, z, more] == [1, 2, 3, [4, 5]]
    [..front, tail] = [1, 2, 3].mutable
    assert front == [1, 2] and tail == 3
    [_, _, third] = [1, 2, 3]
    assert third == 3
    [one, ..] = [1, 2, 3]
    assert one == 1
    var n = 0
    [n, var m] = [5, 6]
    m += 1
    assert n == 5 and m == 7

test "a list pattern is strict about the size":
    assert fails("[a, b] = [1, 2, 3]") == "cannot take [1, 2, 3] apart as `[a, b]`: it has 3 elements, not 2"
    assert fails("[a, b] = [1]") == "cannot take [1] apart as `[a, b]`: it has 1 element, not 2"
    assert fails("[a, b, ..] = [1]") == "cannot take [1] apart as `[a, b, ..]`: it has 1 element, not 2 or more"
    assert fails("[a] = 5") == "cannot take 5 apart as `[a]`: it is no list"
    assert fails("[a, [b, c]] = [1, 2]").startsWith("cannot take 2 apart")
    assert fails("[a] = [][1]").find("(undefined: no index 1, the list is empty)")

test "take an object apart":
    p = {name="Bo", age=7}
    {{name, age}} = p
    assert name == "Bo" and age == 7
    {name=who, age=[_, ..]} = {name="Al", age=[1, 2]}
    assert who == "Al"
    class Point(x, y):
        len = -> (x ** 2 + y ** 2) ** 0.5
    {{x, len}} = Point(3, 4)
    assert x == 3 and len == 5
    assert fails("{{x}} = {y=1}") == "{y=1} has no 'x'"
    assert fails("{{x}} = null") == "cannot take null apart as `{{x}}`: it has no fields"

test "take a map apart":
    ["k"=v, j=w] = [k=1, j=[2]]
    assert v == 1 and w == [2]
    [1=one] = [1="x", 2="y"]
    assert one == "x"
    assert fails("[\"k\"=v] = [j=1]") == "cannot take [j=1] apart as `[k=v]`: it has no key \"k\""
    assert fails("[k=v] = {k=1}").find("it is no map")

test "patterns as parameters":
    f = [a, b], c(=3) -> [a, b, c]
    assert f([1, 2]) == [1, 2, 3]
    g = {{x, y}}, ..r -> [x, y, r]
    assert g({x=1, y=2}, 3) == [1, 2, [3]]
    out = List.mutable
    [[1, "a"], [2, "b"]].each: [n, s] -> out.add(s.times(n))
    assert out.toList == ["a", "bb"]
    assert [[1, 2], [3, 4]].map([a, b] -> a + b) == [3, 7]
    assert [[1, [2, 3]]].map([a, [b, c]], i -> a + b + c + i) == [7]
    assert fails("f = [a, b] -> a\nf([1])").startsWith("cannot take [1] apart")
    assert fails("f = [a, b] -> a\nf()").find("missing argument")

test "a parameter pattern has names, no elements or fields":
    assert fails("f = [xs[1]] -> 1").startsWith("a parameter cannot set `xs[...]` on line 1")
    assert fails("f = [a, o.x] -> 1").startsWith("a parameter cannot set `o.x` on line 1")

test "patterns in a class body declare fields":
    mutable class C(local v):
        [x, var y] = v
    c = C([1, 2])
    c.y += 1
    assert c.x == 1 and c.y == 3
    assert fails("class P([a, b]): x = 1").startsWith("a class cannot take `[a, b]` on line 1 apart in its arguments")
    class D(local v):
        [x, _] = v
        [_, y] = v
    d = D([1, 2])
    assert d.x == 1 and d.y == 2

test "a pattern in ( ) can only set vars":
    var a = 0
    ([a] = [2])
    assert a == 2
    assert fails("([a, b] = [1, 2])").startsWith("did you mean `==` on line 1?")

test "lists that are no pattern":
    a = 1; b = 2
    assert [a, b] == [1, 2]
    [a, b].each: x -> assert x > 0
    assert {{a, b}} == {a=1, b=2}
    [a, b]

test "what other languages write gets a hint":
    hint = code -> parsehint.explain(code).label
    assert hint("f(...xs)").startsWith("did you mean `..`?")
    assert hint("[a, *b] = xs").startsWith("did you mean `..`?")
    assert hint("(a, b) = f()") == "a pattern is written with `[ ]`: did you mean `[a, b]`?"
    assert hint("{a, b} = o").startsWith("did you mean `{{a, b}}`?")
    assert hint("x = 1, 2").startsWith("one name takes one value")

test "completion finds the names a pattern assigns":
    tops = code -> completion.definitions(code).tops
    assert tops("[a, {{x, y}}, ..rest] = v") == [|"a", "x", "y", "rest"|]
    assert tops("{k=z} = o") == [|"z"|]
    assert tops("xs[1] = 2") == [||]
    f = completion.definitions("f = [a, b], ..c -> 1").defs[1]
    assert f.kind == "function" and f.sig == "([a, b], ..c)"
