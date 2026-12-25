# WeakValueMap: keys are kept and compared by value, values are not kept
# WeakMap (below): keys are compared by identity and not kept, a value goes with its key

mutable class Doc(name):
    var next = null

test "values: an entry goes with its value":
    docs = WeakValueMap.new
    var doc = Doc("a")
    docs["a"] = doc
    assert docs["a"] == doc and docs.size == 1 and docs.has("a")
    doc = null
    assert isUndefined(docs["a"])
    assert docs.size == 0 and not docs.has("a")

test "values: while anything holds the value, it stays":
    docs = WeakValueMap.new
    var doc = Doc("a")
    xs = List.mutable(doc)
    docs["a"] = doc
    doc = null
    assert docs["a"].name == "a"
    xs.clear
    assert docs.size == 0

test "values: a value under several keys, in several maps":
    m = WeakValueMap.new
    n = WeakValueMap.new
    var doc = Doc("a")
    m[1] = doc; m[2] = doc; n[1] = doc
    m.del(1)
    assert m.size == 1 and n.size == 1
    doc = null
    assert m.size == 0 and n.size == 0

test "values: keys compare by value":
    m = WeakValueMap.new
    doc = Doc("a")
    m[[1, "x"]] = doc
    assert m[[1, "x"]] == doc

test "values: get, del, clear and toMap":
    m = WeakValueMap.new
    a = Doc("a"); b = Doc("b")
    m["b"] = b; m["a"] = a
    assert m.toMap.keys.toList == ["b", "a"]
    assert m.get("c", 1) == 1 and isUndefined(m.get("c"))
    x, y = m.del("a", "c")
    assert x == a and y == undefined and m.size == 1
    m["b"] = a
    assert m["b"] == a and m.size == 1
    assert m.clear.size == 0

test "values: immutable values count too, and are not changed in place":
    m = WeakValueMap.new
    var xs = [1, 2].mutable.toList
    m["xs"] = xs
    xs = xs.add(3)
    assert xs == [1, 2, 3]
    assert m.get("xs", [1, 2]) == [1, 2]

test "values: plain values cannot be held":
    m = WeakValueMap.new
    [1, 1.5, "a", true, null].each: v ->
        failed = (catch: e -> return e.msg.startsWith("a WeakValueMap cannot hold")
                  m["a"] = v
                  false)
        assert failed, repr(v)
    assert m.size == 0

test "values: values in a cycle go when the cycle collector finds them":
    m = WeakValueMap.new
    make = i ->
        d = Doc(i)
        d.next = d
        m[i] = d
        null
    # when it runs depends on what the specs before this left behind
    var made = 0
    while m.size == made and made < 1_000_000:
        make(made += 1)
        Task.yield
    assert m.size < made

test "values: undo puts entries back":
    m = WeakValueMap.new
    a = Doc("a"); b = Doc("b")
    m["a"] = a
    j = _journal_new()
    t = Task.new(journal=j)
    t.run: m["b"] = b; m.del("a")
    t.value
    assert m.has("b") and not m.has("a")
    _journal_undo(j)
    assert m["a"] == a and not m.has("b")

test "values: a cache that gives one object for a key":
    docs = WeakValueMap.new
    open = id -> docs.get(id, null) or (docs[id] = Doc(id))
    x = open("x")
    assert open("x") == x
    open("y")
    assert docs.size == 1

test "values: the version counts changes, also an entry that goes":
    m = WeakValueMap.new
    var doc = Doc("a")
    v0 = _mutable_version(m)
    m["a"] = doc
    v1 = _mutable_version(m)
    doc = null
    assert v0 < v1 and v1 < _mutable_version(m)

test "keys: data goes with its object":
    extra = WeakMap.new
    var doc = Doc("a")
    data = Doc("data")
    extra[doc] = data
    assert extra[doc] == data and extra.size == 1 and extra.has(doc)
    doc = null
    assert extra.size == 0

test "keys: the map keeps the data while the key is there":
    extra = WeakMap.new
    seen = WeakValueMap.new
    var doc = Doc("a")
    (-> d = Doc("data"); extra[doc] = d; seen[1] = d; null)()
    assert extra[doc].name == "data" and seen.size == 1
    doc = null
    assert seen.size == 0

test "keys: any value as data, and op-assign":
    counts = WeakMap.new
    doc = Doc("a")
    counts[doc] = 1
    counts[doc] += 1
    assert counts[doc] == 2
    counts[doc] = null
    assert counts[doc] == null and counts.has(doc)

test "keys: by identity":
    extra = WeakMap.new
    a = [1].mutable; b = [1].mutable
    extra[a] = "a"
    assert extra[a] == "a" and not extra.has(b) and isUndefined(extra[b])
    a.add(2)
    assert extra[a] == "a"

test "keys: what can be one":
    extra = WeakMap.new
    keys = [Doc("a"), [1].mutable, [|1|].mutable, [a=1].mutable, Bytes.mutable(1), Buffer.new, (x -> x), print, Doc, List, !1]
    keys.each: k -> extra[k] = "x"; assert extra[k] == "x", repr(k)
    class Point(x, y)
    [1, "a", true, null, [1], [a=1], [|1|], {x=1}, Bytes(1), Point(1, 2)].each: k ->
        failed = (catch: e -> return e.msg.startsWith("a WeakMap cannot have")
                  extra[k] = 1
                  false)
        assert failed, repr(k)
        assert not extra.has(k) and isUndefined(extra[k])
    assert extra.size == keys.size

test "keys: get, del, clear and toMap":
    extra = WeakMap.new
    a = Doc("a"); b = Doc("b")
    extra[b] = 1; extra[a] = 2
    assert extra.toMap.toList == [[b, 1], [a, 2]]
    assert extra.get(Doc("c"), 3) == 3
    x, y = extra.del(a, a)
    assert x == 2 and y == undefined and extra.size == 1
    assert extra.clear.size == 0

test "keys: data that holds its key goes when the cycle collector finds it":
    extra = WeakMap.new
    kept = Doc("kept")
    extra[kept] = [kept]
    make = i -> d = Doc(i); extra[d] = {owner=d}; null
    var made = 0
    while extra.size == made + 1 and made < 1_000_000:
        make(made += 1)
        Task.yield
    assert extra.size < made
    assert extra[kept][1] == kept

test "keys: undo puts entries back":
    extra = WeakMap.new
    a = Doc("a"); b = Doc("b")
    extra[a] = 1
    j = _journal_new()
    t = Task.new(journal=j)
    t.run: extra[b] = 2; extra[a] = 3; extra.del(a)
    t.value
    assert extra.has(b) and not extra.has(a)
    _journal_undo(j)
    assert extra[a] == 1 and not extra.has(b)
