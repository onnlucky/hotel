test "basic compare":
    assert 1 < 2
    assert 1 <= 2
    assert 2 > 1
    assert 2 >= 1

    assert not 1 > 1
    assert not 1 < 1
    assert 1 <= 1
    assert 1 >= 1

    assert "atom" < "you wish"
    assert "foo" > "alan"

test "comparing unrelated values throws":
    # an answer would be wrong: `if x < 1` would quietly take the else branch
    assert try(null < 1, "threw") == "threw"
    assert try(null <= 1, "threw") == "threw"
    assert try(null > 1, "threw") == "threw"
    assert try(null >= 1, "threw") == "threw"

    assert try("hello" < 1, "threw") == "threw"
    assert try("hello" <= 1, "threw") == "threw"
    assert try("hello" > 1, "threw") == "threw"
    assert try("hello" >= 1, "threw") == "threw"

test "total ordering":
    assert compare(1, 2) == -1
    assert compare(2, 1) == 1
    assert compare(null, 1) == -1 # smaller
    assert compare(1, "foo") == -1 # smaller
    assert compare("foo", 1) == 1
    assert compare("foo", "fo"+"o") == 0

test "compare is one order for all values":
    class P(x)
    f = x -> x
    sorted = [null, false, true, -1, 0.5, 2, 2.5f, 3.5, 2 ** 70, "a", "b"]
    1.to(20): assert sorted.randomize.sort == sorted
    rows = sorted.map(x -> [x, 1])
    1.to(20): assert rows.randomize.sort == rows
    all = sorted + rows + sorted.map(x -> {x=x}) + sorted.map(x -> P(x)) + [Float("nan"), f, [||], [=]]
    all.each: a ->
        all.each: b ->
            assert compare(a, b) == -compare(b, a)
            all.each: c -> assert compare(a, c) <= 0 if compare(a, b) <= 0 and compare(b, c) <= 0

test "sort on mixed array":
    # NOTE the exact order is undefined, it depends on the kind pointers ... should perhaps fix that one day
    res = ["hello", 1, 2, 3, "world", {a=1},{b=1}].sort
    #print repr res
    assert res.find(1) + 1 == res.find(2)
    assert res.find(2) + 1 == res.find(3)
    assert res.find("hello") + 1 == res.find("world")

test "max":
    assert [1,2,3,4].max == 4
    assert ["hello","world","zzz"].max == "zzz"
    assert [].max(42) == 42
    assert not isDefined([].max)

test "max on mixed array":
    res = ["hello", 4, 1, 2, 3, "zzz", "world"].max
    assert res == "zzz"

test "min":
    assert [1,2,3,4].min == 1
    assert ["hello","world","zzz"].min == "hello"

test "min on mixed array":
    res = ["hello", 4, 1, 2, 3, "zzz", "world"].min
    assert res == 1

test "sum, mean and median":
    assert [1, 2, 3].sum == 6 and [].sum == 0
    assert [1, 2, 3, 4].mean == 2.5 and [5].mean == 5
    assert [1, 2, 3].median == 2
    assert [3, 1, 2].median == 2
    assert [1, 2, 3, 4].median == 2.5
    assert [4, 1, 3, 2].median == 2.5
    assert [7].median == 7 and [7, 9].median == 8
    assert [1, 1, 5, 100, 100].median == 5
    assert [|5, 1, 3|].median == 3
    assert List.mutable(10, 30, 20).median == 20
    assert isUndefined([].median) and [].median(0) == 0
    assert isUndefined([].mean) and [].mean(0) == 0

test "number constructor":
    assert Number(1) == 1
    assert Number("1") == 1
    assert Number("001") == 1
    assert Number("0_1") == 1
    assert Number("0x1") == 1
    assert Number("0b1") == 1
    assert Number("12345678901234567890") == 12345678901234567890

test "number from char returns number only for 0-9":
    assert Number('1') == 1
    assert Number("12345"[1]) == 1
    assert Number(' ') == null
    assert Number('a') == null

test "number from bad things return null":
    assert Number("") == null
    assert Number("a") == null
    assert Number('a') == null
    assert Number("1,2,3") == null
    assert Number([1]) == null

test "hashcodes for all primitives":
    h1 = true.hash
    h2 = false.hash
    h3 = 0.hash
    h4 = 1.hash
    h5 = [true,42].hash
    h6 = Object.hash({a=true,b=42})

    assert h1 != h2
    assert h1 != h3
    assert h1 != h4
    assert h1 != h5
    assert h1 != h6

    assert h2 != h3
    assert h2 != h4
    assert h2 != h5
    assert h2 != h6

    assert h3 != h4
    assert h3 != h5
    assert h3 != h6

    assert h4 != h5
    assert h4 != h6

    assert h5 != h6

test "isa of built-in values":
    assert 1 isa Number and 1 isa Int and 1.5 isa Decimal and 1.5f isa Float and 1.5 isa Number
    assert not (1.5 isa Int) and not ("a" isa Number) and not (null isa Number) and not (true isa Number)
    assert {x=1} isa Object and "a" isa String and [1] isa List and not ([1] isa Object)
    assert Regex("a") isa Regex and Buffer.new isa Buffer and (!1) isa Task and not (1 isa Task)
    class P(x)
    assert P(1) isa P and not (1 isa P) and not (P(1) isa String)
