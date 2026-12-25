# natives take their arguments by the names in their docs too (src/natives/params.rs), and throw for others

fails = fn ->
    catch: e -> return e.msg
    fn()
    null

test "by name":
    assert 7.891.round(digits=2) == 7.89
    assert 7.891.round(rounding="floor", 1) == 7.8
    assert Decimal(7.891, digits=2) == 7.89
    assert Decimal(digits=1, rounding="ceil", value=1.41) == 1.5
    assert "abca".trim(chars="a") == "bc"
    assert "ab".times(n=2) == "abab"
    assert sqrt(x=4) == 2
    assert Regex(pattern="b+").find(text="abb") == 2
    assert [1, 2].join(separator="-") == "1-2"
    assert [1, 2].map(fn=(x -> x * 2)) == [2, 4]
    assert Object.get(key="x", object={x=1}) == 1

test "the others fill the rest":
    # as with a function: `f = a, b -> ...` called as f(b=2, 1)
    assert "abcb".replace(to="x", "b") == "axcx"
    assert [1, 2].mutable.insert(index=2, 8, 9).toList == [1, 8, 9, 2]
    xs = [1, 2, 3].mutable
    xs.set(value=9, 1)
    assert xs.toList == [9, 2, 3]
    assert "hello world".find("o", from=6, 7) == null
    assert "hello world".find(text="o", 6) == 8
    assert bool(false, yes=1, 2) == 2

test "left out":
    assert "hello".slice(last=2) == "he"
    assert [1, 2, 3].slice(last=-2) == [1, 2]
    assert [1, 2, 3].slice(2, last=2) == [2]
    assert bool(false, no=3) == 3
    assert bool(1, no=3) == true
    assert [].max(default=1) == 1
    assert fails(-> [1].mutable.set(value=1)) == "'set' misses its argument 'index'"

test "options and blocks":
    assert "a, b".split(on=",", trim=true) == ["a", "b"]
    assert ([1, 2].reduce(initial=3): a, b -> a + b) == 6
    assert [1, 2].reduce(initial=3, fn=(a, b -> a + b)) == 6
    assert (Decimal.precision(digits=2): 1.00 / 3) == 0.33
    assert if(condition=true, then=1) == 1
    assert Map(a=1, digits=2)["digits"] == 2
    assert Map.mutable(default=0, b=2)["b"] == 2

test "lazy":
    ran = Var.new(false)
    if(false, then=ran.set(true))
    assert not ran.get
    assert if(true, then=ran.set(true) or 1)
    assert ran.get

test "not there":
    assert fails(-> 7.8.round(digit=2)) == "'round' has no argument named 'digit'; did you mean 'digits'?"
    assert fails(-> sqrt(y=1)) == "'sqrt' has no argument named 'y', it has: x"
    assert fails(-> "a".size(x=1)) == "'size' has no argument named 'x'"
    assert fails(-> List(a=1)) == "'List' has no argument named 'a'"
    assert fails(-> print(1, sepp=2)) == "'print' has no argument named 'sepp'; did you mean 'sep'?"
    assert fails(-> "a".split(on="a", on="b")) == "'split' got its argument 'on' twice"
    xs = [1].mutable
    assert fails(-> xs.add(value=2))
    assert xs.toList == [1]
    var ys = [1]
    assert fails(-> ys.add(value=2))
    assert ys == [1]

test "as documented":
    # the names in params.rs are those of the signature of the doc
    named = text ->
        text.split(", ").map(p -> p.split("=")[1]).filter(p -> p != "").map: p ->
            { p.startsWith("**") }: "**"
            { p.startsWith("*") }: "*"
            {                   }: p
    wrong = List.mutable
    check = keys, params ->
        if params == null or params == "**": return
        key = completion.findDoc(keys)
        if not key: return
        have = named(params.replace("?", "")).filter(p -> not p.startsWith("~"))
        docs = named(completion.docSig(key)[2:-2])
        if have != docs: wrong.add("$key has $have, its doc $docs")
    own = (-> args)()
    task = !1
    values = [
        "a", own, 1, 1.5, 1.5f, true, [1], [1].mutable, [|1|], [|1|].mutable, [a=1], [a=1].mutable,
        Bytes(1), Bytes.mutable(1), Buffer.new, Regex("a"), Regex("a").match("a"), (x -> x), task, Queue.new,
        Task.stacktrace, Var.new(1), Image.new(1, 1), Path2D.new, crypto.Hash("md5"), WeakMap.new, WeakValueMap.new
    ]
    values.each: v ->
        completion.memberNames(v).each: n -> check(completion.docKeysFor("?", v, n), _params_of(v, n))
    completion.globalNames.each: n ->
        v = try(_env.get(n)) or try(n.eval)
        check([n], _params_of(v))
        if ["List", "Map", "Set", "Object", "Task", "Decimal", "Float", "Bytes", "Buffer", "Regex", "Image", "Canvas",
            "Path2D", "Queue", "Var", "crypto"].has(n):
            check([n], _params_of(v, "call"))
            completion.memberNames(v).each: m -> check(["$n.$m"], _params_of(v, m))
    if wrong.size > 0: throw wrong.toSet.toList.sort.join("\n")
