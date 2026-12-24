# the methods that are natives do what they did as functions in hotel

mutable class NoText:
    toString = -> throw "no text"

test "Number of what is no text":
    assert Number(null) == null
    assert Number() == null
    assert Number([1]) == null
    assert Number(NoText()) == null
    assert Number({toString=(-> throw "x")}) == null
    assert Number({toString=(-> 5)}) == null
    assert Number({toString=(-> "12")}) == 12

test "continue goes on with the next element":
    in_time = body ->
        t = Task.new(10_000)
        t.run(body)
        t.value
    m = [a=1, b=null, c=3]
    skip = x ->
        continue if x == null
        x == 3
    assert in_time(-> m.find: k, v -> skip(v)) == "c"
    assert in_time(-> m.mutable.find: k, v -> skip(v)) == "c"
    assert in_time(-> [1, null, 3].find: x -> skip(x)) == 3
    assert in_time(-> [|1, null, 3|].find: x -> skip(x)) == 3
    sum = xs ->
        xs.reduce(0): a, x ->
            continue if x == 2
            a + x
    assert in_time(-> sum([1, 2, 3])) == 4

test "an undefined argument that a method does not have":
    assert "a, b".split(",", trim=undefined) == ["a", " b"]
    assert [1, 2].find(2, from=undefined) == 2
    assert [2, 1].min(other=undefined) == 1
    assert [1].isEmpty(undefined) == false
    assert "ab".replace("a", "b", other=undefined) == "bb"
    assert isUndefined([].reduce(initial=undefined, (a, b -> 3)))

test "an undefined argument that a method does have":
    fails = fn -> (catch: e -> return e.msg
                   fn()
                   null)
    assert fails(-> [1].map(undefined)) == "cannot pass undefined to 'map'"
    assert fails(-> [1].map(fn=undefined)) == "cannot pass undefined to 'map'"
    assert fails(-> [1].join(undefined)) == "cannot pass undefined to 'join'"
    assert fails(-> "a".split(on=undefined)) == "cannot pass undefined to 'split'"
