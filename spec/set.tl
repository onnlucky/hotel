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
    assert try(Set(Array.new), "mutable") == "mutable"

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
