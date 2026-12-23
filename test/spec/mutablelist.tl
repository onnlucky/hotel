test "addAll":
    res = List.mutable
    assert res.addAll([1,2,3,4]) == res
    assert res.size == 4
    assert res[1] == 1
    assert res[-1] == 4
    assert res.addAll(Set(5)).addAll(List.mutable(6)).size == 6

test "negative index":
    res = List.mutable(1,2,3,4)
    assert res[-1] == 4
    assert res[4] == 4
    res[-1] = "hello"
    assert res[4] == "hello"
    res.remove(-2)
    assert res[3] == "hello"
    res.remove(2)
    assert res[2] == "hello"

    res.insert(-1, "oeps")
    assert res[3] == "hello"
    res.insert(-1, "oeps")
    assert res[4] == "hello"

test "sparse":
    res = List.mutable(1,2,3,4)
    res[100] = "hello"
    assert res[4] == 4
    assert res[5] == null
    assert res[100] == "hello"
    assert res.size == 100

test "splice":
    res = List.mutable(1,2,3,4,5)
    # res[2:3] = ["hello","world"]
    res.splice(2,4,["hello","world"])
    print repr res.toList
    assert res[1] == 1
    assert res[2] == "hello"
    assert res[3] == "world"
    assert res[4] == 5

    res = List.mutable(1,2,3,4,5)
    # res[2:3] = ["hello"]
    res.splice(2,4,["hello"])
    assert res[1] == 1
    assert res[2] == "hello"
    assert res[3] == 5

test "reverseInPlace":
    res = List.mutable(1,2,3,4,5)
    res.reverseInPlace
    print res[1], res[2], res[3], res[4], res[5]
    assert res[1] == 5
    assert res[2] == 4
    assert res[3] == 3
    assert res[4] == 2
    assert res[5] == 1
    assert res[-1] == 1
    assert res[-2] == 2

test "reverseInPlace 2":
    res = List.mutable
    res.reverseInPlace
    assert isUndefined(res[1])

    res.add(1)
    res.reverseInPlace
    assert res[1] == 1
    assert isUndefined(res[2])

    res.add(2)
    res.reverseInPlace
    assert res[1] == 2
    assert res[2] == 1
    assert isUndefined(res[3])

    res.add(3)
    res.reverseInPlace
    assert res[1] == 3
    assert res[2] == 1
    assert res[3] == 2
    assert isUndefined(res[4])


test "get with a default":
    a = List.mutable
    a.add(1)
    assert a.get(1, 0) == 1
    assert a.get(2, 0) == 0
    assert isUndefined(a.get(2))

test "get with wrap=true":
    xs = List.mutable(10, 20, 30)
    assert xs.get(1, wrap=true) == 10
    assert xs.get(4, wrap=true) == 10
    assert xs.get(0, wrap=true) == 30
    assert xs.get(-1, wrap=true) == 20
    assert xs.get(-2, wrap=true) == 10
    assert xs.get(4, 99, wrap=false) == 99
    empty = List.mutable
    assert empty.get(1, 0, wrap=true) == 0
    assert isUndefined(empty.get(1, wrap=true))

test "add returns the list and the index of the last value":
    xs = List.mutable(1)
    assert xs.add(2).add(3).toList == [1, 2, 3]
    _, at = xs.add(4)
    assert at == 4
    _, at = xs.add(5, 6)
    assert at == 6
    assert xs.add() == xs
    assert xs.size == 6
