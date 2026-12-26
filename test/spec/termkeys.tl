# the keys in what a terminal sends to the repl, and where its text ends up on the screen

# all keys in the bytes, a text as the text itself, and the bytes left for later
keys = values ->
    bytes = Bytes(args)
    res = List.mutable
    var $at = 1
    while $at <= bytes.size:
        key, after, text = termkeys.next(bytes, $at)
        if key == null: return res.toList, bytes[$at:]
        found = { key == "text" }: text
                {               }: key
        res.add(found)
        $at = after
    return res.toList, Bytes()

test "text and control keys":
    assert keys("ab c\r") == ["ab c", "enter"]
    assert keys("a", 9, 127, 3, 4, 1) == ["a", "tab", "backspace", "quit", "quit", ""]
    assert keys("€é😀\r") == ["€é😀", "enter"]

test "characters cut short":
    all = "a😀".toBytes
    [2, 3, 4].each: n ->
        found, left = keys(all[1:n])
        assert found == ["a"]
        assert left == all[2:n]
    assert keys(all) == ["a😀"]
    found, left = keys(0xE2, 0x82)
    assert found == [] and left.size == 2

test "invalid bytes are skipped":
    assert keys("a", 0xFF, 0xFE, "b\r") == ["ab", "enter"]
    assert keys("a", 0x82, 0x82, 0x82, 0x82) == ["a"]
    assert keys(0xE2, 0x82, "\r") == ["", "enter"]
    assert keys(0xE2, "a") == ["a"]
    assert keys(0xFF) == [""]

test "escape sequences":
    assert keys(27, "[A", 27, "[B", 27, "[C", 27, "[D", 27, "[H", 27, "[F") ==
        ["up", "down", "right", "left", "home", "end"]
    assert keys(27, "OA", 27, "OH") == ["up", "home"]
    assert keys(27, "[3~", 27, "[5~", 27, "[6~", 27, "[1~", 27, "[4~") ==
        ["delete", "pageup", "pagedown", "home", "end"]
    assert keys(27, "[1;5Cx") == ["right", "x"]
    assert keys(27, "[200~a b", 27, "[201~") == ["paste", "a b", "pasted"]
    assert keys(27, "[?1;2c", 27, "[15~", 27, "[Z", 27, "[[A", 27, "OPx") == ["", "", "", "", "", "x"]
    assert keys(27, "x", 27, 27, "[A") == ["", "x", "", "up"]
    assert keys(27, "[1\r") == ["", "enter"]

test "escape sequences cut short":
    all = Bytes(27, "[1;5C")
    1.to(5): n ->
        found, left = keys(all[1:n])
        assert found == []
        assert left == all[1:n]

test "widths":
    assert ["a", "é", "€", "\u{301}", "\u{200D}", "日", "한", "😀"].map(c -> termkeys.charWidth(c)) ==
        [1, 1, 1, 0, 0, 2, 2, 2]

test "positions":
    pos = -> r, c = termkeys.position(args[1], args[2], args.get(3, 0), args.get(4, 0)); [r, c]
    assert pos("", 10) == [0, 0]
    assert pos("abc", 10, 0, 2) == [0, 5]
    assert pos("0123456789", 10) == [1, 0]
    assert pos("0123456789a", 10, 1, 2) == [2, 3]
    assert pos("€123456789", 10) == [1, 0]
    assert pos("日本", 10, 0, 7) == [1, 2]
    assert pos("e\u{301}", 10) == [0, 1]
