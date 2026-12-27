test "basic":
    ref = Set(1,2,3,4,5,"hello","world")
    assert ref(1)
    assert ref.size == 7
    assert not ref(6)
    assert ref.has(1)
    assert ref("world")
    assert ref.has("world")
    assert not ref("foo")
    assert not ref.has("foo")

test "get":
    ref = Set(1,2,3,4,5,"hello","world")
    assert ref(ref[1])
    assert ref(ref[6])
    assert ref[1] == 1 or ref[1] == "hello" or ref[1] == 5 or ref[1] == "world"

test "iterate":
    ref = Set(1,2,3,4,5,"hello","world")
    ref.each: e, n ->
        assert n >= 1 and n <= 7
        assert ref(e)
        assert ref.has(e)

test "slice":
    ref = Set(1,2,3,4,5,"hello","world")
    assert ref[1:2].size == 2
    assert ref[5:5].size == 1
    assert ref[5:5](ref[5])

test "find":
    ref = Set(1,2,3,4,5,"hello","world")
    at = ref.find("hello")
    assert at == ref("hello")
    assert at == 1 or at == 2 or at == 6 or at == 7


test "IdentitySet has and del":
    ids = IdentitySet.new
    o = {x=1}
    assert ids.add(o) == true and ids.add(o) == false
    assert ids.has(o) and not ids.has({x=1}) and not ids.has(1)
    assert ids.del(o) == true and ids.del(o) == false
    assert ids.size == 0

test "elements are compared by value":
    s = Set(1, [1, 2], "a", [a=1])
    assert s.has(1.0) and s.has([1, 2]) and s.has("a") and s.has([a=1])
    assert not s.has(2) and not s.has([2, 1])
    assert Set(1, 1, 1.0).size == 1

test "mutable elements are compared by identity":
    a = List.mutable(1, 2)
    b = List.mutable(1, 2)
    m = Map.mutable(x=1)
    s = Set(a, b, a, m, Map.mutable(x=1))
    assert s.size == 4 and s.has(a) and s.has(b) and s.has(m)
    assert not s.has([1, 2]) and not s.has(List.mutable(1, 2))
    a.add(3)
    assert s.has(a) # changing it does not change where it is
    ms = Set.mutable(a, a, b)
    assert ms.size == 2 and ms.has(b)
    ms.del(a)
    assert ms.toList == [b]
    assert Set(Set.mutable(1), Set.mutable(1)).size == 2
    # a value holding a mutable one is still a value, holding that one by identity
    assert Set([a, 1], [a, 1]).size == 1 and Set([a], [b]).size == 2

test "elements keep the order they were added in":
    s = Set(3, 1, 2, 1)
    assert s.toList == [3, 1, 2]
    assert s[1] == 3 and s[-1] == 2
    assert s.add(0, 1).toList == [3, 1, 2, 0]
    assert s.del(1).toList == [3, 2]

test "union, intersect, difference":
    assert Set(1, 2).union(Set(2, 3)).toList == [1, 2, 3]
    assert Set(1, 2, 3).intersect([3, 1]).toList == [1, 3]
    assert Set(1, 2, 3).difference(Set(2)).toList == [1, 3]

test "equal sets are equal in any order":
    assert Set(1, 2) == Set(2, 1)
    assert Set(1, 2).hash == Set(2, 1).hash
    assert Set(1) != Set(2)
    assert Set() == Set()

test "a large set":
    s = Set(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20)
    assert s.size == 20 and s.has(17) and not s.has(21) and s.find(20) == 20
    assert s.del(5).size == 19 and not s.del(5).has(5) and s.del(5).has(6)

test "repr is the literal":
    assert repr(Set(1, "a")) == "[|1,\"a\"|]"
    assert repr(Set()) == "[||]"

test "a MutableSet":
    s = Set.mutable(3, 1)
    assert s.add(2, 1) == s
    assert s.toList == [3, 1, 2] and s.size == 3
    assert s.has(1.0) and not s.has(4)
    s.del(1)
    assert s.toList == [3, 2] and s[2] == 2 and s.find(2) == 2
    s.addAll([1, [1, 2]]).addAll(Set(5))
    assert s.has([1, 2]) and s.size == 5
    assert s.toSet == Set(3, 2, 1, [1, 2], 5)
    assert s.clear.size == 0
    xs = List.mutable
    assert s.add(xs).add(xs).size == 1

test "a MutableSet grows and deletes":
    s = Set.mutable
    1.to(1000): n -> s.add(n)
    1.to(1000): n -> if n % 2 == 0: s.del(n)
    assert s.size == 500 and s.has(999) and not s.has(998)
    assert s[1] == 1 and s[2] == 3 and s[-1] == 999
    1.to(1000): n -> s.add(n)
    assert s.size == 1000 and s[-1] == 1000

test "mutable gives a copy":
    s = Set(1, 2)
    m = s.mutable
    m.add(3)
    assert s == Set(1, 2) and m.toSet == Set(1, 2, 3)
    m2 = m.mutable
    m2.add(4)
    assert m.size == 3 and m2.size == 4
    assert m isa MutableSet and not (m isa Set)

test "union, intersect, difference of a MutableSet give a new Set":
    m = Set.mutable(1, 2, 3)
    assert m.union([4, 1]) == [|1, 2, 3, 4|] and isSet(m.union([4]))
    assert m.intersect(Set(3, 1, 4)) == [|1, 3|] and isSet(m.intersect([1]))
    assert m.difference([3]) == [|1, 2|] and isSet(m.difference([1]))
    assert m.toList == [1, 2, 3]
    assert m[2:] == [|2, 3|] and isSet(m[2:])

test "unionInPlace, intersectInPlace, differenceInPlace change a MutableSet":
    m = Set.mutable(1, 2, 3)
    assert m.unionInPlace([4, 1]) == m and m.toList == [1, 2, 3, 4]
    assert m.intersectInPlace(Set(3, 1, 4)) == m and m.toList == [1, 3, 4]
    assert m.differenceInPlace([3]) == m and m.toList == [1, 4]
    assert m.differenceInPlace(Set.mutable(1)).toList == [4]
    assert m.intersectInPlace(m).toList == [4] and m.differenceInPlace(m).isEmpty
    assert try([|1|].unionInPlace([2]), "none") == "none"

test "set operators give a new Set":
    m = Set.mutable(1, 2)
    u = m | [|3|]
    assert isSet(u) and u.toList == [1, 2, 3] and m.toList == [1, 2]
    assert isSet(m & [|1|]) and isSet(m - [|1|])
    var v = Set.mutable(1, 2)
    w = v
    v -= [|1|]
    assert v.toList == [2] and w.toList == [1, 2]

test "a Set filters, sorts, sums like a list":
    s = Set(3, 1, 2)
    assert s.filter(x -> x > 1) == Set(3, 2)
    assert s.sort == [1, 2, 3] and s.sort((a, b -> a > b)) == [3, 2, 1]
    assert s.sum == 6 and s.min == 1 and s.max == 3 and s.join(",") == "3,1,2"
    assert s.first == 3 and s.last == 2
    assert s.reduce((a, x -> a + x), initial=0) == 6
    assert s.addAll([4, 1]) == Set(3, 1, 2, 4)
    m = Set.mutable(3, 1, 2)
    assert m.sum == 6 and m.first == 3
    assert m.sort == [1, 2, 3] and m.sort((a, b -> a > b)) == [3, 2, 1]
    assert m.filter(x -> x > 1) == [|3, 2|] and isSet(m.filter(x -> x > 1))
    assert m.toList == [3, 1, 2]
    assert m.sortInPlace == m and m.toList == [1, 2, 3]
    assert m.sortInPlace((a, b -> a > b)).toList == [3, 2, 1]
    assert m.filterInPlace(x -> x > 1) == m and m.toList == [3, 2]
    m.filterInPlace: x, at -> at == 2
    assert m.toList == [2]

test "a Set is an instance of Set":
    assert [|1|] isa Set and not ([|1|] isa List) and not ([1] isa Set)
    assert [|1|].class == Set and Set.mutable(1).union([2]) isa Set
    assert Set.mutable(1) isa MutableSet and not (Set.mutable(1) isa Set)
    assert _type_name([|1|]) == "Set" and _names_of([|1|])["filter"] == "method"
    assert [|2, 3|](3) == 2 and [|2, 3|](4) == null
    # a field holding a Set gives the Set, it does not call it
    assert {v=[|1|]}.v == [|1|]

test "literal":
    assert [|1, 2, 3|] == Set(1, 2, 3)
    assert [|1, 2, 2, 1|].size == 2
    assert [|3, 1, 2|].toList == [3, 1, 2]
    assert [||].size == 0
    assert [||] == Set()
    a = 5
    assert [|a, a + 1|] == Set(5, 6)
    assert [|a | 2|] == Set(7)
    assert [|[|1|], [1, 2]|].has([1, 2])
    assert [|[|1|], [1, 2]|].has(Set(1))
    s = [|1,
          2|]
    assert s.size == 2
    assert repr([|1, "a"|]) == "[|1,\"a\"|]"
    assert repr([||]) == "[||]"
    assert [|1, 2|].mutable.add(3).toSet == [|1, 2, 3|]
    assert [|[1].mutable, [1].mutable|].size == 2
    assert [1 | 2] == [3]

test "operators":
    a = [|1, 2, 3|]
    b = [|2, 3, 4|]
    assert a | b == [|1, 2, 3, 4|]
    assert a & b == [|2, 3|]
    assert a - b == [|1|]
    assert [2, 3, 4, 1] == (b | a).toList
    assert a | [||] == a
    both = a.mutable | b
    assert isSet(both) and both == [|1, 2, 3, 4|]
    assert [|2, 3|] == (a.mutable & b).toSet
    assert [|1|] == (a.mutable - b.mutable).toSet
    assert a | b.mutable == [|1, 2, 3, 4|]
    assert try(a | [4], "refused") == "refused"
    assert 1 | 2 == 3 and 6 & 3 == 2 and 5 - 2 == 3

test "union, intersect and difference take a MutableSet":
    assert [|1|].union(Set.mutable(2)) == [|1, 2|]
    assert [|1, 2|].intersect(Set.mutable(2)) == [|2|]
    assert [|1, 2|].difference(List.mutable(2)) == [|1|]

test "subsetOf and disjoint":
    assert [|1, 2|].subsetOf([|1, 2, 3|])
    assert [|1, 2|].subsetOf([1, 2])
    assert not [|1, 4|].subsetOf([|1, 2, 3|])
    assert [||].subsetOf([||])
    assert [|1, 2|].disjoint([|3|])
    assert not [|1, 2|].disjoint(Set.mutable(2))
    assert Set.mutable(1).subsetOf([|1|]) and Set.mutable(1).disjoint([2])

test "any, all, count, isEmpty and indexOf":
    s = [|1, 2, 3|]
    assert s.any(x -> x > 2) and not s.any(x -> x > 3)
    assert s.all(x -> x > 0) and not s.all(x -> x > 1)
    assert s.count(x -> x > 1) == 2
    assert [||].isEmpty and not s.isEmpty and Set.mutable.isEmpty
    assert s.indexOf(2) == 2 and s.indexOf(9) == null
    assert s.mutable.indexOf(3) == 3 and s.mutable.count(x -> x < 3) == 2

test "slice of a MutableSet gives a Set":
    m = Set.mutable(1, 2, 3, 4)
    assert isSet(m.slice(2, 3))
    assert m.slice(2, 3).toSet == [|2, 3|]
    assert m.slice(-2).toSet == [|3, 4|]
    assert m.slice(5).isEmpty
    m.del(2)
    assert m.slice(1, 2).toSet == [|1, 3|]

test "toString":
    assert [||].toString == "[||]"
    assert [|1, "a", [2]|].toString == "[|1, \"a\", [2]|]"
    assert [|2, 1|].mutable.toString == "[|2, 1|]"
    assert toString([|1|]) == "[|1|]"

test "addAll, union, intersect and difference take any number of others":
    s = Set(1, 2, 3)
    assert s.addAll([4], Set(1, 5)) == Set(1, 2, 3, 4, 5) and s.union([4], [2, 5].mutable) == Set(1, 2, 3, 4, 5)
    assert s.intersect([1, 2], Set(2, 3)) == Set(2) and s.difference([1], Set.mutable(2)) == Set(3)
    assert s.union() == s and s.intersect() == s and s.difference() == s and s.addAll() == s
    m = s.mutable
    assert m.union([4], [5]) == Set(1, 2, 3, 4, 5) and m.intersect([1, 2], [2, 3]) == Set(2)
    assert m.difference([1], [2]) == Set(3) and m.size == 3
    assert m.unionInPlace([4], [5]) == m and m.toList == [1, 2, 3, 4, 5]
    assert m.differenceInPlace([1], [5]) == m and m.toList == [2, 3, 4]
    assert m.intersectInPlace([2, 3], [3, 4]) == m and m.toList == [3]
    assert m.addAll([1], Set(2)) == m and m.toList == [3, 1, 2]
    # all or nothing
    assert try(m.addAll([7], 8), "threw") == "threw" and m.toList == [3, 1, 2]
    assert try(s.union([4], 5), "threw") == "threw"

test "find with a function, and indexOf":
    [[|5, 6, 7|], [|5, 6, 7|].mutable].each: s ->
        at, x = s.find(x -> x > 5)
        assert at == 2 and x == 6
        at2, x2 = s.find(7)
        assert at2 == 3 and x2 == 7
        assert s.find(9) == null and s.find(x -> x > 9) == null
        assert s.indexOf(7) == 3 and s.indexOf(9) == null

test "MutableSet order, indexing, slicing, find, and journal undo after mixed deletes":
    s = Set.mutable
    1.to(100): i -> s.add(i)
    # delete front, middle, and back elements
    [1, 2, 3, 50, 51, 99, 100].each: k -> s.del(k)
    assert s.size == 93
    assert s[1] == 4 and s[-1] == 98
    assert s.find(4) == 1 and s.find(98) == 93 and s.indexOf(52) == 47
    assert s.slice(1, 3).toList == [4, 5, 6]
    assert s.slice(-2).toList == [97, 98]
    # re-adding a deleted element appends at the end
    s.add(1)
    assert s[-1] == 1 and s.find(1) == 94
    # journal undo restores order and elements
    j = _journal_new()
    Task.new(journal=j).run(-> s.del(4, 10, 1); s.add(200)).value
    assert s[1] == 5 and s[-1] == 200 and not s.has(4)
    _journal_undo(j)
    assert s.size == 94 and s[1] == 4 and s[-1] == 1 and not s.has(200)
