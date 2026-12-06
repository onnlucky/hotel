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
