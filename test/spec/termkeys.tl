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
    assert keys(27, "[3~", 27, "[1~", 27, "[4~") ==
        ["delete", "home", "end"]
    assert keys(27, "[1;5Cx") == ["right", "x"]
    assert keys(27, "[200~a b", 27, "[201~") == ["paste", "a b", "pasted"]
    assert keys(27, "[5~", 27, "[6~") == ["", ""]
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
    # hebrew, arabic, thai and devanagari marks; a hexagram, tangut, kana, mahjong and a joker
    assert [0x5B0, 0x64E, 0xE34, 0x94D].map(c -> termkeys.charWidth(c.toChar)) == [0, 0, 0, 0]
    assert [0x2630, 0x268A, 0x17000, 0x1B000, 0x1F004, 0x1F0CF, 0x2329].map(c -> termkeys.charWidth(c.toChar)) ==
        [2, 2, 2, 2, 2, 2, 2]
    assert [0x5D0, 0xE01, 0x2500, 0x1F000].map(c -> termkeys.charWidth(c.toChar)) == [1, 1, 1, 1]

test "positions":
    pos = -> r, c = termkeys.position(args[1], args[2], args.get(3, 0), args.get(4, 0)); [r, c]
    assert pos("", 10) == [0, 0]
    assert pos("abc", 10, 0, 2) == [0, 5]
    assert pos("0123456789", 10) == [1, 0]
    assert pos("0123456789a", 10, 1, 2) == [2, 3]
    assert pos("€123456789", 10) == [1, 0]
    assert pos("日本", 10, 0, 7) == [1, 2]
    assert pos("e\u{301}", 10) == [0, 1]

# what an Input gives for reads: a text as itself; a read in a list is late
reads = ->
    input = termkeys.input
    res = List.mutable
    args.each: r ->
        late = isList(r)
        bytes = Bytes(r)
        input.read(bytes, late).each: event ->
            shown = { event[1] == "text" }: event[2]
                    {                    }: event[1]
            res.add(shown)
    res.toList

ON = "\u{1B}[200~"
OFF = "\u{1B}[201~"

test "a paste is given whole":
    assert reads("a" + ON + "1\r") == ["a"]
    assert reads("a" + ON + "1\r", "2\t3" + OFF + "\r") == ["a", "1", "enter", "2", "    ", "3", "enter"]
    assert reads(ON + "12\u{1B}[2", "01~x") == ["12", "x"]
    assert reads(ON + "a" + OFF + ON + "b", "c" + OFF) == ["a", "bc"]

test "only text, enter and tab count in a paste":
    assert reads(ON + "1+\u{3}2\u{1B}[A\u{7F}\u{4}3" + OFF) == ["1+", "2", "3"]
    assert reads(ON + "1\r\n2\n3\r" + OFF) == ["1", "enter", "2", "enter", "3", "enter"]

test "a paste without its end":
    assert reads(ON + "abc", "\u{3}") == ["quit"]
    assert reads(ON + "abc", "\u{4}\u{4}") == ["quit"]
    assert reads(ON + "1", ["+1\r"], "\t") == ["1", "+1", "enter", "tab"]
    assert reads(ON + "1", ["2"], OFF + "\t") == ["1", "2", "tab"]
    assert reads(ON + "1\u{1B}[2", ["01~2"]) == ["1", "2"]
    assert reads(ON + "1", ["2" + OFF + "3"]) == ["12", "3"]

test "the escape key":
    assert reads("\u{1B}", ["[A"]) == ["[A"]
    assert reads("\u{1B}", "[A") == ["up"]
    assert reads("\u{1B}[", "\u{3}") == ["quit"]
