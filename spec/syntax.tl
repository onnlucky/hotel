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
