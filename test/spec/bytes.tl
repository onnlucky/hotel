errorOf = &f ->
    catch: e -> return "$e"
    f()
    null

# ---- Bytes ----

test "construction":
    assert Bytes(1,2,3,4).size == 4
    assert Bytes(1,2,3,4)[1] == 1
    assert Bytes(1,2,3,4)[4] == 4
    assert Bytes(1,2,3,4)[-1] == 4
    assert Bytes(1,2,3,4)[-4] == 1
    assert Bytes().size == 0 and Bytes(null).size == 0
    assert Bytes(0, 255).toList == [0, 255]
    assert Bytes(2.0)[1] == 2                                 # a whole number is fine

test "out of bounds is undefined":
    assert not isDefined(Bytes(1,2,3,4)[5])
    assert not isDefined(Bytes(1,2,3,4)[-5])
    assert not isDefined(Bytes(1,2,3,4)[100])
    assert not isDefined(Bytes(1,2,3,4)[-100])
    assert not isDefined(Bytes(1,2,3,4)[0])
    assert Bytes(1).get(2, "none") == "none"

test "a byte is a whole number from 0 to 255":
    assert errorOf(Bytes(256)).find("from 0 to 255, not 256")
    assert errorOf(Bytes(-1)).find("from 0 to 255, not -1")
    assert errorOf(Bytes(1.5)).find("from 0 to 255, not 1.5")
    assert errorOf(Bytes([1, [2, 300]])).find("not 300")
    assert errorOf(Bytes(true)).find("expected bytes")
    assert errorOf(Bytes({x=1})).find("expected bytes")
    assert Bytes(255 & 0xFF, 256 & 0xFF) == Bytes(255, 0)    # mask to keep the low 8 bits

test "from string, bytes, buffer and lists":
    assert Bytes("hello world")[6] == 32
    assert Bytes("hello", " ", "world")[6] == 32
    assert Bytes(Bytes("hello"), Bytes(" "), Bytes("world")) == Bytes("hello world")
    assert Bytes(Buffer.new("hello"), Buffer.new(" "), Buffer.new("world")) == Bytes("hello world")
    assert Bytes("hello", 32, Buffer.new("world")) == Bytes("hello world")
    assert Bytes([104, [105]], [], "!") == Bytes("hi!")
    assert Bytes("€") == Bytes(0xE2, 0x82, 0xAC)              # text as utf8
    assert Bytes(Bytes.mutable(1, 2)) == Bytes(1, 2)

test "the bytes of a string, and a string of bytes":
    assert "€".bytes == Bytes(0xE2, 0x82, 0xAC)
    assert "".bytes == Bytes()
    assert "h€😀".bytes.size == "h€😀".byteSize
    assert String("h€😀".bytes) == "h€😀"
    assert String(Bytes(104, 105), Bytes.mutable(33)) == "hi!"
    assert String(Bytes(0xFF)) == "\u{FFFD}"                  # invalid utf8 is U+FFFD
    assert Buffer.new("abc").read == "abc".bytes

test "bytes compare by value, never equal to text":
    assert Bytes(1, 2) == Bytes(1, 2) and Bytes(1, 2) != Bytes(2, 1)
    assert Bytes("a") != "a" and "a" != Bytes("a")
    assert Bytes(1) != 1 and Bytes() != ""
    assert Set(Bytes(1, 2), Bytes([1, 2]), Bytes(3)).size == 2
    m = Map.mutable(default=0)
    m[Bytes("k")] += 1
    m[Bytes("k")] += 1
    assert m[Bytes("k")] == 2
    assert Bytes(1, 2) < Bytes(1, 3) and Bytes(1) < Bytes(1, 0) and Bytes() < Bytes(0)
    assert [Bytes(2), Bytes(1, 5), Bytes(1)].sort == [Bytes(1), Bytes(1, 5), Bytes(2)]

test "bytes cannot change":
    b = Bytes(1, 2)
    assert errorOf(b[1] = 5).find("a Bytes cannot change; make it with .mutable or Bytes.mutable()")
    assert b == Bytes(1, 2)

test "slice, +, reverse":
    assert Bytes("hello")[2:-2] == Bytes("hello"[2:-2])
    assert Bytes("hello")[2:] == Bytes("ello") and Bytes("hello")[:1] == Bytes("h")
    assert Bytes(1) + Bytes(2, 3) == Bytes(1, 2, 3)
    assert Bytes(1) + Bytes() == Bytes(1) and null + Bytes(1) == Bytes(1)
    assert Bytes(1, 2, 3).reverse == Bytes(3, 2, 1)

test "+ with bytes on either side gives bytes":
    b = Bytes(0x48, 0xFF)
    assert b + "é" == Bytes(0x48, 0xFF, 0xC3, 0xA9) and "é" + b == Bytes(0xC3, 0xA9, 0x48, 0xFF)
    assert b + 65 == Bytes(0x48, 0xFF, 65) and 65 + b == Bytes(65, 0x48, 0xFF)
    assert b + [1, ["a"]] == Bytes(0x48, 0xFF, 1, 97) and [1, 2].mutable + b == Bytes(1, 2, 0x48, 0xFF)
    m = Bytes.mutable(1)
    assert isBytes(m + "a") and m + "a" == Bytes(1, 97) and "a" + m == Bytes(97, 1)
    assert m.size == 1
    var s = "a"
    s += Bytes(1)
    assert s == Bytes(97, 1)
    # it is Bytes(a, b): a null adds nothing, a Buffer is read
    assert b + null == b and null + b == b and b + [null, 1, null] == b + 1
    assert isBytes(Bytes.mutable(1) + null)
    buf = Buffer.new("xy")
    assert Bytes(1) + buf == Bytes(1, "xy") and buf.size == 0
    assert buf + Bytes(1) == Bytes(1)
    # text stays text
    assert "a$b" == "aBytes(0x48, 0xFF)"

test "+ with bytes and what has no bytes":
    b = Bytes(1)
    assert errorOf(b + 256).find("from 0 to 255, not 256") and errorOf(1.5 + b).find("not 1.5")
    assert errorOf(b + {x=1}).find("expected bytes") and errorOf(b + true).find("expected bytes")
    assert isUndefined(b + [1][5]) and isUndefined([1][5] + b)
    assert isUndefined(Bytes.mutable(1) + [1][5])

test "lists in lists, and a list that contains itself":
    inner = List.mutable(1, 2)
    assert Bytes([inner, [inner, "a"]], inner) == Bytes(1, 2, 1, 2, 97, 1, 2)     # twice is no cycle
    assert Bytes.mutable(inner).toBytes == Bytes(1, 2)
    loop = List.mutable(1)
    loop.add([2, loop])
    assert errorOf(Bytes(loop)).find("contains itself")
    assert errorOf(Bytes(1) + loop).find("contains itself")
    assert errorOf(Bytes.mutable(1).add(loop)).find("contains itself")
    assert errorOf(Buffer.new(loop)).find("contains itself")
    a = List.mutable(1); b = List.mutable(a); a.add(b)
    assert errorOf(Bytes(b)).find("contains itself")
    # deep nesting does not run out of stack
    var deep = [7]
    100_000.times: deep = [deep]
    assert Bytes(deep) == Bytes(7)

test "a null adds no bytes, wherever bytes are taken":
    some = [1, 2, 3].map(x -> if x != 2: x)
    assert some == [1, null, 3]
    b = Bytes(1, 3)
    assert Bytes(null, 1, null, 3) == b and Bytes(some) == b and some.toBytes == b
    assert Bytes.mutable(some).toBytes == b and Bytes.mutable().add(null, some).toBytes == b
    assert Bytes.mutable(3).insert(1, null, 1).toBytes == b
    assert Buffer.new(null, some).read == b
    buf = Buffer.new
    assert buf.write(null, some) == 2 and buf.read == b
    assert Bytes() + some == b
    assert crypto.sha256(some) == crypto.sha256(b)

test "toBytes":
    assert "€".toBytes == Bytes(0xE2, 0x82, 0xAC) and "€".toBytes == "€".bytes
    assert [104, ["i"]].toBytes == Bytes("hi") and [].toBytes == Bytes()
    assert List.mutable(1, 2).toBytes == Bytes(1, 2)
    assert errorOf([300].toBytes).find("not 300")

test "find, startsWith, endsWith":
    b = Bytes("GET / HTTP/1.1\r\nHost: x\r\n")
    assert b.find("\r\n") == 15 and b.find("\r\n", from=16) == 24
    assert b.find(Bytes(13, 10)) == 15 and b.find(32) == 4
    assert b.find("nope") == null
    assert b.startsWith("GET ") and b.endsWith(Bytes(13, 10)) and not b.startsWith("POST")
    assert b.startsWith(71) and not b.endsWith(71)

test "find gives the first place, wherever it is":
    # around 64, as the search looks at so many bytes at a time
    [1, 2, 63, 64, 65, 66, 128, 129, 200].each: at ->
        b = Bytes(List.fill(at - 1, 7), "ab", List.fill(70, 7), "ab")
        [b, b.mutable].each: b ->
            assert b.find("ab") == at and b.find("a") == at and b.find(98) == at + 1
            assert b.find("ab", from=at) == at and b.find("ab", from=at + 1) == at + 72
            assert b.find("ab", from=at + 73) == null and b.find("abc") == null
    # one that starts right before the match, and one cut short by the end
    assert Bytes("aaab").find("aab") == 2 and Bytes("xaa").find("aab") == null
    b = Bytes("abc")
    assert b.find("") == 1 and b.find("", from=3) == 3 and b.find("", from=4) == 4 and b.find("", from=9) == 4
    assert b.find("c", from=-1) == 3 and b.find("a", from=-1) == null
    assert b.find("abcd") == null and Bytes().find("a") == null and Bytes().find("") == 1
    m = Bytes.mutable("abab")
    assert m.find(m) == 1 and m.startsWith(m) and m.endsWith(m)

test "find, startsWith and endsWith do not take longer the more bytes there are":
    size = 2_000_000
    large = Bytes("a", "b".times(size), "c")
    small = Bytes("abc")
    took = b, fn ->
        start = time()
        2000.times: fn(b)
        time() - start
    calls = [
        "find"=(b -> b.find("b")),
        "find from the end"=(b -> b.find("c", from=b.size)),
        "startsWith"=(b -> b.startsWith("ab")),
        "endsWith"=(b -> b.endsWith("bc"))
    ]
    # copying them takes over 100 times as long; the computer may be busy
    slower = b, fn -> [1, 2, 3, 4, 5].all(_ -> took(b, fn) > 10 * took(small, fn))
    [large, large.mutable].each: b ->
        slow = calls.filter(_, fn -> slower(b, fn))
        assert slow.keys.toList == []

test "the list methods give numbers":
    b = Bytes(1, 2, 3)
    assert b.map(x -> x * 2) == [2, 4, 6]
    assert b.toList == [1, 2, 3]
    assert b.reduce(initial=0, (a, x -> a + x)) == 6
    assert b.any(x -> x > 2) and b.all(x -> x > 0) and b.count(x -> x > 1) == 2
    assert b.indexOf(2) == 2 and Bytes().isEmpty and not b.isEmpty
    var $sum = 0
    b.each: x -> $sum += x
    assert $sum == 6
    assert Bytes(1, 255).toHex == "01ff"

test "bytes are written as code":
    assert toString(Bytes(1, 2, 255)) == "Bytes(0x01, 0x02, 0xFF)"
    assert toString(Bytes("hello\n")) == "Bytes(\"hello\\n\")"
    assert toString(Bytes(0, "GET / HTTP", 0xFF)) == "Bytes(0x00, \"GET / HTTP\", 0xFF)"
    assert toString(Bytes()) == "Bytes()"
    assert "$(Bytes(1))" == "Bytes(0x01)" and toString([Bytes("ab")]) == "[Bytes(\"ab\")]"
    [Bytes(), Bytes(0, 1), Bytes("a\"\\\$b\t"), Bytes(0, "text", 255, "x")].each: b ->
        assert toString(b).eval == b

# ---- MutableBytes ----

test "mutable bytes":
    m = Bytes(1, 2).mutable
    assert isMutableBytes(m) and not isBytes(m) and _type_name(m) == "MutableBytes"
    assert m.size == 2 and m[1] == 1 and m[-1] == 2 and isUndefined(m[3])
    m[1] = 9
    assert m.toBytes == Bytes(9, 2)
    m.add(3, "ab", [4])
    assert m.toBytes == Bytes(9, 2, 3, "ab", 4)
    assert Bytes.mutable().add(104, "i").toBytes == Bytes("hi")
    assert Bytes.mutable("ab", 1).toBytes == Bytes(0x61, 0x62, 1)

test "mutable bytes compare by identity":
    a = Bytes.mutable(1, 2)
    assert a == a and a != Bytes.mutable(1, 2) and a != Bytes(1, 2)
    assert a.toBytes == Bytes(1, 2)
    assert Set(a, a, a.mutable).size == 2

test "setting a byte past the end grows with zeros":
    m = Bytes.mutable(1)
    m[4] = 7
    assert m.toBytes == Bytes(1, 0, 0, 7)
    assert errorOf(m[1] = 256).find("from 0 to 255, not 256")
    assert errorOf(m[1] = "a").find("not \"a\"")
    assert errorOf(m.add(-1)).find("not -1")
    assert m.toBytes == Bytes(1, 0, 0, 7)                      # nothing changed

test "insert, remove, splice, pop, clear, reverseInPlace":
    m = Bytes.mutable("hello")
    m.insert(1, ">")
    assert String(m) == ">hello"
    assert m.remove(1) == 62 and String(m) == "hello"
    m.splice(2, 4, "ipp")
    assert String(m) == "hippo"
    m.splice(1, 1)
    assert String(m) == "ippo"
    assert m.pop == 0x6F and String(m) == "ipp"
    assert m.reverseInPlace.toBytes == Bytes("ppi")
    assert m.clear.size == 0 and isUndefined(m.pop) and isUndefined(m.remove(1))

test "shared methods give immutable bytes":
    m = Bytes.mutable(1, 2, 3)
    assert isBytes(m[1:2]) and m[1:2] == Bytes(1, 2)
    assert isBytes(m.reverse) and m.reverse == Bytes(3, 2, 1) and m.toBytes == Bytes(1, 2, 3)
    assert isBytes(m + Bytes(4)) and m + Bytes(4) == Bytes(1, 2, 3, 4)
    assert m.find(2) == 2 and m.startsWith(Bytes(1, 2)) and m.map(x -> x + 1) == [2, 3, 4]
    c = m.mutable
    c.add(4)
    assert m.size == 3 and c.size == 4
    assert toString(m) == "Bytes(0x01, 0x02, 0x03)"

test "mutable bytes go where bytes go":
    m = Bytes.mutable("hi")
    assert Buffer.new(m).read == Bytes("hi")
    assert String(m) == "hi"
    assert errorOf(Bytes(1)[1] = 2).find("Bytes.mutable()")

test "the live editor can undo changes to mutable bytes":
    m = Bytes.mutable(1, 2)
    j = _journal_new()
    Task.new(journal=j).run(-> m.add(3); m[1] = 9).value
    assert m.toBytes == Bytes(9, 2, 3)
    _journal_undo(j)
    assert m.toBytes == Bytes(1, 2)
    v = _mutable_version(m)
    m.add(1)
    assert _mutable_version(m) > v

test "a readonly journal refuses changes to older mutable bytes":
    m = Bytes.mutable(1, 2)
    r = _journal_new(readonly=true)
    assert try(Task.new(journal=r).run(-> m.add(4)).value, "refused") == "refused"
    assert m.toBytes == Bytes(1, 2)
    n = Task.new(journal=r).run(-> Bytes.mutable(1).add(2).toBytes).value
    assert n == Bytes(1, 2)

test "Bytes rejects exponential DAGs without hanging":
    var empty = [null]
    30.times: empty = [empty, empty]
    start = time()
    res = try(Bytes(empty), "rejected")
    took = time() - start
    assert res == "rejected", "Bytes walked 2^30 null nodes instead of rejecting: $res"
    assert took < 0.5, "Bytes DAG check took $(took)s"
    var ones = [65]
    30.times: ones = [ones, ones]
    assert try(Bytes(ones), "rejected") == "rejected"

test "MutableBytes.set rejects huge sparse indices without OOM":
    b = Bytes.mutable(1)
    assert try(b.set(10_000_000_000, 2), "err") == "err" and b.size == 1
    assert b.insert(10_000_000_000, 2).toBytes == Bytes(1, 2)
