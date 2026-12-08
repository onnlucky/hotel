test "multiple value returns":
    x, y = (->return 42, 43)()
    assert x == 42 and y == 43

test "multiple value returns assigning to variables":
    var x
    var y
    (
        # in sub scope, test they are null, then assign
        assert x == null and y == null
        x, y = (->return 42, 43)()
    )
    assert x == 42 and y == 43

test "multiple value returns assigning to new variables":
    x, var y, z = (->return 42, 43)()
    assert_mutable_y = -> assert y == 100
    assert x == 42
    assert y == 43
    assert z == null
    y = 100
    assert_mutable_y()

test "multiple value returns assigning to fields":
    # an anonymous class with mutable's of which we make an instance
    o = {-> var x; var y }()
    o.x, o.y = (->return 42, 43)()
    assert o.x == 42 and o.y == 43

test "negative operator works for many different expressions":
    o = { x = 42 }
    f = n -> n
    assert -42 == -1 * 42
    assert -o.x == -42
    assert -f(42) == -42
    assert -f(-42) == 42
    assert -f.call(Args(42)) == -42
    assert -(42) == -42
    # TODO? can this work?
    # assert -(n->n)(42) == -42


test "if else if chains take only the first true branch":
    var ran = Array.new
    kind = x ->
        if x == 1:
            ran.add("one")
            return "one"
        else if x == 2:
            ran.add("two")
            return "two"
        else if x == 3:
            ran.add("three")
            return "three"
        else:
            ran.add("many")
            return "many"
    assert kind(1) == "one" and kind(2) == "two" and kind(3) == "three" and kind(4) == "many"
    assert ran.toList.join(",") == "one,two,three,many"

    value = x ->
        v = if x == 1: "one"
            else if x == 2: "two"
            else: "many"
        v
    assert value(1) == "one" and value(2) == "two" and value(3) == "many"

    noElse = x ->
        var r = "none"
        if x == 1: r = "one"
        else if x == 2: r = "two"
        r
    assert noElse(1) == "one" and noElse(2) == "two" and noElse(3) == "none"

    var seen = Array.new
    [1, 2, 3, 4].each: x ->
        if x == 1: continue
        else if x == 4: break
        else: seen.add(x)
    assert seen.toList.join(",") == "2,3"

test "op-assign on vars":
    var x
    x += 1
    assert x == 1
    x **= 3; x <<= 2; x >>= 1
    assert x == 2
    var s = "a"
    s += "b"
    assert s == "ab"
    y = (x += 40)
    assert y == 42 and x == 42

test "op-assign is an expression with the new value":
    var n = 0
    f = (a -> a)
    assert f(n += 1) == 1 and n == 1
    pair = (a, b -> [a, b])
    p = pair(n *= 10, n -= 3)
    assert p[1] == 10 and p[2] == 7 and n == 7
    l = [n += 1, n += 1]
    assert l.size == 2 and l[1] == 8 and l[2] == 9
    l2 = [(n -= 1), (n -= 1)]
    assert l2.size == 2 and l2[2] == 7
    assert f((n += 1)) == 8
    assert repr(n += 2) == "10"

test "op-assign in a lazy argument runs when evaluated":
    var n = 1
    twice = (&c -> [c(), c()])
    never = (&c -> 0)
    r = twice(n *= 2)
    assert r[1] == 2 and r[2] == 4 and n == 4
    assert never(n *= 2) == 0 and n == 4

test "guards as a value inside an expression":
    x = 2
    assert repr([{ x == 2 }: "two"]) == "[\"two\"]"
    assert repr([1, { x == 2 }: "two"]) == "[1,\"two\"]"
    assert repr([{ x == 1 }: "one"
                 {        }: "other"]) == "[\"other\"]"
    assert repr(({ x == 1 }: "one"
                 { x == 2 }: "two"
                 {        }: "other")) == "\"two\""
    lazy = (&c -> c())
    assert lazy(({ x == 1 }: "one"
                 {        }: "other")) == "other"

test "guards in parentheses need not line up":
    x = 2
    # inside ( ) the layout is free: these are one guards expression, not two statements
    assert [1] + ({ x == 2 }: [2]
                      {        }: []) == [1, 2]
    assert [1] + ({ x == 3 }: [3]
        {        }: [0]) == [1, 0]
    v = ({ x == 1 }: "one"
               { x == 2 }: "two"
         {        }: "other")
    assert v == "two"
    # guards and other statements in ( ) are still a scope
    w = ({ x == 2 }: "two"
         x + 1)
    assert w == 3

test "guards without a branch taken give null":
    x = 2
    var ran = false
    { x == 1 }: ran = true
    assert not ran
    v = { x == 1 }: "one"
        { x == 3 }: "three"
    assert v == null
    l = [{ x == 1 }: "one"]
    assert l.size == 1 and l[1] == null
    f = (y ->
        { y == 1 }: "one"
    )
    assert f(1) == "one" and f(2) == null
    lazy = (&c -> c())
    assert lazy(({ x == 1 }: "one")) == null

test "op-assign on an index":
    m = HashMap.new
    m["a"] += 1
    m["a"] += 1
    m["b"] -= 3
    m["s"] += "x"
    m["l"] += [1]
    m["l"] += [2]
    assert m["a"] == 2 and m["b"] == -3 and m["s"] == "x"
    assert m["l"].size == 2 and m["l"][2] == 2
    a = Array.new
    a.add(5)
    a[1] *= 3
    a[-1] += 1
    assert a[1] == 16
    v = (m["a"] += 40)
    assert v == 42

test "op-assign evaluates its target and key once":
    var calls = 0
    m = HashMap.new
    h = -> (calls += 1; m)
    k = -> (calls += 10; "k")
    h()[k()] += 5
    h()[k()] += 5
    assert calls == 22 and m["k"] == 10

    o = {-> var n = 0 }()
    var gets = 0
    g = -> (gets += 1; o)
    g().n += 1
    g().n += 2
    o.n *= 10
    assert gets == 2 and o.n == 30

test "op-assign on this fields":
    Counter = { -> var n = 1; inc = -> this.n *= 7 }
    c = Counter()
    c.inc; c.inc
    assert c.n == 49

test "setting a field of an immutable object has a clear error":
    p = {x=1}
    errorOf = &f ->
        catch: e -> return e.msg
        f()
        null
    assert errorOf(p.x = 2).startsWith("cannot set a field of")
    assert errorOf(p.x += 1).startsWith("cannot set a field of")
    assert p.x == 1

test "postfix if and unless work on a plain name":
    took = 3
    v = took if took < 10
    assert v == 3
    w = took if took > 10
    assert w == null
    u = took unless took > 10
    assert u == 3
    f = x -> x if x > 0
    assert f(2) == 2
    assert f(-2) == null
    # a call without parentheses still takes its arguments, before the postfix if
    g = x -> x * 2
    y = g 4 if true
    assert y == 8
    var n = 0
    n += 1 if true
    assert n == 1

test "a line starting with an operator only continues the expression above when indented deeper":
    find = xs, x ->
        var at = 0
        while at < xs.size:
            at += 1
            if xs[at] == x: return at
        -1
    assert find([5, 6, 7], 7) == 3
    assert find([5, 6, 7], 8) == -1
    same = ->
        x = 1
        -1
    assert same() == -1
    after_call = ->
        g = x -> x
        g 1
        -1
    assert after_call() == -1
    # indented deeper, it continues the arguments of a call
    deeper = ->
        return 1
            - 4
    assert deeper() == -3
    f = x -> x
    assert f(1
        + 2) == 3
    assert f(true
        and false) == false

test "and binds tighter than or, as in most languages":
    assert true or false and false
    assert false and true or true
    assert not (false or true and false)
    # the right side of `or` is only evaluated when the left is falsy
    var $called = false
    check = -> $called = true; true
    assert true or false and check()
    assert $called == false
    # comparisons and not still bind tighter than both
    assert 1 == 2 or not false and 3 > 2

test "xor is true when exactly one side is, and sits between or and and":
    assert true xor false
    assert false xor true
    assert not (true xor true)
    assert not (false xor false)
    assert null xor 0
    assert true xor true and false
    assert true or true xor true
    # unlike and and or, xor evaluates both sides
    var $called = false
    check = -> $called = true; true
    assert not (true xor check())
    assert $called

test "a block after the last argument belongs to that argument, not to the call around it":
    xs = [1, 2, 3]
    pair = a, b -> [a, b]
    assert pair(0, xs.map: x -> x * 2) == [0, [2, 4, 6]]
    # outside parentheses the block is the block of the outer call
    first = (a, b -> args.block)
    b = first xs.size: x -> x
    assert isFunction(b)
    # the block may span lines, and ends where the arguments end
    kinds = List(xs.map: x ->
        { x == 1 }: "one"
        {        }: "more"
    )
    assert kinds == [["one", "more", "more"]]
    sums = List(xs.map: x ->
        y = x + 1
        y * 10)
    assert sums == [[20, 30, 40]]
    # nested, and without arguments to the block
    assert List(xs.map: x -> List(xs.filter: y -> y > x)) == [[[[2, 3]], [[3]], [[]]]]
    var n = 0
    List(3.times: n += 1)
    assert n == 3
    # after an operator, the block goes to the call right before the `:`
    assert List(not xs.any: x -> x > 5) == [true]
    assert List(10 + xs.count: x -> x > 1) == [12]
    # a named argument already took its block
    assert pair(3, b=xs.map: x -> x + 1) == [3, [2, 3, 4]]
    # the block of a call with parentheses is still the outer call's
    assert isFunction(first(1, 2): 3)
