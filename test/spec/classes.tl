# ---- declaring classes ----

test "class statement":
    class Point(x, y):
        len = -> (this.x ** 2 + this.y ** 2) ** 0.5
    assert Point(3, 4).len == 5
    assert Point(3, 4) isa Point
    assert isUserClass(Point)

test "class statement without arguments, without a body, on one line":
    class NoArgs:
        f = -> 42
    class NoBody(a, b)
    class Nothing
    class OneLine(x): double = -> x * 2
    assert NoArgs().f == 42
    assert NoBody(1, 2).b == 2
    assert Nothing() isa Nothing
    assert OneLine(21).double == 42

test "class expression is the same":
    Point = { x, y -> sum = -> x + y }
    assert Point(1, 2).sum == 3
    anon = { x -> }(5)
    assert anon.x == 5
    X = { x -> 1 }  # an expression statement in the constructor
    assert X(5).x == 5

test "arguments are fields, unless local":
    class Rule(local line, local debug(=false)):
        local parts = line.split(": ")
        name = parts[1]
        ranges = parts[2].split(" or ").map(r -> r.split("-").map(Number))
        valid = n -> ranges.any(r -> n >= r[1] and n <= r[2])
    r = Rule("seat: 1-3 or 5-7")
    assert r.name == "seat"
    assert r.valid(2) and r.valid(7) and not r.valid(4)
    assert try(r.parts, "no field") == "no field"
    assert try(r.line, "no field") == "no field"
    assert try(r.debug, "no field") == "no field"
    assert _fields_of(r).map(kv -> kv[1]) == ["name", "ranges"]
    assert r == Rule("seat: 1-3 or 5-7", true)

test "arguments with defaults, lazy arguments":
    class D(x(=3), local y(=4)):
        sum = x + y
    assert toString(D()) == "D(x=3, sum=7)"
    assert toString(D(1, 1)) == "D(x=1, sum=2)"
    # a lazy argument is no field
    class L(&lazy):
        value = lazy
    assert toString(L(1 + 1)) == "L(value=2)"

test "top level names are fields, local names are not":
    mutable class Acc(local xs):
        var total = 0
        local var n = 0
        while n < xs.size:
            n += 1
            total += xs[n]
        first, local second, var last = (-> return xs[1], xs[2], xs[-1])()
        both = first + second
    a = Acc([1, 2, 3])
    assert toString(a) == "*Acc(total=6, first=1, last=3, both=3)"
    assert try(a.n, "no field") == "no field"
    assert try(a.second, "no field") == "no field"

test "a local can have the name of a field":
    class Name(local name):
        name = name.trim
    assert Name("  a ").name == "a"
    class Clean(local text):
        local text = text.trim
        text = text.upper
    assert Clean(" b ").text == "B"

test "fields set conditionally are expressions":
    class Sign(local n):
        sign = { n < 0 }: -1
               {       }: 1
        kind = if n == 0: "zero"
               else: "number"
        big = n > 100
    assert Sign(-5).sign == -1 and Sign(5).sign == 1
    assert Sign(0).kind == "zero" and Sign(500).big and not Sign(5).big

test "names in blocks of the constructor are locals of those blocks":
    class Blocks(local n):
        if n > 0:
            x = 1
        [1].each: y -> z = y
        size = n
    assert _fields_of(Blocks(1)).map(kv -> kv[1]) == ["size"]

test "local is only a keyword before a name":
    local = 5
    assert local + 1 == 6
    local, other = (-> return 1, 2)()
    assert local == 1 and other == 2
    class C:
        local = -> "a method named local"
    assert C().local == "a method named local"

test "local outside a class is an ordinary local":
    local x = 3
    local var y = 1
    y += x
    assert y == 4
    f = ->
        local z = 10
        z + 1
    assert f() == 11

test "local and var arguments are only for classes":
    errorOf = code ->
        catch: e -> return "$e"
        code.eval
        null
    assert errorOf("f = (local x -> x)").find("only a class has 'local' arguments")
    assert errorOf("f = (var x -> x)").find("only a class has 'var' arguments")

test "a name declared twice in a class is an error":
    errorOf = code ->
        catch: e -> return "$e"
        code.eval
        null
    assert errorOf("class D(x):\n    x = 2").find("'x' on line 2 is already declared in class D; use 'local x'")
    assert errorOf("mutable class D:\n    x = 1\n    var x = 2").find("already declared")
    assert errorOf("class D:\n    f = -> 1\n    f = -> 2").find("'f' on line 3 is already declared in class D")
    assert errorOf("class D:\n    x = 1\n    x = -> 2").find("already declared")

test "objects resolve methods then fields":
    class Base:
        x = 42
    class Test:
        extend Base
        x = -> 100
    assert Test().x == 100
    assert Test() isa Test

test "fields in declaration order":
    class Order(b, a):
        d = 1
        c = 2
    assert _fields_of(Order(1, 2)).map(kv -> kv[1]) == ["b", "a", "d", "c"]
    assert toString(Order(1, 2)) == "Order(b=1, a=2, d=1, c=2)"

test "static":
    class Point(x, y):
        static origin = -> Point(0, 0)
        static dims = 2
        static make = x, y -> Point(x, y)
    assert Point.origin == Point(0, 0)
    assert Point.dims == 2
    assert Point.make(1, 2).y == 2
    # the old spelling still works
    class Old:
        class answer = 42
    assert Old.answer == 42

test "named class method":
    class Test:
        static foo = in -> in + 2
        static bar = 42
    assert Test.foo(in=40, 1, 2) == 42
    assert Test.foo(1, in=40, 2) == 42
    assert Test.foo(1, 2, in=40) == 42
    assert Test.foo(40, x=1, y=1) == 42
    assert Test.foo(x=1, 40, y=1) == 42
    assert Test.foo(x=1, y=1, 40) == 42

    assert Test.bar == 42
    assert Test.bar(100) == 42
    assert Test.bar(x=100) == 42
    assert Test.bar(1, 2, 3, x=1, y=2, z=3) == 42

test "named constructors":
    class Test(local x, y):
        z = x or 200
    t = Test(y=100)
    assert t.y == 100
    assert try(t.x, "this") == "this"
    assert t.z == 200

test "named method":
    class Test:
        tocall = in -> in + 2
    t = Test()
    assert t.tocall(1, in=40, 2) == 42
    assert t.tocall(40, x=1, y=2) == 42

test "objects can be callable":
    class Base:
        call = res -> res
    class Test:
        extend Base
    o = Test()
    assert o("hello") == "hello"

# ---- write once ----

test "a field is set once, only by the constructor":
    class Point(x, y)
    p = Point(1, 2)
    assert try((p.x = 3), "threw") == "threw"
    assert try(p._set("x", 3), "threw") == "threw"
    assert p.x == 1
    errorOf = &f ->
        catch: e -> return e.msg
        f()
        null
    assert errorOf(p.x = 3).find("cannot set Point.x, it is not a var field")
    # this.x = v sets a var field, also in the constructor
    class Inside(x):
        local r = errorOf(this.x = 2)
        reason = r
    assert Inside(1).reason.find("cannot set Inside.x, it is not a var field")

test "a helper method cannot set a field, even while constructing":
    class Helped:
        init = -> this.x = 1
        local r = try(init, "threw")
        x = r
    assert Helped().x == "threw"

test "a field not set by the constructor becomes null":
    class Maybe(local a):
        if not a: return
        x = 1
        y = 2
    assert Maybe(true).x == 1
    assert Maybe(false) isa Maybe
    assert Maybe(false).x == null
    assert _fields_of(Maybe(false)) == [["x", null], ["y", null]]
    # a return from a block of the constructor too
    class Early(local xs):
        xs.each: x -> if x > 1: return
        all = "small"
    assert Early([1]).all == "small" and Early([1, 5]).all == null

test "reading a field before it is set throws":
    class Early:
        a = 1
        before = try(this.b, "unset")
        bareBefore = try(b, "unset")
        b = 2
    e = Early()
    assert e.before == "unset" and e.bareBefore == "unset" and e.b == 2
    class Order:
        y = x + 1
        x = 1
    assert try(Order(), "threw") == "threw"

test "an object is sealed once its fields are set, then it can be given away":
    registry = Set.mutable
    sizes = List.mutable
    class Node(name):
        size = 1
        # sealed: all fields set, so it can be hashed, compared and kept
        registry.add(this)
        sizes.add(Set(this, this).size)
    n = Node("a")
    assert sizes.toList == [1]
    assert registry.has(Node("a")) and registry.size == 1

test "an object given away before it is fully set cannot be hashed":
    class Half(a):
        check = try(Set(this), "not hashable")
        b = 2
    assert Half(1).check == "not hashable"
    class HalfMap(a):
        local m = Map.mutable
        check = try((m[this] = 1), "not a key")
        b = 2
    assert HalfMap(1).check == "not a key"

test "var fields":
    mutable class Counter:
        var count = 0
        var last
        inc = -> this.count += 1
    c = Counter()
    c.inc; c.inc
    assert c.count == 2 and c.last == null
    c.count = 10
    c.last = "x"
    assert c.count == 10 and c.last == "x"
    mutable class Start(var at)
    s = Start(5)
    s.at = 6
    assert s.at == 6

test "multiple values assigned to fields":
    mutable class Pair:
        a, b = (-> return 1, 2)()
        var c = 0
        var d = 0
        set = -> c, d = (-> return 3, 4)()
    p = Pair()
    assert p.a == 1 and p.b == 2
    p.set
    assert p.c == 3 and p.d == 4
    o = mutable {-> var x; var y }()
    o.x, o.y = (-> return 42, 43)()
    assert o.x == 42 and o.y == 43

# ---- implicit this ----

test "fields and methods are names inside the class":
    class Point(x, y):
        len = -> (x ** 2 + y ** 2) ** 0.5
        scaled = f -> Point(x * f, y * f)
        double = -> scaled(2)
        text = -> "($x, $y) $(len)"
    p = Point(3, 4)
    assert p.len == 5
    assert p.double == Point(6, 8)
    assert p.text == "(3, 4) 5"

test "implicit this in blocks and functions inside methods":
    mutable class Sum(xs, factor):
        var total = 0
        add = ->
            xs.each: x -> total += x * factor
            total
        scaled = -> xs.map(x -> x * factor)
        nested = -> xs.map(x -> [1].map(y -> x * factor + y))
    s = Sum([1, 2], 10)
    assert s.add == 30
    assert s.scaled == [10, 20]
    assert s.nested == [[11], [21]]

test "implicit this sets var fields":
    mutable class Counter:
        var n = 0
        inc = -> n += 1
        set = v -> n = v
        reset = -> (n = 0; this)
    c = Counter()
    c.inc; c.inc
    assert c.n == 2
    c.set(10)
    assert c.n == 10
    assert c.reset.n == 0

test "assigning an immutable field's name makes a local":
    class Name(name):
        trimmed = ->
            name = name.trim
            name
    n = Name("  a  ")
    assert n.trimmed == "a"
    assert n.name == "  a  "

test "op-assigning an immutable field is an error":
    assert try(eval("C = { x -> f = -> x += 1 }"), "threw") == "threw"

test "arguments and locals of a method hide members":
    class Shadow(x):
        arg = x -> x
        local = ->
            x = 99
            x
        field = -> x
    s = Shadow(1)
    assert s.arg(5) == 5 and s.local == 99 and s.field == 1

test "members hide names around the class":
    x = "outer"
    len = -> "outer"
    class Point(x):
        len = -> "method"
        getX = -> x
        getLen = -> len
    assert Point(1).getX == 1
    assert Point(1).getLen == "method"
    assert x == "outer"

test "members are late bound: a subclass overrides them":
    class Animal:
        sound = -> "..."
        speak = -> "says $sound"
    class Dog:
        extend Animal
        sound = -> "woof"
    assert Animal().speak == "says ..."
    assert Dog().speak == "says woof"

test "members of a base class are names in a subclass":
    class Base(a):
        hello = -> "hi $a"
    class Sub(local a, b):
        extend Base(a)
        both = -> "$hello $b $a"
    assert Sub(1, 2).both == "hi 1 2 1"
    assert Sub(1, 2) isa Base

test "comb rule: names around a class come before inherited members":
    helper = -> "outer"
    class Base:
        helper = -> "base"
        other = -> "base other"
    class Sub:
        extend Base
        callHelper = -> helper()
        callOther = -> other
        thisHelper = -> this.helper
    assert Sub().callHelper == "outer"
    assert Sub().callOther == "base other"
    assert Sub().thisHelper == "base"

test "comb rule: inherited members come before globals":
    class Base:
        print = -> "base print"
    class Sub:
        extend Base
        p = -> print
    assert Sub().p == "base print"

test "members of a base the compiler cannot see need this":
    class Base:
        hidden = -> "base"
    bases = [Base]
    B = bases[1]
    class Sub:
        extend B
        bare = -> hidden
        explicit = -> this.hidden
    assert Sub().explicit == "base"
    assert try(Sub().bare, "not found") == "not found"

test "the constructor sees members too":
    class C(x):
        y = x + 1
        double = -> x * 2
        z = double
    c = C(5)
    assert c.y == 6 and c.z == 10

test "an argument is the field in functions inside the constructor":
    mutable class C(var n):
        reader = -> n
        local get = -> n
        closures = [get]
        inc = -> n += 1
    c = C(1)
    c.inc
    assert c.reader == 2
    assert c.closures[1]() == 2

# ---- inner classes ----

test "inner classes see the members of the outer object":
    mutable class Grid(w, var label):
        class Cell(i):
            right = -> Cell(i + 1)
            wide = -> w
            name = -> "$label:$i"
        first = -> Cell(1)
        empty = -> Cell()
    g = Grid(10, "g")
    assert g.first.i == 1
    assert g.first.right.i == 2
    assert g.first.wide == 10
    c = g.first
    g.label = "h"
    assert c.name == "h:1"
    assert g.Cell(5).i == 5
    assert g.first isa g.Cell
    # a field argument not given is undefined, which a field cannot hold
    assert try(g.empty, "threw") == "threw"

test "inner classes are not part of the outer object's value":
    class Grid(w):
        class Cell(i)
    assert Grid(1) == Grid(1)
    assert Set(Grid(1), Grid(1)).size == 1
    assert toString(Grid(1)) == "Grid(w=1)"
    a = Grid(1)
    b = Grid(1)
    # objects of inner classes of different outer objects are of different classes
    assert a.Cell(1) == a.Cell(1)
    assert a.Cell(1) != b.Cell(1)

test "inner classes can be nested":
    class A(a):
        class B(b):
            class C(c):
                sum = -> a + b + c
            make = c -> C(c)
        make = b -> B(b)
    assert A(1).make(10).make(100).sum == 111

# ---- inheritance ----

test "objects resolve methods in extends left/depth first, then fields":
    class Base:
        x = -> 42
        y = 43
    class Test:
        extend Base
        x = 100
        y = -> 200
    assert Test().x == 42
    assert Test().y == 200

test "objects resolve left/depth first":
    Base1 = { -> x = (-> 100) }
    Base2 = { -> x = (-> 200) }
    Base3 = { -> x = (-> 300) }
    Base4 = { -> x = (-> 400) }
    Middle = { -> extend Base1; extend Base2; extend Base3 }
    Test = { -> extend Middle; extend Base4 }
    assert Test().x == 100

    # test isa operator
    assert Test() isa Test
    assert Test() isa Middle
    assert Test() isa Base1
    assert Test() isa Base2
    assert Test() isa Base3
    assert Test() isa Base4
    assert not Middle() isa Base4
    assert not Middle() isa Test

test "objects resolve left/depth first and super works over multiple inheritance":
    Base1 = { -> x = (-> 100); base1 = 1 }
    Base2 = { -> x = (-> 200); base2 = (-> 2) }
    Base3 = { -> x = (-> 300); base3 = 3 }
    Base4 = { -> x = (-> 400); base4 = (-> 4) }
    Middle = { -> extend Base1; extend Base2; extend Base3 }
    Test = { -> extend Middle; extend Base4; base3 = (-> super.base3); base4 = (-> super.base4) }
    assert Test().x == 100
    assert Test().base1 == 1
    assert Test().base2 == 2
    assert Test().base3 == 3
    assert Test().base4 == 4

test "a shared base class constructor runs once (diamond)":
    runs = List.mutable
    class Root(r):
        runs.add(r)
    class Left:
        extend Root(1)
        left = true
    class Right:
        extend Root(2)
        right = true
    class Both:
        extend Left
        extend Right
    b = Both()
    assert runs.toList == [1]
    assert b.r == 1 and b.left and b.right
    assert b isa Root and b isa Left and b isa Right

test "two base classes setting the same field is an error":
    class Base1:
        x = 100
    class Base2:
        x = 200
    class Test:
        extend Base1
        extend Base2
    assert try(Test(), "threw") == "threw"

test "super works for fields and methods":
    class Base1:
        x = 100
        m1 = -> 100
        m2 = -> this.x
    assert Base1().x == 100
    assert Base1().m1 == 100
    assert Base1().m2 == 100
    class Base2:
        y = 200
        m1 = -> 200
    class Test:
        extend Base1
        extend Base2
        tm1 = -> super.m1
        tm2 = -> super.m2
        tmx = -> super.x
        tmy = -> super.y
    assert Test().m1 == 100 # method resolves left/depth first
    assert Test().tm1 == 100
    assert Test().tm2 == 100
    assert Test().tmx == 100
    assert Test().tmy == 200

test "super when field or method is not in super, is an error":
    Base = { -> f1 = 10; m1 = (-> 20) }
    Test = { -> extend Base; f1 = (-> super.f1); m1 = (-> super.m1); tf1 = (-> super.f1); tm1 = (-> super.m1); tf2 = (-> super.f2); tm2 = (-> super.m2) }
    assert Test().f1 == 10
    assert Test().m1 == 20
    assert try(Test().tf1) == 10
    assert try(Test().tm1) == 20
    assert try(Test().tf2) == null
    assert try(Test().tm2) == null

test "named super":
    class Base:
        tocall = in -> in + 2
    class Test:
        extend Base
        tocall = -> super.tocall(1, in=40, 2)
    assert Test().tocall == 42

test "super is that of the class the method is in, also for an object of a deeper class":
    class A(x):
        name = -> "A$x"
        both = -> "A"
    class B(local x):
        extend A(x + 1)
        name = -> "B<$(super.name)>"
        both = -> [1, 2].map(n -> super.both + n).join
        early = super.name
    class C(local x):
        extend B(x * 2)
    class D(local x):
        extend C(x)
        name = -> "D<$(super.name)>"
        both = -> "D" + super.both
    assert B(1).name == "B<A2>" and C(1).name == "B<A3>" and D(1).name == "D<B<A3>>"
    assert C(1).both == "A1A2" and D(1).both == "DA1A2"
    assert D(1).early == "A3"

test "super in a class that extends nothing is an error, also for an object of a deeper class":
    class A: m = -> super.m
    class B: extend A
    assert try(A().m, "threw") == "threw" and try(B().m, "threw") == "threw"

test "safe operator works for objects":
    class Base:
        f = 100
        m = -> 200
    class Test:
        extend Base
        f2 = 300
        m2 = -> 400
    o = Test()
    assert o.f == 100
    assert o?f == 100
    assert o.m == 200
    assert o?m == 200
    assert o.f2 == 300
    assert o?f2 == 300
    assert o.m2 == 400
    assert o?m2 == 400

    # first will throw, second will return null and so will the try wrapper
    assert try(o.f3, "otherwise") == "otherwise"
    assert try(o?f3, "otherwise") == null

    Down = { -> extend Test; m3 = (-> super.m3) }
    assert try(Down().f2, "otherwise") == 300
    assert try(Down()?f2, "otherwise") == 300
    assert try(Down().f3, "otherwise") == "otherwise"
    assert try(Down()?f3, "otherwise") == null
    assert try(Down().m3, "otherwise") == "otherwise"
    assert try(Down()?m3, "otherwise") == "otherwise" # m3 exists, so safe operator does not help

# ---- value and mutable objects ----

test "a class without var fields is a value: compared by its fields":
    class P(x, y)
    assert P(1, 2) == P(1, 2)
    assert P(1, 2) != P(2, 1)
    assert not isMutableObject(P(1, 2)) and not isMutableObject(P)
    class Q(x, y)
    assert P(1, 2) != Q(1, 2)
    assert [P(2, 1), P(1, 2), P(1, 1)].sort == [P(1, 1), P(1, 2), P(2, 1)]

test "a mutable class is compared by identity, even without var fields":
    mutable class Node(name):
        var edges = List.mutable
    a = Node("a")
    assert a == a
    assert a != Node("a")
    assert isMutableObject(a) and isMutableObject(Node)
    mutable class Sub:
        extend Node("s")
    assert isMutableObject(Sub()) and Sub() != Sub()
    # a mutable class with no var fields still has identity, prints with *, and keeps non-var fields constant
    mutable class Fork(id):
        pickUp = -> args.block
    f1 = Fork(1)
    f2 = Fork(1)
    assert isMutableObject(Fork) and isMutableObject(f1)
    assert f1 == f1 and f1 != f2
    assert Set(f1, f2, f1).size == 2
    assert toString(f1) == "*Fork(id=1)"
    assert try((f1.id = 2), "threw") == "threw"
    assert f1.id == 1
    # anonymous mutable class without var fields
    Anon = mutable { x -> }
    assert isMutableObject(Anon) and Anon(1) != Anon(1)
    # no body, no args
    mutable class Marker
    assert isMutableObject(Marker) and Marker() != Marker()
    # inner mutable class inside a value class
    class Table(name):
        mutable class Seat(n)
    t = Table("t")
    assert not isMutableObject(t) and isMutableObject(t.Seat) and t.Seat(1) != t.Seat(1)

test "only mutable classes can have var fields":
    errorOf = code ->
        catch: e -> return "$e"
        code.eval
        null
    assert errorOf("class Bad(var x)").find("mutable class Bad")
    assert errorOf("class Bad:\n    var x = 0").find("mutable class Bad")
    assert errorOf("Bad = { -> var x = 0 }").find("mutable class Bad")
    assert errorOf("({ -> var x = 0 })()").find("mutable {")
    # local var in a value class constructor is a local, not a field, so it is allowed
    class Sum(local xs):
        local var s = 0
        xs.each: x -> s += x
        total = s
    assert not isMutableObject(Sum) and Sum([1, 2, 3]) == Sum([6])

test "mutable is only a keyword before class or anonymous class":
    mutable = 5
    assert mutable + 1 == 6
    xs = [1, 2].mutable
    assert xs.toList == [1, 2]
    f = o -> o.x
    mutable = f
    assert mutable({x=7}) == 7
    assert mutable { x = 7 } == 7

test "value objects in sets, lists and maps, and their mutable versions":
    class P(x, y)
    s = Set(P(1, 2), P(1, 2), P(2, 1))
    assert s.size == 2 and s.has(P(1, 2)) and not s.has(P(3, 3))
    assert [|P(1, 2), P(1, 2)|].size == 1
    ms = Set.mutable(P(1, 2))
    ms.add(P(1, 2)).add(P(5, 5))
    assert ms.size == 2 and ms.has(P(5, 5))
    ms.del(P(1, 2))
    assert ms.toList == [P(5, 5)]
    xs = [P(1, 2), P(2, 1)]
    assert xs.indexOf(P(2, 1)) == 2
    assert xs.toSet.size == 2
    ml = List.mutable(P(1, 2))
    ml.add(P(1, 2))
    assert ml.toSet.size == 1 and ml.indexOf(P(1, 2)) == 1
    m = Map([P(1, 2), "a"], [P(2, 1), "b"])
    assert m[P(1, 2)] == "a" and m[P(2, 1)] == "b"
    mm = Map.mutable(default=0)
    mm[P(1, 2)] += 1
    mm[P(1, 2)] += 1
    assert mm[P(1, 2)] == 2 and mm.size == 1 and mm.has(P(1, 2))
    mm.del(P(1, 2))
    assert mm.isEmpty

test "mutable objects in sets, lists and maps, and their mutable versions":
    mutable class Node(name):
        var edges = List.mutable
    a = Node("a")
    b = Node("a")
    s = Set(a, b, a)
    assert s.size == 2 and s.has(a) and s.has(b) and not s.has(Node("a"))
    a.edges.add(b)
    assert s.has(a) # changing it does not move it
    ms = Set.mutable(a, a)
    ms.add(b)
    assert ms.size == 2
    ms.del(a)
    assert ms.toList.size == 1 and ms.has(b)
    xs = [a, b]
    assert xs.indexOf(b) == 2 and xs.toSet.size == 2
    ml = List.mutable(a, b, a)
    assert ml.toSet.size == 2
    m = Map([a, 1], [b, 2])
    assert m[a] == 1 and m[b] == 2
    visited = Map.mutable(default=false)
    visited[a] = true
    assert visited[a] and not visited[b]
    visited[b] = true
    assert visited.size == 2

test "a value object holding a mutable value holds it by identity":
    class Box(items)
    xs = List.mutable(1)
    assert Box(xs) == Box(xs)
    assert Box(xs) != Box(List.mutable(1))
    assert Set(Box(xs), Box(xs)).size == 1
    assert Set(Box(List.mutable(1)), Box(List.mutable(1))).size == 2
    xs.add(2)
    assert Box(xs) == Box(xs)

test "a mutable class cannot extend a value class, and a value class cannot extend a mutable class":
    class Point(x, y)
    assert try(eval("Bad = mutable { -> extend Point(1, 2); var n = 0 }"), "threw") == "threw"
    assert try(eval("mutable class Bad:\n    extend Point(1, 2)"), "threw") == "threw"
    class Base(a)
    mutable class Counter:
        var n = 0
    errorOf = &f ->
        catch: e -> return e.msg
        f()
        null
    assert errorOf(mutable { -> extend Base(1); extend Counter }).find("Base is a value class")
    assert errorOf(mutable { -> extend Base(1) }).find("Base is a value class")
    # a non-mutable class cannot extend a mutable class
    assert errorOf({ -> extend Counter }).find("Counter is a mutable class")
    # a class without fields is no value class: a mutable class can extend it
    class Mixin:
        describe = -> "a mixin"
    mutable class Mut:
        extend Mixin
        var n = 0
    assert Mut().describe == "a mixin"
    # a mutable class can extend a mutable class (even one without var fields)
    mutable class Fork(id)
    mutable class FancyFork(local id, label):
        extend Fork(id)
    assert isMutableObject(FancyFork(1, "silver")) and FancyFork(1, "a") != FancyFork(1, "a")
    mutable class Sub:
        extend Counter
        label = "x"
    assert isMutableObject(Sub())

# ---- printing ----

test "printing shows class, fields and mutability":
    class Point(x, y)
    mutable class Counter:
        var count = 0
        var self = null
    c = Counter()
    assert toString(Point(3, 4)) == "Point(x=3, y=4)"
    assert toString(c) == "*Counter(count=0, self=null)"
    c.self = c
    assert toString(c) == "*Counter(count=0, self=<circular>)"
    assert [Point(1, "a")].toString == "[Point(x=1, y=\"a\")]"
    assert repr(Point(1, 2)).startsWith("<Point@")
    assert repr(c).startsWith("<*Counter@")
    assert repr(Counter).find("*Counter")
    assert not repr(Point).find("*")
    class Own(x):
        toString = -> "own $x"
    assert toString(Own(1)) == "own 1"

test "default arguments of a class, also expressions using arguments before them":
    mutable class P(x(=1), var y(=x + 10), local z(="z")):
        s = "$(z)$(y)"
        get = -> y
        inc = -> y += 1
    p = P()
    assert toString(p) == "*P(x=1, y=11, s=\"z11\")"
    p.inc
    assert p.get == 12
    assert P(5).y == 15 and P(5, 0).y == 0 and P(5, 0, "q").s == "q0"

test "a method can make an object of its own class, also when nothing after the class uses it":
    code = "class P(x, y):\n    len = -> x + y\n    add = d -> P(x + d, y + d)\n    static origin = -> P(0, 0)\n"
    code.eval
    P = (code + "P\n").eval
    assert P(1, 2).add(1) == P(2, 3)
    assert P.origin.add(1).len == 2

test "diamond class inheritance does not blow up isa or method lookup":
    class Root:
        hit = -> 42
    class Unrelated
    var a = { -> extend Root }
    var b = { -> extend Root }
    22.times:
        pa = a
        pb = b
        a = { -> extend pa; extend pb }
        b = { -> extend pa; extend pb }
    obj = a()
    start = time()
    assert obj.hit == 42
    assert obj isa Root
    assert not (obj isa Unrelated)
    assert try(obj.nope, "missing") == "missing"
    took = time() - start
    assert took < 0.05, "diamond class isa/method lookup took $(took)s (exponential blowup)"
