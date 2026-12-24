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
    assert fails(-> [1].any(undefined)) == "cannot pass undefined to 'any'"
    assert fails(-> "a".find(undefined)) == "cannot pass undefined to 'find'"
    assert fails(-> [1].join(undefined)) == "cannot pass undefined to 'join'"
    assert fails(-> "a".split(on=undefined)) == "cannot pass undefined to 'split'"

test "a long sort keeps to the limits of the task, and lets others run":
    xs = List.fill(60_000): i -> i * 7919 % 100_003
    t = Task.new(100)
    t.run(-> xs.sort)
    assert try(t.value, "stopped") == "stopped"
    var others = 0
    var done = false
    other = !(
        while not done:
            others += 1
            Task.yield
    )
    sorted = xs.sort
    done = true
    other.value
    assert others > 1
    assert sorted.size == 60_000
    assert(2.to(sorted.size).all(i -> sorted[i - 1] <= sorted[i]))
    # 1 and 1.0 can be in either order: the elements are sorted as a whole again
    mixed = List.fill(20_000): i ->
        { i % 2 == 0 }: i % 100
        {            }: (i % 100) * 1.0
    assert mixed.sort.map(x -> x.floor) == mixed.map(x -> x.floor).sort

test "a value that is much larger than what is in it":
    var x = [1]
    30.times: x = [x, x]
    [(-> toString(x)), (-> "$x"), (-> json.toString(x)), (-> x.flatten)].each: work ->
        t = Task.new(1000)
        t.run(work)
        assert try(t.value, "stopped") == "stopped"

test "large values are written as small ones are":
    part = {a=[1, "x", null], b=[|2|], c=[k=1.5]}
    xs = List.fill(30_000): i -> part
    assert toString(xs) == "[" + xs.map(x -> toString(x)).join(", ") + "]"
    assert json.toString(xs) == "[" + xs.map(x -> json.toString(x)).join(",") + "]"
    nested = List.fill(60_000): i -> [i, [[i]]]
    assert nested.flatten.size == 120_000
    assert nested.flatten[-2:] == [60_000, 60_000]
    m = Map.mutable
    1.to(100_001): i -> m[i] = i
    assert m.toList.size == 100_001
    assert m.toMap.toList[-1] == [100_001, 100_001]

test "flatten waits for a list that another task holds":
    x = [[1, 2].mutable, 3]
    t = !(x[1].each: e ->
        Task.yield
        x[1].add(8) if e == 2
        Task.yield
    )
    Task.yield
    assert x.flatten == [1, 2, 8, 3]
    t.value

test "counts and positions past 32 bits (a size in wasm has 32)":
    test "times":
        var n = 0
        (2 ** 32 + 3).times:
            n += 1
            break if n == 10
        assert n == 10
    test "to with a block":
        var n = 0
        1.to(2 ** 32 + 5): i ->
            n += 1
            break if n == 10
        assert n == 10
    test "to makes its list a bit at a time":
        assert try(Task.new(1000, -> 1.to(2 ** 32 + 1)).value.size, "stopped") == "stopped"
    test "List.fill":
        assert try(Task.new(1000, -> List.fill(2 ** 32 + 1, (i -> i))).value.size, "stopped") == "stopped"
    test "find from":
        assert [1, 2, 3].find(3, from=2 ** 32 + 1) == null
        assert [1, 2, 3].find(from=2 ** 32 + 1, (x -> true)) == null
        assert [1, 2, 3].find(3, from=-(2 ** 32)) == 3
