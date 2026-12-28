test "euro":
    s = String(Bytes(0xE2, 0x82, 0xAC))
    assert s.byteSize == 3
    assert s.size == 1
    assert s[1] == "€" and s.code(1) == 0x20AC

test "euro char":
    l = 0x20AC.toChar
    s = String(l)
    assert s.byteSize == 3
    assert s.size == 1
    assert s == "€" and s.code == 0x20AC

test "euro string":
    s = "€€ hello €€ world €€"
    assert s.size == 20
    assert s.byteSize == 20 + 6 * 2
    assert s[1] == "€" and s.code(1) == 0x20AC
    assert s[2] == "€"
    assert s[-1] == "€" and s.code(-1) == 0x20AC
    assert s[-2] == "€"
    assert s[4] == "h" and s.code(4) == 104

    assert s[4:8] == "hello"
    assert s[10:11] == "€€"
    assert s[13:17] == "world"
    assert s[-8:-4] == "world"
    assert s[-3:] == " €€"

test "reverse":
    assert "€€ hello €€ world €€".reverse[10:11] == "€€"
    assert "h€llø".reverse == "øll€h"

test "find":
    s = "€€ hello €€"
    assert s.size == 11
    assert s.byteSize == 11 + 4 * 2
    assert s[1] == "€"
    assert s.find('h')
    assert s.find(104) # 'h'
    assert s.find(104) == 4
    assert s.find(0x20AC) == 1
    assert s.find(104, backward=true)
    assert s.find(104, backward=true) == 4
    assert s.find(0x20AC, backward=true) == 11

test "find 2":
    s = "hello €€€€ world"
    assert s.find("hello") == 1
    assert s.find("€€€€") == 7
    assert s.find("world") == 12

    assert s.find("hello", backward=true) == 1
    assert s.find("€€€€", backward=true) == 7
    assert s.find("world", backward=true) == 12

test "regex":
    r = Regex("hello|world|€€€")
    b, e = r.find("€€€")
    assert b == 1 and e == 3
    b, e = r.find("€oo €€€ world")
    assert b == 5 and e == 7
    b, e = r.find("€oo €€€ world", from=6)
    assert b == 9 and e == 13

test "regex groups":
    r = Regex("(hello|world|€€€)")
    m = r.match("€oo €€€ world", from=6)
    b, e = m.group(1)
    assert b == 9 and e == 13
    assert m.main == "world"

# ---- characters of 1, 2, 3 and 4 bytes ----

test "size counts characters, byteSize counts bytes":
    s = "a" + "é" + "€" + "😀"
    assert s.size == 4 and s.byteSize == 1 + 2 + 3 + 4
    assert s.map(c -> c.byteSize) == [1, 2, 3, 4]
    assert s.map(c -> c.code) == [0x61, 0xE9, 0x20AC, 0x1F600]
    assert "".size == 0 and "".byteSize == 0
    assert "€".bytes == Bytes(0xE2, 0x82, 0xAC)

test "indexing, slicing and reversing go by character":
    s = "a😀b€c"
    assert s[2] == "😀" and s[-2] == "€" and s[-5] == "a"
    assert isUndefined(s[6]) and isUndefined(s[-6]) and isUndefined(s[0])
    assert s[2:4] == "😀b€" and s[-3:] == "b€c" and s[:2] == "a😀"
    assert s.reverse == "c€b😀a" and s.reverse.reverse == s
    assert s.code(2) == 0x1F600 and isUndefined(s.code(6))

test "a code point and its character":
    assert 0.toChar.size == 1 and 0.toChar.byteSize == 1
    assert 0x7F.toChar.byteSize == 1 and 0x80.toChar.byteSize == 2
    assert 0x7FF.toChar.byteSize == 2 and 0x800.toChar.byteSize == 3
    assert 0xFFFF.toChar.byteSize == 3 and 0x10000.toChar.byteSize == 4
    assert 0x10FFFF.toChar.byteSize == 4 and 0x10FFFF.toChar.code == 0x10FFFF
    [0, 0x7F, 0x80, 0x7FF, 0x800, 0xD7FF, 0xE000, 0xFFFD, 0xFFFF, 0x10000, 0x10FFFF].each: c ->
        assert c.toChar.code == c
        assert [c].toChar == c.toChar

test "a number that is no code point has no character":
    errorOf = &f ->
        catch: e -> return "$e"
        f()
        null
    assert errorOf((-1).toChar).find("no code point")
    assert errorOf(0x110000.toChar).find("no code point")
    assert errorOf(0xD800.toChar).find("no code point")         # surrogates are not characters
    assert errorOf(0xDFFF.toChar).find("no code point")
    assert errorOf([104, 0xD800].toChar).find("element 2 is no code point")
    assert errorOf([104, "i"].toChar).find("element 2 is no code point")

test "a list of code points is a string":
    assert [104, 0x20AC, 0x1F600].toChar == "h€😀"
    assert [255].toChar == "ÿ" and [255].toChar.byteSize == 2
    assert [].toChar == ""
    assert List.mutable(104, 105).toChar == "hi"
    assert "h€😀".map(c -> c.code).toChar == "h€😀"

# ---- escapes ----

test "\\u{...} and \\uXXXX write a character by its code point":
    assert "\u{1F600}" == 0x1F600.toChar and "\u20AC" == "€" and "\u{48}i" == "Hi"
    assert 'a\u{e9}' == "aé" and "\u00e9" == "é"
    assert "\u{0}".byteSize == 1 and "a\u{0}b".size == 3
    t = """
        \u{1F600} $("x")
        """
    assert t == "😀 x"
    assert "C:\users".size == 8                               # no 4 hex digits: just text
    errorOf = code ->
        catch: e -> return "$e"
        code.eval
        null
    assert errorOf("\"\\u{D800}\"").find("a code point")
    assert errorOf("\"\\u{110000}\"").find("a code point")
    assert errorOf("\"\\u{}\"").find("hex digits")
    assert errorOf("\"\\u{1234567}\"").find("hex digits")

test "repr writes control characters so they read back":
    [1, 0, 127, 9, 10, 0x1F].each: c ->
        s = "a" + c.toChar + "b"
        assert repr(s).eval == s

# ---- bytes that are no valid utf8 ----

test "invalid utf8 from bytes becomes U+FFFD, one for each invalid part":
    fffd = 0xFFFD.toChar
    assert String(Bytes(0x80)) == fffd                          # a stray continuation byte
    assert String(Bytes(0x61, 0x80, 0x62)) == "a" + fffd + "b"
    assert String(Bytes(0xE2, 0x82)) == fffd                    # cut short at the end
    assert String(Bytes(0x61, 0xE2, 0x82, 0x62)) == "a" + fffd + "b"
    assert String(Bytes(0xC0, 0xAF)) == fffd + fffd             # an overlong form
    assert String(Bytes(0xED, 0xA0, 0x80)) == fffd.times(3)     # a surrogate
    assert String(Bytes(0xF4, 0x90, 0x80, 0x80)) == fffd.times(4) # past U+10FFFF
    assert String(Bytes(0xF8, 0x88, 0x80, 0x80, 0x80)).size == 5 # no 5 byte forms
    assert String(Bytes(0xFF)) == fffd
    assert String(Bytes(0xEF, 0xBF, 0xBD)) == fffd              # a real U+FFFD stays one
    assert String(Bytes(0xF0, 0x9F, 0x98, 0x80)) == "😀"

test "a buffer leaves a character cut short at its end for the next read":
    b = Buffer.new(Bytes(0x61, 0xE2, 0x82))
    assert b.readString == "a"
    b.write(Bytes(0xAC))
    assert b.readString == "€"

# ---- zero bytes ----

test "a string can hold a zero byte":
    s = "a\u{0}b\u{0}c"
    assert s.size == 5 and s.byteSize == 5
    assert s != "a\u{0}b\u{0}d" and "a\u{0}" < "a\u{0}b"
    assert s.find("b") == 3 and s.find(0) == 2 and s.find("\u{0}", backward=true) == 4
    assert s.split("\u{0}") == ["a", "b", "c"]
    assert s.replace("\u{0}", "-") == "a-b-c"
    assert s.startsWith("a\u{0}b") and not s.startsWith("a\u{0}x")
    assert s.endsWith("b\u{0}c") and not s.endsWith("x\u{0}c")
    t = s + "!"
    assert t.byteSize == 6 and "[$s]".byteSize == 7
    assert Set(s, "a", "a\u{0}b\u{0}c").size == 2

# ---- operations ----

test "upper and lower know more than ascii":
    assert "ÉCOLE".lower == "école" and "straße".upper == "STRAßE"
    assert "αβγ".upper == "ΑΒΓ" and "ПРИВЕТ".lower == "привет"
    assert "h€llo 😀".upper == "H€LLO 😀"
    assert "ÀÉÎõü".lower.upper == "ÀÉÎÕÜ"

test "trim removes whitespace by character, unicode spaces too":
    assert "é x".trim == "é x" and "é".trim == "é"
    assert " \t\n é \r\n".trim == "é"
    assert "\u{A0}\u{3000}x\u{2003}\u{FEFF}".trim == "x"
    assert "€€x€".trim("€") == "x"
    assert "₂€".trim("€") == "₂"                               # shares bytes with €, kept
    assert "  ".trim == "" and "".trim == ""

test "find, startsWith and split go by character":
    s = "h€llo w€rld"
    assert s.find("l") == 3 and s.find("l", backward=true) == 10
    assert s.find("€", from=3) == 8
    assert s.startsWith("€", 2) and s.startsWith("llo", 3) and not s.startsWith("llo", 2)
    assert s.split("€") == ["h", "llo w", "rld"]
    assert "a😀b😀c".split("😀") == ["a", "b", "c"]

test "strings sort by code point":
    assert ["é", "z", "a", "😀", "€"].sort == ["a", "z", "é", "€", "😀"]
    assert compare("a", "ab") < 0 and compare("ab", "a") > 0 and compare("€", "€") == 0


test "a character is a code point: a combining accent is a character of its own":
    assert "e\u{301}".size == 2 and "é".size == 1
    assert "é" != "e\u{301}"                                  # no normalization

# a file for a test, gone when it is done
withFile = bytes, fn ->
    path = "/tmp/tl-utf8-spec-$(_unique()).tl"
    io.File(path).write(bytes)
    res = try([fn(path)], null)
    io.Path(path).unlink
    assert res
    res[1]

test "a byte order mark at the start of a file is no part of its text":
    bom = Bytes(0xEF, 0xBB, 0xBF)
    assert withFile(bom + "héllo\n", (path -> io.File(path).readString)) == "héllo\n"
    assert withFile(bom, (path -> io.File(path).readString)) == ""
    # only the first; and the bytes are all there
    assert withFile(bom + bom + "x", (path -> io.File(path).readString)) == "\u{FEFF}x"
    assert withFile("x" + bom, (path -> io.File(path).readString)) == "x\u{FEFF}"
    assert withFile(bom + "x", (path -> io.File(path).read)) == bom + "x"
    # one cut short is two or fewer invalid bytes, as anywhere else
    assert withFile(Bytes(0xEF, 0xBB), (path -> io.File(path).readString)) == "\u{FFFD}"

test "a script can start with a byte order mark":
    script = Bytes(0xEF, 0xBB, 0xBF) + "x = 1\nprint \"ok\", x\nnope.foo\n"
    out = withFile(script, (path -> io.run(system.exe, path, allowerror=true)))
    assert out.startsWith("ok 1\n") and out.find("nope.foo") and not out.find("\u{FEFF}"), out
    out = withFile(Bytes(0xEF, 0xBB, 0xBF) + "1 + 1\n", (path -> io.run(system.exe, "--parse", path, allowerror=true)))
    assert not out.find("error"), out

test "arguments and environment variables that are not utf8":
    script = "print args[1], args[1].size\nprint io.getenv(\"BAD\")\nprint io.run(\"sh\", \"-c\", \"printenv BAD\").size\n" +
        "print io.run(\"sh\", \"-c\", \"printenv BAD | wc -c\").trim"
    out = withFile(script, (path ->
        io.shell("BAD=$$(printf 'x\\351') \"$0\" \"$1\" \"$$(printf 'caf\\351')\" 2>&1", system.exe, path, allowerror=true)))
    # a program that is started gets the variable as it is: x, one byte and a new line
    assert out == "caf\u{FFFD} 4\nx\u{FFFD}\n3\n3\n", out
