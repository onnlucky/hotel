test "basics":
    assert [1,2,3,4,5].size == 5
    assert [1,2,3,4,5][1] == 1
    assert [1,2,3,4,5][5] == 5
    assert [1,2,3,4,5][-5] == 1
    assert [1,2,3,4,5][-1] == 5
    assert isUndefined([1,2,3,4,5][6])
    assert isUndefined([1,2,3,4,5][-6])
    assert [1,2,3,4,5].hash
    assert [1,2,3,4,5].hash == ([1,2] + [3,4,5]).hash
    assert [1,2,3,4,5] == [1,2,3,4,5]
    assert [1,2,3,4,5] == [1] + [2,3,4,5]

    assert [1,2,3].first == 1
    assert [1,2,3].last == 3

test "slice":
    assert [1,2,3,4,5][2:-2] == [2,3,4]
    assert [1,2,3,4,5][2:4] == [2,3,4]
    assert [1,2,3,4,5][1:-1] == [1,2,3,4,5]
    assert [1,2,3,4,5][1:0] == []
    assert [1,2,3,4,5][1:1] == [1]
    assert [1,2,3,4,5][1:2] == [1,2]
    assert [1,2,3,4,5][1:100] == [1,2,3,4,5]

test "invalid index":
    assert isUndefined([1][null])
    assert isUndefined([1]["hello"])
    assert isUndefined([1]["1"])
    assert isUndefined([1][0])
    assert isUndefined([1][2])
    assert isUndefined([1][-2])

test "change":
    assert [1,2].add(3) == [1,2,3]
    assert [2,3].prepend(1) == [1,2,3]
    assert [2,3].prepend(1) == [1,2,3]
    assert [1,9,3].set(2, 2) == [1,2,3]
    assert [1,9,3].set(4, 2) == [1,9,3,2]
    assert [1,9,3].set(5, 2) == [1,9,3,null,2]
    assert [1,9,3].set(6, 2) == [1,9,3,null,null,2]
    assert [1,2,3].remove(1) == [2,3]
    assert [1,2,3].remove(2) == [1,3]
    assert [1,2,3].remove(3) == [1,2]
    assert [1,2,3].remove(4) == [1,2,3]

test "remove without a position throws, so `xs.remove[1]` does not pass quietly":
    thrown = xs ->
        e = (catch: e -> return e
             xs.remove[1])
        toString(e)
    assert thrown([1, 2]).find("remove(at) needs a position")
    assert thrown(List.mutable(1, 2)).find("remove(at) needs a position")
    xs = List.mutable(1, 2)
    assert try(xs.remove, "none") == "none"
    assert xs.size == 2

test "comparing":
    assert [1,2,3] < [2,3,4]
    assert [1,2] < [2,3,4]
    assert [1,2] > [-1, 2,3,4]

test "iterate":
    [1,2,3,4,5].each: e, n -> assert e == n

test "iterate fn":
    [1,2,3,4,5].each(e, n -> assert e == n)

test "iterate external function":
    # a function is called like a block, with the position; a native only with the element
    var $called = false
    test = e, n ->
        $called = true
        assert e == n
    [1,2,3,4,5].each(test)
    assert $called
    assert ["1", "2"].map(Number) == [1, 2]

test "break":
    var $count = 0
    [1,2,3,4,5].each(e ->
        $count += e
        if e == 3: break
    )
    assert $count == 6

test "break and continue go past a catch, and are not a thrown text":
    seen = List.mutable
    [1, 2, 3].each: x ->
        catch: e -> seen.add(e)
        continue if x == 1
        break if x == 3
        seen.add(x)
    assert seen.toList == [2]
    thrown = [1, 2].map: x ->
        catch: e -> e
        throw "break" if x == 1
        throw "continue"
    assert thrown == ["break", "continue"]
    v = (catch: e -> return e
         [1].each: throw "break"
         "no error")
    assert v == "break"

test "continue":
    var $count = 0
    [1,2,3,4,5].each(e ->
        if e > 3: continue
        $count += e
    )
    assert $count == 6

test "reverse":
    assert [1,2,3,4,5].reverse == [5,4,3,2,1]

test "flatten":
    assert [[1,2],3,[4,5]].flatten == [1,2,3,4,5]

test "map":
    assert [1,2].map(n -> n * 3) == [3,6]

test "reduce":
    assert isUndefined([].reduce(tmp, e -> tmp + e))
    assert [].reduce(initial=0, (tmp, e -> tmp + e)) == 0
    assert [1].reduce(tmp, e -> tmp + e) == 1
    assert [1].reduce(initial=0, (tmp, e -> tmp + e)) == 1
    assert [1,2,3].reduce(tmp, e -> tmp + e) == 6
    assert [1,2,3].reduce(initial=6, (tmp, e -> tmp + e)) == 12
    res = [1,2,3].reduce: tmp, e -> tmp + e
    assert res == 6
    res = [1,2,3].reduce(initial=6): tmp, e -> tmp + e
    assert res == 12
    res = [1,2,3].reduce(6): tmp, e -> tmp + e
    assert res == 12
    res = [].reduce(6): tmp, e -> tmp + e
    assert res == 6
    res = [1,2].reduce(null): tmp, e -> [tmp, e]
    assert res == [[null, 1], 2]
    res = List.mutable(1,2,3).reduce(6): tmp, e -> tmp + e
    assert res == 12
    res = try(([1].reduce(6, initial=6): tmp, e -> tmp + e), "twice")
    assert res == "twice"

    assert isUndefined([].reduce(tmp, e -> 42))
    assert [1].reduce(tmp, e -> 42) == 1
    assert [1,2].reduce(tmp, e -> 42) == 42

    assert [].reduce(initial=42, (tmp, e -> tmp)) == 42
    assert [1].reduce(initial=42, (tmp, e -> tmp)) == 42
    assert [1,2,3].reduce(initial=42, (tmp, e -> tmp)) == 42


test "get with a default":
    assert [1, 2].get(2, 0) == 2
    assert [1, 2].get(3, 0) == 0
    assert isUndefined([1, 2].get(3))

test "get with wrap=true":
    xs = [10, 20, 30, 40, 50]
    assert xs.get(1, wrap=true) == 10
    assert xs.get(5, wrap=true) == 50
    assert xs.get(6, wrap=true) == 10
    assert xs.get(11, wrap=true) == 10
    assert xs.get(0, wrap=true) == 50
    assert xs.get(-1, wrap=true) == 40
    assert xs.get(-4, wrap=true) == 10
    assert xs.get(-5, wrap=true) == 50
    assert xs.get(6, wrap=false) == undefined
    assert xs.get(6, 99, wrap=false) == 99
    assert [42].get(0, wrap=true) == 42
    assert [42].get(99, wrap=true) == 42
    assert [].get(1, 0, wrap=true) == 0
    assert isUndefined([].get(1, wrap=true))

test "List() and List.mutable() take elements":
    assert List(1, 2) == [1, 2] and List() == []
    m = List.mutable(1, 2)
    assert m isa MutableList and m.add(3) and m.toList == [1, 2, 3]
    assert List.mutable.size == 0

test "mutable gives a MutableList copy":
    l = [1, 2]
    m = l.mutable
    m.add(3)
    assert l == [1, 2] and m.toList == [1, 2, 3]
    m2 = m.mutable
    m2.add(4)
    assert m.size == 3 and m2.size == 4

test "toSet":
    assert [3, 1, 3].toSet == Set(3, 1)
    assert [3, 1, 3].toSet.toList == [3, 1]
    assert List.mutable(2, 2).toSet == Set(2)
    # mutable values are elements by identity
    xs = List.mutable(1)
    assert [xs, xs, List.mutable(1)].toSet.size == 2

test "the old names are gone":
    env = _env.keys
    ["Array", "HashMap", "Bin", "isArray", "isHashMap", "isBin"].each: n -> assert not env.has(n), n
    msg = (catch: e -> return e.msg
        "Array.new".eval)
    assert msg.find("List.mutable"), msg
    assert try(MutableList.new, "gone") == "gone" and try(MutableMap.new, "gone") == "gone"

test "filter, sort, reverse, randomize and slice give a new List, also of a MutableList":
    l = [1, 2, 3]
    assert l.filter(x -> x > 1) == [2, 3] and l == [1, 2, 3]
    m = List.mutable(1, null, 2, 3)
    f = m.filter
    assert f == [1, 2, 3] and isList(f) and m.size == 4
    s = List.mutable(3, 1, 2)
    assert s.sort == [1, 2, 3] and isList(s.sort) and s.toList == [3, 1, 2]
    assert s.sort((a, b -> a > b)) == [3, 2, 1]
    assert s.reverse == [2, 1, 3] and isList(s.reverse) and s.toList == [3, 1, 2]
    assert s.randomize.sort == [1, 2, 3] and isList(s.randomize) and s.toList == [3, 1, 2]
    assert s[2:] == [1, 2] and isList(s[2:]) and isList(s.slice(1, 2))

test "the InPlace methods change a MutableList":
    m = List.mutable(1, null, 2, 3)
    assert m.filterInPlace == m and m.toList == [1, 2, 3]
    assert m.filterInPlace(x -> x > 1) == m and m.toList == [2, 3]
    m.filterInPlace: x, at -> at == 1
    assert m.toList == [2]
    s = List.mutable(3, 1, 2)
    assert s.sortInPlace == s and s.toList == [1, 2, 3]
    assert s.sortInPlace((a, b -> a > b)).toList == [3, 2, 1]
    assert s.reverseInPlace == s and s.toList == [1, 2, 3]
    assert s.randomizeInPlace == s and s.toList.sort == [1, 2, 3]
    assert try([1, 2].filterInPlace, "none") == "none"

test "has, first, last, addAll, prepend on both":
    assert [1, 2].has(2) and not [1, 2].has(3)
    m = List.mutable(1, 2)
    assert m.has(1) and m.contains(2) and m.first == 1 and m.last == 2
    assert [1].addAll(Set(2, 3)) == [1, 2, 3]
    assert m.prepend(0).toList == [0, 1, 2]

test "add, prepend, insert, addAll and cat take any number of values":
    # a null is a value
    assert [].add(1, 2, 3, null, 4) == [1, 2, 3, null, 4] and [1].add(null) == [1, null]
    assert [9].prepend(1, null, 2) == [1, null, 2, 9]
    assert [1].addAll([2, null], Set(3), List.mutable(4)) == [1, 2, null, 3, 4]
    assert [1].cat([2], List.mutable(3), []) == [1, 2, 3]
    # none changes nothing
    assert [1].add() == [1] and [1].prepend() == [1] and [1].addAll() == [1] and [1].cat() == [1]
    xs = [1]
    assert xs.add(2, 3) == [1, 2, 3] and xs == [1]
    # an undefined is no value
    assert try([1].add(2, [1][5]), "threw") == "threw"

test "the same on a MutableList, in place":
    m = List.mutable(9)
    assert m.add(1, null, 2) == m and m.toList == [9, 1, null, 2]
    _, at = m.add(3, 4)
    assert at == 6
    m = List.mutable(9)
    assert m.prepend(1, null, 2) == m and m.toList == [1, null, 2, 9]
    m = List.mutable(9)
    assert m.insert(1, 7, 8) == m and m.toList == [7, 8, 9]
    assert m.insert(-1, "a", "b") == m and m.toList == [7, 8, "a", "b", 9]
    assert List.mutable(1).insert(3, 5, 6).toList == [1, null, 5, 6]
    assert List.mutable(1).insert(2, 5).toList == [1, 5]
    m = List.mutable(1)
    assert m.addAll([2], Set(3), [4].mutable) == m and m.cat([5], [6].mutable) == m
    assert m.toList == [1, 2, 3, 4, 5, 6]
    m = List.mutable(1)
    assert m.add().prepend().insert(5).addAll().cat() == m and m.toList == [1]
    # to itself
    m = List.mutable(1, 2)
    assert m.addAll(m, m).toList == [1, 2, 1, 2, 1, 2]
    # all or nothing
    m = List.mutable(1)
    assert try(m.cat([2], 3), "threw") == "threw" and m.toList == [1]
    assert try(m.addAll([2], 3), "threw") == "threw" and m.toList == [1]

test "a list built by adding several at a time":
    var xs = []
    1.to(1000): i -> xs = xs.add(i, [i])
    assert xs.size == 2000 and xs[1999] == 1000 and xs[-1] == [1000]
    ys = xs.add(1, 2)
    assert xs.size == 2000 and ys.size == 2002

test "a journal undoes prepend and insert":
    m = List.mutable(1)
    j = _journal_new()
    Task.new(journal=j).run(-> m.prepend(5, 6).insert(2, 7, 8)).value
    assert m.toList == [5, 7, 8, 6, 1]
    _journal_undo(j)
    assert m.toList == [1]

test "any, all, count, isEmpty and indexOf":
    assert [1, 2, 3].any(x -> x > 2) and not [].any(x -> true)
    assert [1, 2, 3].all(x -> x > 0) and [].all(x -> false)
    assert [1, 2, 3, 4].count(x -> x % 2 == 0) == 2
    assert [null, 1, false].count == 1 and [null, 1].any and not [null, 1].all
    assert [].isEmpty and not [1].isEmpty
    assert [5, 6, 7, 6].indexOf(6) == 2 and [5].indexOf(9) == null
    assert [[1], [2]].indexOf([2]) == 2
    counted = [1, 2, 3].count: x, at -> at > 1
    assert counted == 2
    m = List.mutable(1, 2, 3)
    assert m.any(x -> x == 3) and m.all(x -> x < 4) and m.count(x -> x > 1) == 2
    assert m.indexOf(2) == 2 and not m.isEmpty and List.mutable.isEmpty

test "toString":
    assert [].toString == "[]"
    assert [1, "a", 'c', [2, 3], null, true].toString == "[1, \"a\", \"c\", [2, 3], null, true]"
    assert toString([1, 2]) == "[1, 2]"
    assert [[1, 2], [3]].join(" ") == "[1, 2] [3]"
    assert [1, null, "a", [2], 1.5f, 0.10].join(null) == "1nulla[2]1.50.10"
    assert [1, 2].join(3) == "132" and ["a", "b"].join([0]) == "a[0]b"
    assert [].join("-") == "" and ["a"].join("-") == "a" and List.mutable(1, 2).join("-") == "1-2"
    joined = -> args.join("+")
    assert joined(1, [2]) == "1+[2]" and Set([1], 2).join("-") == "[1]-2"
    assert [[|1|].mutable, [a=1].mutable, {x=1}].toString == "[[|1|], [a=1], {x=1}]"
    P = { x -> toString = -> "P($(this.x))" }
    Q = { a, b -> }
    assert [P(1), Q(2, "b")].toString == "[P(1), Q(a=2, b=\"b\")]"
    xs = [1, 2].mutable
    assert xs.toString == "[1, 2]"
    xs.add(xs)
    assert xs.toString == "[1, 2, <circular>]"

test "List.fill":
    assert List.fill(3, 0) == [0, 0, 0]
    assert List.fill(2, null) == [null, null]
    assert List.fill(0, 1) == []
    assert (List.fill(3): i -> i * i) == [1, 4, 9]
    assert List.fill(2, (i -> i + 1)) == [2, 3]
    assert isList(List.fill(2): 1)
    xs = List.fill(2): List.mutable
    xs[1].add(1)
    assert xs[1].toList == [1] and xs[2].isEmpty    # a block makes one for each
    assert try(List.fill(2, [1].mutable), "threw") == "threw"
    assert try(List.fill(2, Map.mutable), "threw") == "threw"
    assert try(List.fill(-1, 0), "threw") == "threw"
    assert try(List.fill("a", 0), "threw") == "threw"
    assert try(List.fill(2), "threw") == "threw"
    assert try((List.fill(2, 0): 1), "threw") == "threw"

test "sum of strings and bytes":
    assert ["a", "b"].sum == "ab"
    assert [Bytes(1), Bytes(2)].sum == Bytes(1, 2)
    assert [1, 2.5].sum == 3.5 and [].sum == 0

test "sort and sortInPlace are stable for plain and custom comparators":
    # custom comparator: equal keys must preserve original relative order
    xs = List.fill(40): i -> [i % 5, i]
    byKey = a, b -> a[1] < b[1]
    sorted = xs.sort(byKey)
    assert sorted.size == 40
    assert sorted.map(e -> e[1]) == xs.map(e -> e[1]).sort
    0.to(4): k ->
        group = sorted.filter(e -> e[1] == k).map(e -> e[2])
        assert group == group.sort, "unstable List.sort for key $k: $group"

    ms = xs.mutable
    ms.sortInPlace(byKey)
    assert ms.toList == sorted, "unstable MutableList.sortInPlace"

    # Map.sort with custom comparator is also stable
    m = Map.mutable
    1.to(20): i -> m["k$(i < 10 and "0" or "")$i"] = i % 4
    msorted = m.toMap.sort(a, b -> a[2] < b[2]).toList
    0.to(3): k ->
        keys = msorted.filter(e -> e[2] == k).map(e -> e[1])
        assert keys == keys.sort, "unstable Map.sort for value $k: $keys"

    # plain sort preserves order of equal-but-distinguishable values (1 vs 1.0 vs 1f)
    tag = x ->
        { isFloat(x)   }: "f"
        { isDecimal(x) }: "d"
        {              }: "i"
    mixed = [2, 1.0, 2f, 1, 1f, 2.0, 1.0, 1]
    assert mixed.sort.map(tag) == ["d", "i", "f", "d", "i", "i", "f", "d"]

test "sort with custom comparator avoids O(N^2) on sorted, reverse-sorted, and all-equal lists":
    countSort = xs ->
        var comps = 0
        out = xs.sort: a, b ->
            comps += 1
            a < b
        return out, comps
    n = 3000
    asc = 1.to(n)
    desc = asc.reverse
    same = List.fill(n, 7)
    s1, c1 = countSort(asc)
    s2, c2 = countSort(desc)
    s3, c3 = countSort(same)
    assert s1 == asc and s2 == asc and s3 == same
    assert c1 < 100_000, "sorted input took $c1 comparisons (quadratic)"
    assert c2 < 100_000, "reverse-sorted input took $c2 comparisons (quadratic)"
    assert c3 < 100_000, "all-equal input took $c3 comparisons (quadratic)"

test "sort handles edge cases, sloppy comparators, and journal undo":
    assert [].sort == [] and [1].sort == [1] and [2, 1].sort == [1, 2]
    assert [].sort((a, b -> a < b)) == [] and [1].sort((a, b -> a < b)) == [1]
    # non-strict <= comparator must still terminate and sort without error
    xs = [3, 1, 2, 1, 3, 2]
    assert xs.sort(a, b -> a <= b) == [1, 1, 2, 2, 3, 3]
    # journal undo of sortInPlace restores original order
    m = List.mutable(3, 1, 2)
    j = _journal_new()
    Task.new(journal=j).run(-> m.sortInPlace).value
    assert m.toList == [1, 2, 3]
    _journal_undo(j)
    assert m.toList == [3, 1, 2]

test "sparse List.set, MutableList.set, and MutableList.insert reject huge indices":
    assert try([1].set(10_000_000_000, 1), "err") == "err"
    m = List.mutable(1)
    assert try(m.set(10_000_000_000, 1), "err") == "err" and m.size == 1
    assert try(m.insert(10_000_000_000, 1), "err") == "err" and m.size == 1

test "remove past the end":
    catch: e -> return assert e.msg == "cannot remove element 9: the list has 1"
    [1].mutable.remove(9)
    assert false, "should have thrown"
