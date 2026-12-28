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
    assert isUndefined(z)
    y = 100
    assert_mutable_y()

test "multiple value returns assigning to fields":
    # an anonymous class with mutable's of which we make an instance
    o = mutable {-> var x; var y }()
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
    var ran = List.mutable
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

    var seen = List.mutable
    [1, 2, 3, 4].each: x ->
        if x == 1: continue
        else if x == 4: break
        else: seen.add(x)
    assert seen.toList.join(",") == "2,3"

test "op-assign on vars":
    var x = 0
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

test "the body of a guard in parentheses may be on the next line, at any column":
    x = 2
    v = [1 + ({ x == 2 }:
        10
     { }:
        y = 5
        y
    )]
    assert v == [11]
    assert (({ x == 1 }: 0
        { }:
            y = 5
            y)) == 5
    f = xs -> return (xs.map: x ->
        x + 1)
    assert f([1, 2]) == [2, 3]

test "guards in parentheses may be to the left of the statement they are in":
    f = c -> xs = [1]; if c: return (xs.map(x ->
        2) or ({ true }: 3))
    assert f(true) == [2]

test "a condition of while may start with parentheses":
    var n = 5
    while (n > 0) and n != 2: n -= 1
    assert n == 2
    while (n < 4): n += 1
    assert n == 4
    while not (n == 7) or false:
        n += 1
    assert n == 7

test "return gives all of an expression that starts with parentheses":
    double = x -> return (x + 1) * 2
    size = x -> return (x + "c").size
    both = x -> return (x + 1) * 2, (x)
    args = x -> return (x, 5)
    some = x ->
        return (x + 1) if x > 1
        return (x - 1) unless x == 0
        "zero"
    assert double(3) == 8 and size("ab") == 3
    a, b = both(1)
    assert a == 4 and b == 1
    a, b = args(1)
    assert a == 1 and b == 5
    assert some(2) == 3 and some(1) == 0 and some(0) == "zero"

test "if with its values as arguments is a call, also in an expression":
    c = true
    x = if(c, 10, 20) + 1
    assert x == 11
    f = c -> return if(c, 10, 20)
    assert f(true) == 10 and f(false) == 20
    y = if(not c, 1, 2) * if(c, 3, 4)
    assert y == 6

test "a closing parenthesis may be at the column of the statements in it":
    v = [1, 2].map(x ->
        x + 1
        )
    assert v == [2, 3]

test "an operator after a function of several lines":
    f = g -> g(1)
    v = [1].map(y -> f(z ->
        z + 1) + 10)
    assert v == [12]

test "a class as the value of ( )":
    v = (class Point(x))
    assert v(1).x == 1

test "an else belongs to the if of its own block, not to one indented deeper":
    f = x ->
        if x > 1:
            if x > 5: "big"
            else if x > 3: "mid"
        else if x == 1: "one"
        else: "small"
    assert f(9) == "big" and f(4) == "mid" and f(3) == null and f(1) == "one" and f(0) == "small"
    var out = []
    if true:
        if false: out = out.add(1)
    else: out = out.add(2)
    assert out == []

test "guards in the condition of a guard":
    f = x, y ->
        { x }: "first"
        { 10 >= ({ y }: 5
                 { }: 20) }: "second"
        { ({ y == null }: true) }: "third"
        { }: "none"
    assert f(true, true) == "first" and f(false, true) == "second"
    assert f(false, null) == "third" and f(false, false) == "none"

test "a return in guards in parentheses ends those, also when they do not line up":
    f = x ->
        v = ({ x }: return 1
          { }: 2)
        "v$v"
    assert f(true) == "v1" and f(false) == "v2"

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
    m = Map.mutable(default=0)
    m["a"] += 1
    m["a"] += 1
    m["b"] -= 3
    m["s"] = ""
    m["s"] += "x"
    m["l"] = []
    m["l"] += [1]
    m["l"] += [2]
    assert m["a"] == 2 and m["b"] == -3 and m["s"] == "x"
    assert m["l"].size == 2 and m["l"][2] == 2
    a = List.mutable
    a.add(5)
    a[1] *= 3
    a[-1] += 1
    assert a[1] == 16
    v = (m["a"] += 40)
    assert v == 42

test "op-assign evaluates its target and key once":
    var calls = 0
    m = Map.mutable(default=0)
    h = -> (calls += 1; m)
    k = -> (calls += 10; "k")
    h()[k()] += 5
    h()[k()] += 5
    assert calls == 22 and m["k"] == 10

    o = mutable {-> var n = 0 }()
    var gets = 0
    g = -> (gets += 1; o)
    g().n += 1
    g().n += 2
    o.n *= 10
    assert gets == 2 and o.n == 30

test "op-assign on this fields":
    Counter = mutable { -> var n = 1; inc = -> this.n *= 7 }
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
    first = (a, b -> args["block"])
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

test "a function in parentheses is an argument, only a ':' passes a block":
    call = f -> f(1)
    assert call(x -> x + 1) == 2
    assert call((x -> x + 1)) == 2
    assert call(-> 5) == 5
    gotBlock = (-> args["block"])
    assert isUndefined(gotBlock(x -> x))
    assert isFunction(gotBlock: x -> x)
    two = a, b -> b(a)
    assert two(3, x -> x * 2) == 6
    # built-ins take either, a function is called like a block: with the position too
    assert [1, 2].map(x -> x * 2) == [2, 4]
    assert [1, 2].map(x, i -> x * i) == [1, 4]
    assert ([1, 2].map: x, i -> x * i) == [1, 4]
    assert ["1", "2"].map(Number) == [1, 2]
    assert [1, 2, 3].filter(x -> x > 1) == [2, 3]
    assert [1, 2, 3].count(x, i -> i > 1) == 2
    assert [1, 2, 3].any(x -> x > 2) and [1, 2, 3].all(x -> x > 0)
    pos, e = [1, 2, 4].find(x -> x > 1)
    assert pos == 2 and e == 2
    k, v = [a=1, b=2].find(k, v -> v > 1)
    assert k == "b" and v == 2
    var $seen = 0
    [1, 2].each(x, i -> $seen += i)
    assert $seen == 3
    m = Map.mutable(k -> List.mutable)
    m["a"].add(1)
    assert m["a"].toList == [1]

test "args.block calls the block, args['block'] gives it":
    var n = 0
    once = -> args.block
    assert (once: n += 1) == 1 and n == 1
    pass = -> args.block(3, 4)
    assert (pass: a, b -> [a, b]) == [3, 4]
    named = -> args.block(b=1, 2)
    assert (named: a, b -> [a, b]) == [2, 1]
    # a function passed as the block gets the values given, and a block, but not those of the function
    count = x -> args.block(5, 6)
    assert count(1, block=(-> args.size)) == 2
    nested = -> args.block(5): 6
    assert nested(block=(x -> x + args.block)) == 11
    # in a block it is the block of the function around it
    inner = -> [1, 2].map: x -> args.block(x)
    assert (inner: x -> x * 10) == [10, 20]
    grab = -> args["block"]
    assert isFunction(grab: 1) and isUndefined(grab())
    has = -> args.has("block")
    assert (has: 1) and not has()
    # return in the block returns from the function around it
    early = ->
        once: return "early"
        "late"
    assert early() == "early"
    # in a method
    class Runner(k):
        run = -> args.block(k)
    assert (Runner(7).run: x -> x + 1) == 8

test "args.block without a block throws, with the name of the function":
    withBlock = -> args.block
    message = fn ->
        catch: e -> return e.msg
        fn()
        null
    assert message(-> withBlock()) == "withBlock expects a block"
    assert message(-> withBlock(block=null)) == "withBlock expects a block"

test "default argument values are values, also null, true, false and strings":
    a = (x(=null) -> x)
    b = (x(=true) -> x)
    c = (x(=false) -> x)
    d = (x(=0) -> x)
    e = (x(="s") -> x)
    f = (x(=-1) -> x)
    u = (x(=undefined) -> x)
    assert a() == null and isDefined(a())
    assert b() == true and c() == false and d() == 0 and e() == "s" and f() == -1
    assert isUndefined(u())
    assert c(true) == true and e("t") == "t"

test "a default argument can be an expression, evaluated when the argument is missing":
    var $calls = 0
    next = -> $calls += 1
    f = (x, y(=x * 2), n(=next()) -> [x, y, n])
    assert f(3) == [3, 6, 1]
    assert f(3, 1) == [3, 1, 2]
    assert f(3, null, 0) == [3, null, 0]
    assert $calls == 2
    assert f(y=5, 1)[1:2] == [1, 5]
    l = (xs(=[1, 2]) -> xs)
    assert l() == [1, 2]
    # undefined counts as missing
    assert f(3, undefined, 9) == [3, 6, 9]

test "a lazy argument's default must be a literal":
    assert try("f = (&x(=1 + 1) -> x)".eval, "threw") == "threw"
    g = (&x(=5) -> x())
    assert g() == 5

test "a line indented deeper than the line above is an error, unless that line opens a block":
    errorOf = code ->
        catch: e -> return "$e"
        parse(code)
        null
    MISSING = "the line above opens no block (a ':' missing?) at: "
    # the colon forgotten after if, class, else, a call taking a block, and in a block
    assert errorOf("x = 1\nif x == 1\n    print x").find(MISSING + "3:5")
    assert errorOf("class P(x)\n    len = -> x").find(MISSING + "2:5")
    assert errorOf("if true: a = 1\nelse\n    b = 2").find(MISSING)
    assert errorOf("10.times\n    print 1").find(MISSING + "2:5")
    assert errorOf("f = ->\n    a = 1\n        b = 2\n    a").find(MISSING + "3:9")
    # after a block on the line itself
    assert errorOf("if true: a = 1\n    b = 2").find(MISSING + "2:5")
    # a line indented less than the block it ends, but deeper than the one around it
    assert errorOf("if true:\n        a = 1\n    b = 2").find(MISSING + "3:5")
    # in ( ) whose first statement starts a line
    assert errorOf("f = (x ->\n    a = x\n        a + 1\n)").find(MISSING + "3:9")

test "deeper lines that are blocks, continuations or comments are fine":
    ok = code ->
        catch: e -> return "$e"
        parse(code)
        true
    assert ok("if true:\n    a = 1\n    b = 2\nc = 3") == true
    assert ok("    a = 1\n    b = a\n") == true                     # all of it indented
    assert ok("a = 1\n        # a comment\nb = 2") == true
    assert ok("a = 1\n  ###\n  text\n  ###\nb = 2") == true
    assert ok("f = (x ->\n    a = x\n    a + 1\n)") == true
    assert ok("v = (catch: e -> return 0\n     risky())") == true   # first statement after (
    assert ok("x = 1\nv = ({ x == 1 }: 1\n  { }: 2)") == true
    assert ok("f(1,\n      2)") == true
    assert ok("xs = [\n    1,\n        2\n]") == true
    assert ok("f([1].map: x ->\n    x + 1\n)") == true

test "a deeper line starting with an operator continues the value of an assignment or call":
    g = x -> x
    x = 1
        * 2
    assert x == 2
    y = g(1)
        + 2
    assert y == 3
    z = true
        and false
    assert z == false
    # at the same indentation it is a statement of its own
    w = ->
        v = 1
        -1
    assert w() == -1

test "a call without parentheses inside one takes its argument up to a comparison, and, or, xor":
    solve = x -> x + 1
    valid = x -> x > 0
    ex = 1
    assert solve ex == 2
    assert solve ex == 2, "and a message"
    assert 2 == solve ex
    assert solve ex + 1 == 3
    assert solve solve ex == 3
    assert valid ex and valid 2
    assert not solve ex == 3
    xs = [1, 2]
    assert xs.map solve == [2, 3]
    class P(x)
    mk = x -> P(x)
    assert mk ex isa P
    r = if solve ex == 2: "yes"
    assert r == "yes"
    f = -> return solve ex == 2
    assert f() == true
    # the first call takes it all: print(x == 3), not (print x) == 3
    g = x -> x
    t = g ex == 1
    assert t == true
    # without a comparison the inner call takes the rest, commas included
    h = a, b -> a + b
    u = g h 1, 2
    assert u == 3
    # a single line continues with a deeper operator line
    assert solve ex
        == 2

test "return takes guards or an if with a block, as an assignment does":
    sign = x ->
        return { x > 0 }: "pos"
               { x < 0 }: "neg"
               {       }: "zero"
    assert sign(3) == "pos" and sign(-1) == "neg" and sign(0) == "zero"
    size = x ->
        return if x > 9: "big"
        else: "small"
    assert size(10) == "big" and size(1) == "small"
    # in a block it returns from the function around it
    first = xs ->
        xs.each: x ->
            return if x > 2: "big $x"
            else: continue
        "none"
    assert first([1, 5]) == "big 5" and first([1]) == "none"
    # without a block it is still a postfix if
    went = done ->
        return if done
        "went on"
    assert went(true) == null and went(false) == "went on"

test "assert(x) followed by more is a call in an expression, like f(x)":
    # as a whole statement assert(...) checks its arguments
    x = -2.5
    assert(x == -2.5)
    assert (x == -2.5)
    assert(x < 0, "a message")
    assert try("assert(1 == 2)".eval, "threw") == "threw"
    # with more after it, it parses as any call does: assert(x).abs == 2.5 is (assert(x)).abs == 2.5
    assert try("assert(-2.5).abs == 2.5".eval, "threw") == "threw"   # null has no 'abs'
    assert try("y = assert(1) == null".eval, "threw") == true   # assert gives null
    assert try("y = assert(false) + 1".eval, "threw") == "threw"
    # a missing ')' is still reported
    assert try("assert(1 == 1".eval, "threw") == "threw"

test "assert checks its first argument, the others are its message":
    msgOf = fn -> (catch: e -> return e.msg
        fn()
        "passed")
    none = null
    assert msgOf(-> assert true, none) == "passed" and msgOf(-> assert 1 == 1, "a", none) == "passed"
    assert msgOf(-> assert none, "a") == "Assertion Failed: none\n  none is null\n  a"
    # as print writes them, and evaluated only when it fails
    var n = 0
    assert msgOf(-> assert n == 1, "n:", (n += 5), [1, "a"], none) == "Assertion Failed: n == 1\n  0 == 1\n  n: 5 [1, \"a\"] null"
    assert msgOf(-> assert n == 5, (n += 5)) == "passed" and n == 5
    assert msgOf(-> assert(false, "two\nlines")) == "Assertion Failed: false\n  two\n  lines"
    # as a value it is a function like any other
    f = assert
    assert msgOf(-> f(1, none)) == "passed" and msgOf(-> f(1 == 2, "a", 3)) == "Assertion Failed: false\n  a 3"
    assert msgOf(-> f()) == "assert needs a condition"

test "a failing assert shows the values it compared, each evaluated once":
    shown = fn -> (catch: e -> return e.msg.split("\n")[2:].map(l -> l.trim).join("|")
        fn()
        "passed")
    class P(x)
    a = 3; xs = [1, 2]; none = null
    assert shown(-> assert a + 1 == 5) == "4 == 5" and shown(-> assert a != 3) == "3 != 3"
    assert shown(-> assert a < 3) == "3 < 3" and shown(-> assert xs.size >= 3) == "2 >= 3"
    assert shown(-> assert P(1) == P("1")) == "P(x=1) == P(x=\"1\")"
    assert shown(-> assert xs[9] == 1) == "undefined == 1"
    assert shown(-> assert a isa String) == "3 isa String" and shown(-> assert a isa Number) == "passed"
    assert shown(-> assert not a isa Number) == "3 isa Number"
    var n = 0
    next = -> n += 1
    assert shown(-> assert next() == next()) == "1 == 2" and n == 2
    # of an `and` the part that failed, of an `or` all of them
    assert shown(-> assert a == 3 and xs.size == 3 and next() == 0) == "2 == 3" and n == 2
    assert shown(-> assert a == 4 or xs.isEmpty) == "3 == 4, xs.isEmpty is false"
    assert shown(-> assert a == 4 or a == 3 or next() == 0) == "passed" and n == 2
    assert shown(-> assert a == 3 and none) == "none is null"
    assert shown(-> assert not (a == 3 and xs.size == 2)) == "3 == 3, 2 == 2"
    assert shown(-> assert not (a == 3 or xs.size == 3)) == "3 == 3"
    # nothing to add to a plain true or false
    assert shown(-> assert xs.has(3)) == "" and shown(-> assert not xs.has(1)) == ""
    assert shown(-> assert not a) == "a is 3"
    # undefined is an UndefinedError, that tells where it came from
    e = (catch: e -> return e
        assert a == 3 and xs[9], "why")
    assert e.msg == "Assertion Failed: a == 3 and xs[9] (undefined: no index 9, the list has 2 elements)\n  why" and isDefined(e.origin)

test "assert with a condition as its message, or a text as its condition, does not compile":
    failed = code -> (catch: e -> return "$(isString(e) and e or e.msg)"
        code.eval
        "passed")
    ["assert 1 < 2, 2 < 3", "assert(1, not 2)", "assert 1, true", "assert 1, 2 isa Number and 3"].each: code ->
        assert failed(code).find("checks only its first argument"), code, failed(code)
    assert failed("x = 1\nassert \"text\", x").find("assert on line 2 starts with a text")
    assert failed("assert 1, \"text\", 2, [1]") == "passed"
    # another assert is a function like any other
    assert failed("assert = a, b -> b\nassert(\"text\", 1 < 2)") == "passed"

test "assert throws when given a block":
    # a block after a call without parentheses goes to the outer call: here to assert
    # (Decimal.precision(2) without its block still ran: it sets the precision for the rest of the
    # task, so the outer block puts it back)
    r = Decimal.precision(6): try("assert Decimal.precision(2): 10.00 / 3 == 3.33".eval, "threw")
    assert r == "threw" and Decimal.precision == 6
    assert(Decimal.precision(2): 10.00 / 3 == 3.33)

test "a name may start with a word of the language, as notes, anders and nullable":
    notes = [3]; anders = 4; orders = 5; xorb = 6; isabel = 7
    assert notes.size + 1 == 2 and [notes] == [[3]] and notes + [1] == [3, 1]
    assert not notes.isEmpty
    assert "$notes $(notes) $(notes + [1])" == "[3] [3] [3, 1]"
    id = x -> x
    r = id notes
    assert r == [3]
    r = id notes == [3]
    assert r == true
    r = if notes: "some"
    assert r == "some"
    r = { notes.isEmpty }: "none"
        {               }: "some"
    assert r == "some"
    assert (true and notes) == [3] and (false or orders) == 5
    assert (true and anders) == 4 and (true xor xorb) == false
    assert [anders + 1, orders + 1, xorb + 1, isabel + 1] == [5, 6, 7, 8]
    trueish = 1; falsey = [2]; nullable = 3; undefinedx = 4
    assert [trueish, falsey[1] + 1, nullable, undefinedx] == [1, 3, 3, 4]
    r = id nullable
    assert r == 3
    iffy = 1; unlessy = 2; elsewhere = 3
    assert iffy + unlessy + elsewhere == 6

test "a word of the language ends where a name would":
    # these were read as `not es`, `true and b`, `3 isa Number`, `1 if fy`
    threw = code -> try(code.eval, "threw") == "threw"
    assert threw("es = false; [1].map(x -> notes)")
    assert threw("es = false; print(notes)")
    assert threw("b = 3; (true) andb") and threw("b = 3; (false) orb") and threw("b = 3; (true) xorb")
    assert threw("(3) isaNumber")
    assert threw("fy = true; 1 iffy") and threw("y = false; 1 unlessy")
    assert threw("x = true; if false: 1\nelse ifx: 2")
    # a line that starts with a name as elsewhere is not the else of the if above it
    assert "elsewhere = 3; if false: 1\nelsewhere + 1".eval == 4
    var called = false
    elsewhere = ->
        b = args["block"]
        called = b()
    if true: 1
    elsewhere: 7
    assert called == 7
    # without a letter after it, the word needs no space
    assert not(false) and (true)and(true) and (false)or(true)
    # nor for what splits a script in statements (the live editor, parse error hints)
    starts = parsehint.statementsOf("if x: 1\nelse: 2\nelsewhere: 3").map(st -> st.from)
    assert starts == [1, 3]

test "guards lined up below a guard are one statement, for what splits a script too":
    starts = code -> parsehint.statementsOf(code).map(s -> s.from)
    assert starts("x = 1\n{ x }: 1\n{ }: 2\nx\n{ x }: 3") == [1, 2, 4, 5]
    # with blank lines, comments and bodies between them, as in the grammar
    apart = "{ false }:\n    1\n\n# two\n{ true and\n  true }: 2\n\n{ }: 3"
    assert starts(apart) == [1] and apart.eval == 2
    # brackets in the condition, and in texts in it
    assert starts("{ f({a=1}) == \"}\" }: 1\n{ x == '{' }: 2\n{ \"\\\"}\" }: 3") == [1]
    # an object or a function in { } is no guard, nor is a guard after it part of it
    assert starts("{ x }: 1\n{a=1}.a\n{ x }: 2\n{{ x }}\n{ x -> 1 }") == [1, 2, 3, 4, 5]
    assert starts("v = { x }: 1\n    { }: 2\n{ x }: 3") == [1, 3]

test "return in a ( ) of a return":
    f = x ->
        return (
            return (
                throw "x" if x > 1
                5
            ) if x
            6
        )
    assert f(1) == 5 and f(null) == 6 and try(f(2), "error") == "error"

test "return in a condition or lazy argument of a catch handler ends the function":
    f = x ->
        catch: e ->
            return 5 if x == 1
            return 6 if x == 3
            [1].each: i -> return 7 if x == 4
            3
        throw "x"
    assert [f(0), f(1), f(3), f(4)] == [3, 5, 6, 7]
    v = (
        catch: e ->
            return 8 unless false
            3
        throw "x"
    )
    assert v == 8

test "a text nested too deep is an error, for json too":
    deep = n, a, b -> a.times(n) + b.times(n)
    assert json.parse(deep(500, "[", "]")).size == 1
    assert try(json.parse(deep(200000, "[", "]")), "error") == "error"
    assert try(deep(200000, "(", ")").eval, "error") == "error"

test "a task as an element or argument, not only the last":
    f = x -> x + 1
    xs = [!f(1), !f(2) + 1, 3]
    assert xs[1].value == 2 and xs[2].value == 4 and xs[3] == 3
    m = [a=!f(1), b=2]
    assert m["a"].value == 2 and m["b"] == 2
    o = {a=1, b=!f(1), c=3}
    assert Object.get(o, "b").value == 2 and o.c == 3
    g = a, b -> a.value + b
    assert g(a=!f(1), 5) == 7
    assert g(!f(1), 5) == 7
    lines = [
        !f(1)
        !f(2),
        3
    ]
    assert lines[1].value + lines[2].value + lines[3] == 8
    ys = [!(x = 1; f(x)), !(f(1)) , !(f(1)) + 1, 4]
    assert ys[1].value == 2 and ys[2].value == 2 and ys[3].value == 3 and ys[4] == 4
    # a statement in a task still takes all its arguments
    var got = null
    set = a, b -> got = [a, b]
    t = !set 1, 2
    t.value
    assert got == [1, 2]

test "a function in ( ) called at once, anywhere in an expression":
    assert [(-> 3)(), 2] == [3, 2]
    assert [1, (x -> x)(2), 3] == [1, 2, 3]
    assert [a=(-> 3)(), b=2] == [a=3, b=2]
    assert [|(-> 3)(), 2|] == [|3, 2|]
    assert max((-> 3)(), 2) == 3
    assert (1 + (x, y -> x * y)(3, 4) * 2) == 25
    assert [(-> 3).call, 2] == [3, 2]
    assert [1, 2].map((x -> x * 2)) == [2, 4]
    assert isFunction([(x -> x), 2][1])

test "comparisons chain: 1 < x < 3 is 1 < x and x < 3":
    x = 2
    var y = 2
    assert 1 < x < 3 and not (1 < x < 2) and not (2 < x < 3)
    assert 1 < y < 3 and 3 > y >= x > 1 and 1 <= x <= 2 < 4 < 5
    assert (1 < x < 3) == true and (1 < x < 1) == false
    assert x == y == 2 and not (x == y == 3) and 1 < x == y < 3
    assert "a" < "b" < "c"
    # a chain is tighter than not, and, or
    assert not 1 < x < 2 and 0 < y < 3
    # ( ) make it no chain, and isa is not part of one
    assert (x == 2) == true and ((1 < x) == true) and (x isa Number == true)
    assert [1, 5, 9].filter(e -> 2 < e < 8) == [5]
    # a block belongs to the last value
    same = x -> x
    assert same(0 < 1 < [1, 2, 3].count: e -> e > 1) == true

test "a chain evaluates its values once, from left to right, up to the comparison that fails":
    seen = List.mutable
    v = x -> seen.add(x); x
    ran = &chain ->
        seen.clear
        res = chain()
        [res, seen.toList]
    assert ran(v(1) < v(2) < v(3)) == [true, [1, 2, 3]]
    assert ran(v(5) < v(2) < v(3)) == [false, [5, 2]]
    assert ran(v(1) < v(2) < v(2) < v(9)) == [false, [1, 2, 2]]
    assert ran(v(1) < v(2) < v(3) < v(4) <= v(4) < v(6)) == [true, [1, 2, 3, 4, 4, 6]]
    # the same code twice runs twice
    var $n = 0
    next = -> $n += 1; $n
    assert next() < next() < next() and $n == 3
    # a var is read when its turn comes, also when a later value changes it
    var y = 1
    bump = -> y += 1; y
    r = y < bump() < y + 5
    assert r and y == 2
    # in a function, a method, and with args
    f = a ->
        if 0 < a <= 10: return "in"
        "out"
    assert f(5) == "in" and f(11) == "out"
    g = -> 1 < args.size + 1 < 3
    assert g(1) and not g(1, 2)
    mutable class C(var n):
        ok = -> 0 < n < 5
    assert C(3).ok and not C(7).ok

test "a chain in an assert shows the comparison that failed":
    fails = &test -> (catch: e -> return e.msg
                      test())
    x = 2
    v = n -> n
    assert fails((assert 1 < x < 2)) == "Assertion Failed: 1 < x < 2\n  2 < 2"
    assert fails((assert 1 < v(7) < 5, "why")) == "Assertion Failed: 1 < v(7) < 5\n  7 < 5\n  why"
    assert fails((assert 1 < [][1] < 5)) == "cannot compare 1 < undefined (undefined: no index 1, the list is empty)"

test "a chain that is likely a mistake is an error":
    fails = code -> (catch: e -> return e
                     code.eval
                     null)
    assert fails("1 < 2 > 1").startsWith("cannot chain `<` and `>` on line 1")
    assert fails("1 != 2 != 1").startsWith("cannot chain `!=` and `!=` on line 1")
    assert fails("a = 1; a == 1 == true").startsWith("a chain of comparisons on line 1 has true or false in it")

test "a mistake inside many ( does not take longer with each of them":
    # how long the parser takes to find out that code is wrong
    took = code ->
        start = time()
        error = (
            catch: e -> return "$e"
            code.eval
            null
        )
        assert error and error.find("parse error"), code
        time() - start
    shapes = [
        "unclosed"=(n -> "x = " + "(".times(n) + "1"),
        "closed, with a mistake inside"=(n -> "x = " + "(".times(n) + "1 +* 2" + ")".times(n)),
        "with an operator before them"=(n -> "x = " + "-(".times(n) + "1"),
        "after not"=(n -> "not (".times(n) + "1"),
        "on lines of their own"=(n -> "x = " + "(\n  ".times(n) + "1"),
        "in blocks"=(n -> "if a:\n  b = " + "(".times(n) + "1")
    ]
    # a few first: when each ( makes it 6 times slower, 100 would take forever
    [7, 100].each: n ->
        slow = shapes.filter(_, make -> took(make(n)) > 0.1 and took(make(n)) > 0.1)
        assert slow.keys.toList == [], "with $n of them"

test "a long line does not take longer than the same code on many lines":
    took = code ->
        start = time()
        parse(code)
        time() - start
    n = 20_000
    list = value, on -> "x = [\n" + List.fill(n, value).join("," + on) + "]"
    shapes = [
        "numbers in a list"=(on -> list("1", on)),
        "calls in a list"=(on -> list("f(1)", on)),
        "after a tab"=(on -> list("\t1", on)),
        "statements"=(on -> List.fill(n, "f(1)").join(on.replace(" ", "; ")))
    ]
    # when each value looks for the start of its line it takes 14 times as long; the computer may be busy
    slower = make -> [1, 2, 3, 4, 5].all(_ -> took(make(" ")) > 5 * took(make("\n")))
    slow = shapes.filter(_, make -> slower(make))
    assert slow.keys.toList == []

test "a long text in triple quotes does not take longer than its lines in many short ones":
    took = code ->
        start = time()
        parse(code)
        time() - start
    # so many texts, together of 20_000 lines
    texts = count, quotes, line ->
        body = List.fill(20_000 // count, "    $line\n").join("")
        List.fill(count, "x = $quotes\n$body    $quotes\n").join("")
    shapes = [
        "with a dollar"=(count -> texts(count, "\"\"\"", "abc \$x")),
        "plain"=(count -> texts(count, "'''", "abc")),
        "with quotes in it"=(count -> texts(count, "\"\"\"", "a \"\"\" b"))
    ]
    # when each line looks for the closing quotes it takes over 10 times as long; the computer may be busy
    slower = make -> [1, 2, 3, 4, 5].all(_ -> took(make(1)) > 5 * took(make(100)))
    slow = shapes.filter(_, make -> slower(make))
    assert slow.keys.toList == []

test "a literal, a list and a function may be large":
    # around the sizes that take a byte more in bytecode, and over 100_000
    [127, 128, 8191, 8192, 100_001, 524_287, 524_288].each: n ->
        text = "a".times(n - 1) + "b"
        assert "x = \"$text\"\nx".eval == text
        assert "x = '''\n$text\n'''\nx".eval == text
    list = values -> "x = [$(values.join(", "))]\nx".eval
    many = 100_001
    assert list(List.fill(many, "7")) == List.fill(many, 7)
    # different ones, each a value of the module
    k = 40_000
    assert list(k.to(k * 2)) == k.to(k * 2)
    map = list(1.to(k).map(i -> "k$i=$i"))
    assert map.size == k and map["k1"] == 1 and map["k$k"] == k
    # bytecode: calls, and a function of that many statements
    assert list(List.fill(k, "max(1, 2)")) == List.fill(k, 2)
    steps = List.fill(k, "    c += 1\n").join("")
    assert "var c = 0\nf = ->\n$steps    c\nf()".eval == k

test "code may start with an empty line":
    assert "\na = 1\nb = 2\na + b".eval == 3
    assert "\n\na = 1\nb = 2\na + b".eval == 3
    assert "\r\na = 1\r\nb = 2\r\na + b".eval == 3
    assert "\n  a = 1\n  b = 2\n  a + b".eval == 3
    assert "\n\ta = 1\n\tb = 2\n\ta + b".eval == 3
    assert "\nx = 1\n + 2\nx".eval == 3
    assert "\nx = { false }: 1\n    {       }: 2\nx".eval == 2
    assert "\nf = ->\n  1\n  2\nf()".eval == 2
    # the indentation still counts
    error = code -> (catch: e -> return "$(e.msg)"
                     code.eval
                     null)
    assert error("\na = 1\n b = 2").find("no indentation here")
    assert error("\n a = 1\nb = 2").find("parse error")
