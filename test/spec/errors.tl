# error messages: values written as hotel code, close names suggested

errorOf = &f ->
    catch: e ->
        if isString(e): return e
        return e.msg
    f()
    null

test "a missing member shows the value as code, and a close name":
    xs = [1, 2, 3]
    assert errorOf(xs.sizee) == "[1, 2, 3] has no 'sizee'; did you mean 'size'?"
    assert errorOf({x=1, y=2}.z) == "{x=1, y=2} has no 'z'"
    m = [a=1]
    assert errorOf(m["b"].size) == "undefined has no 'size' (undefined: no key \"b\" in the map)"
    assert errorOf(3.split(",")) == "3 has no 'split'"

test "an object of a class shows its fields, a long value is cut off":
    class Point(x, y)
    assert errorOf(Point(1, 2).z) == "Point(x=1, y=2) has no 'z'"
    mutable class Counter(var count(=0))
    assert errorOf(Counter().cuont) == "*Counter(count=0) has no 'cuont'; did you mean 'count'?"
    long = "Once upon a time there was a long story that goes on and on"
    assert errorOf(long.x) == "\"Once upon a time there was a long story... has no 'x'"

test "a name that is not known suggests a close one: a local, an argument or a global":
    lenght = 3
    assert errorOf(lengt + 1) == "'lengt' is not known; did you mean 'lenght'?"
    g = number -> errorOf(numbr + 1)
    assert g(1) == "'numbr' is not known; did you mean 'number'?"
    assert errorOf(prnt) == "'prnt' is not known; did you mean 'print'?"
    assert errorOf(xyzzy) == "'xyzzy' is not known"

test "calling a value that is not a function":
    x = 3
    assert errorOf(x(1)) == "3 is not a function, it cannot be called"

test "an operator that does not apply names both sides":
    assert errorOf("ab" * 3) == "'*' is not an operator for: \"ab\" and 3"
    assert errorOf([1] - 2) == "'-' is not an operator for: [1] and 2"
    assert errorOf(-"x") == "'-' is not an operator for: \"x\""

test "setting an element of a List or Map is an error, it would not change it":
    xs = [1, 2]
    assert errorOf(xs[1] = 5).startsWith("cannot set an element of [1, 2]: a List cannot change; make it with .mutable")
    m = [a=1]
    assert errorOf(m["b"] = 2).startsWith("cannot set an element of [a=1]: a Map cannot change")
    assert errorOf(m["a"] += 1).startsWith("cannot set an element of [a=1]")
    assert xs == [1, 2] and m == [a=1]
    ys = xs.mutable
    ys[1] = 5
    assert ys.toList == [5, 2]
    assert xs.set(1, 9) == [9, 2]

test "x[k] = v evaluates x and k once, and calls a set of a class":
    class Grid(local w):
        cells = List.mutable()
        set = k, v -> cells.add([k, v])
    g = Grid(1)
    g[3] = 4
    assert g.cells.toList == [[3, 4]]
    counts = Map.mutable(default=0)
    var n = 0
    key = -> n += 1
    counts[key()] += 1
    assert n == 1 and counts[1] == 1

test "changing a name that is not a var is a compile error that says so":
    assert errorOf("x = 1\nf = -> x += 1\n".eval).startsWith("cannot change 'x' on line 2: it is not a var")
    assert errorOf("x = 1\nx += 1\n".eval).startsWith("cannot change 'x' on line 2: it is not a var")
    assert errorOf("x = 1\n\n\"\$true\"\n".eval).find("in a string on line 3")
    # characters of more than a byte above it do not move the line
    assert errorOf("x = \"é€😀éééé\"\ny = \"ééééééé\"\nx += 1\nz = 1\n".eval).startsWith("cannot change 'x' on line 3:")
    assert errorOf("n += 1\n".eval).startsWith("cannot change 'n' on line 1: it is not defined")
    assert errorOf("class P(x):\n    inc = -> x += 1\n".eval).startsWith("cannot change 'x' on line 2: it is a field")

test "a parse error is explained per statement, with the fix that makes it parse":
    assert parsehint.explain("x = (1 + 2\nprint x\n") == {line=1, col=11, label="missing `)`?"}
    assert parsehint.explain("a = 1\nxs = [1, 2\nprint xs\n") == {line=2, col=11, label="missing `]`?"}
    assert parsehint.explain("f = a, b\n    a + b\n").label == "missing `->`?"
    assert parsehint.explain("x = 1 +\n").label == "expected a value"
    assert parsehint.explain("x = 1\n") == null

test "a parse error says what is wrong in words, not in names of the grammar":
    said = code -> (found = parsehint.explain(code); [found.line, found.col, found.label])
    assert said("(1 +\n") == [1, 5, "expected a value"]
    assert said("f = x ->\n    y = (1 +\n\nprint 2\n") == [2, 9, "expected a value"]
    assert said("1 +* 2") == [1, 4, "unexpected `*`"]
    ["not", "!", "&"].each: code -> assert said(code)[3] == "expected a value", code
    assert said("var") == [1, 4, "expected more after `var`"]
    assert said("é = 1") == [1, 1, "unexpected `é`"]
    assert errorOf(")".eval) == "parse error: unexpected `)` at: 1:1"
    # every place a script can end at
    script = "class P(x, y):\n    len = -> (x ** 2 + y) // -1.5\nvar m = [a=1, \"b\"={c=2}]\nif not m.a == 1 and true: print \"n $$(m.a + 1)\", m[\"b\"].c\n"
    1.to(script.size): n ->
        msg = parsehint.parseError(script[:n])
        assert not msg or not Regex("[a-z]+[0-9]*_[0-9]|null").find(msg), "$n: $msg"

test "an unknown name in a string is reported on its own line":
    f = ->
        catch: e -> return e.stack.frame(1).line
        "a = 1\nb = 2\nprint \"$$nope\"\n".eval
    assert f() == 3

test "isa of errors":
    caught = f -> (catch: e -> return e
        f()
        null)
    undef = caught(-> [].max.abs)
    assert undef isa UndefinedError and undef isa Error and not (undef isa ArgumentError)
    plain = caught(-> "a" * 3)
    assert plain isa Error and not (plain isa UndefinedError)
    assert Error("x") isa Error and UndefinedError("x") isa Error and UndefinedError("x") isa UndefinedError
    dead = (!(Task.current.value)).result
    assert dead isa DeadlockError and dead isa Error

test "a condition does not assign, it compares":
    said = code -> (found = parsehint.explain(code); [found.line, found.col, found.label])
    want = "did you mean `==`?"
    assert said("if a = 3: 1") == [1, 6, want] and said("while a = 3: 1") == [1, 9, want]
    assert said("1 if a = 3") == [1, 8, want] and said("1 unless a = 3") == [1, 12, want]
    assert said("if b: 1\nelse if a = 3: 1") == [2, 11, want]
    assert said("x = if a = 3: 1") == [1, 10, want] and said("f = ->\n    return if a = 3\n    1") == [2, 17, want]
    assert said("if not a = 3: 1") == [1, 10, want] and said("if b and a = 3: 1") == [1, 12, want]
    assert said("if a[1] = 3: 1") == [1, 9, want] and said("if a.b = 3: 1") == [1, 8, want]
    assert said("{ b }: 1\n{ a = 3 }: 2") == [2, 5, want]
    assert ["f(a) = 3", "x 3 = 4"].map(code -> said(code)[3]) == ["unexpected `=`", "unexpected `=`"]
    assigns = "did you mean `==` in the assert on line 1? `a = ...` does not compare"
    assert errorOf("assert a = 3".eval) == assigns and errorOf('assert a = 3, "why"'.eval) == assigns
    # with another mistake next to it, there is no one fix
    assert said("if a = 3\n    1")[3] == "expected `==` to compare, as `=` assigns"

test "in ( ) only a var or a field can be set, a new name would be gone":
    said = name -> "did you mean `==` on line 1? An assignment in ( ) can only set a var, '$name' is a new name"
    assert errorOf("(a = 3)".eval) == said("a") and errorOf("a = 1; if (a = 3): 1".eval) == said("a")
    assert errorOf("(var a = 3)".eval) == said("a") and errorOf("(a, b = 3)".eval) == said("a")
    assert errorOf('"$(a = 3)"'.eval) == said("a")
    # a var
    q = [3, 2, 1].mutable
    seen = List.mutable
    var x = 0
    while (x = q.pop): seen.add(x)
    assert seen.toList == [1, 2, 3]
    q.add(5)
    while(x = q.pop): seen.add(x)
    assert seen[-1] == 5
    if (x = 7) > 6: seen.add(x)
    assert x == 7 and seen[-1] == 7
    # a var field
    mutable class C(var n):
        change = v -> (if (n = v): "set $n")
    c = C(1)
    assert c.change(4) == "set 4"
    assert (c.n = 6) == 6 and c.n == 6
    # a scope with more in it, a map, an object, and a name for a function or class
    v = (y = 3; y + 1)
    assert v == 4 and [a = 5].size == 1 and {b = 1}.b == 1
    r = (f = z -> z + 1)(2)
    p = (class P(p))(2)
    assert r == 3 and p.p == 2
