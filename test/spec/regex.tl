test "basic":
    r = Regex("hello|world")
    assert r.match("hello").main == "hello"
    assert r.match("world").main == "world"
    assert not r.match("foobar")

    assert Regex("[^ ]+").match("test more").main == "test"

test "type":
    r = Regex("hello|world")
    assert isRegex(r)

test "subexpressions":
    test = "hello [2014-01-01] world"
    m = Regex("\\[([^]]+)\\].(.*)").match(test)
    assert m[1] == "2014-01-01"
    assert m[2] == "world"
    b, e = m.group(1)
    assert b == 8
    assert e == 17
    assert test[b:e] == "2014-01-01"
    assert test[b:e] == m[1]

test "find":
    r = Regex("hello|world")
    assert r.find("hello") == 1
    assert r.find("world") == 1
    assert not r.find("foobar")

test "find sub":
    test = "hello [2014-01-01] world"
    b, e = Regex("\\[([^]]+)\\]").find(test)
    assert b == 7
    assert e == 18
    assert test[b:e] == "[2014-01-01]"

test "sub":
    test = "test [hello] hello foo"
    r = Regex("\\[([^]]+)\\].*(foo)")
    m = r.match(test)
    assert m[1] == "hello"
    assert m[2] == "foo"
    assert isUndefined(m[3])
    assert m.size == 2
    assert m.main == test[6:]

test "utf8":
    euro = 0x20AC.toChar
    test = "a,b,c,d,"+ euro +",f,g"
    r = Regex(euro)
    assert r.match(test).main == euro

    r = Regex(euro +"+")
    assert r.match(test).main == euro

    r = Regex(",("+ euro +"*),")
    assert r.match(test)[1] == euro

test "match from":
    m = Regex("[a-z]+").match("  foo bar  ")
    assert m.main == "foo"
    m = Regex("[a-z]+").match("  foo bar  ", from=2)
    assert m.main == "foo"
    m = Regex("[a-z]+").match("  foo bar  ", from=3)
    assert m.main == "foo"
    m = Regex("[a-z]+").match("  foo bar  ", from=4)
    assert m.main == "oo"
    m = Regex("[a-z]+").match("  foo bar  ", from=5)
    assert m.main == "o"
    m = Regex("[a-z]+").match("  foo bar  ", from=6)
    assert m.main == "bar"
    m = Regex("[a-z]+").match("  foo bar  ", from=-6)
    assert m.main == "bar"
    m = Regex("[a-z]+").match("  foo bar  ", from=-100)
    assert m.main == "foo"

test "find from":
    b, e = Regex("[a-z]+").find("  foo bar  ")
    assert b == 3 and e == 5
    b, e = Regex("[a-z]+").find("  foo bar  ", from=2)
    assert b == 3 and e == 5
    b, e = Regex("[a-z]+").find("  foo bar  ", from=3)
    assert b == 3 and e == 5
    b, e = Regex("[a-z]+").find("  foo bar  ", from=4)
    assert b == 4 and e == 5
    b, e = Regex("[a-z]+").find("  foo bar  ", from=5)
    assert b == 5 and e == 5
    b, e = Regex("[a-z]+").find("  foo bar  ", from=6)
    assert b == 7 and e == 9
    b, e = Regex("[a-z]+").find("  foo bar  ", from=-6)
    assert b == 7 and e == 9
    b, e = Regex("[a-z]+").find("  foo bar  ", from=-100)
    assert b == 3 and e == 5

test "match toString shows what matched, cut to a width but never to less than 10":
    m = Regex("([a-z]+) (.+)").match("x hello world")
    assert toString(m) == "<Match(2) [\"x\", \"hello world\"]>"
    assert "$m" == "<Match(2) [\"x\", \"hello world\"]>"
    assert toString([m]) == "[<Match(2) [\"x\", \"hello world\"]>]"
    assert m.toString(26) == "<Match(2) [\"x\", \"hello...>"
    assert m.toString(0) == "<Match(2) [\"x\", \"hel...>"
    assert m.toString(100) == toString(m)
    assert m.toString(width=26) == "<Match(2) [\"x\", \"hello...>"
    assert toString(Regex("[0-9]+").match("ab 12 \"\$\"")) == "<Match(0) \"12\">"
    assert Regex("(.*)").match("€€€€€€€€€€€€€€€€€€€€").toString(0) == "<Match(1) [\"€€€€€€€€...>"

test "regex toString shows its subexpressions and pattern":
    r = Regex("([a-z]+) (.+)")
    assert r.size == 2 and r.pattern == "([a-z]+) (.+)"
    assert toString(r) == "<Regex(2) \"([a-z]+) (.+)\">"
    assert r.toString(0) == "<Regex(2) \"([a-z]+) ...>"
    assert toString(Regex("[0-9]+")) == "<Regex(0) \"[0-9]+\">"

test "a regex works on characters, not bytes":
    assert Regex("éé?").find("cébé") == 2 and Regex("[é]").match("aéb").main == "é"
    assert Regex("^.$").match("€").main == "€" and Regex("[^a]+").match("a😀éa").main == "😀é"
    assert Regex("[à-ü]+").match("abcéèz").main == "éè" and Regex("(é){2}").match("éé").main == "éé"
    assert Regex("É", 2).match("é").main == "é"
    assert Regex("é*").find("..") == 1

test "a regex reads past a zero character":
    assert Regex("b").find("a\u{0}b") == 3

test "a group without a part in the match is null, those after it are there":
    m = Regex("(a)?(b)(c)?").match("b")
    assert m.size == 3 and m[1] == null and m[2] == "b" and m[3] == null and m[4] == undefined
    assert m.group(1) == null and "$m" == '<Match(3) [null, "b", null]>'

test "split and replace with a regex that can match nothing":
    x = Regex("x*")
    assert "abc".split(x) == ["a", "b", "c"] and "éaxxb".split(x) == ["é", "a", "b"]
    assert "xaxb".split(x) == ["", "a", "b"] and "a".split(x) == ["a"] and "".split(x) == [""]
    assert "abc".replace(x, "-") == "-a-b-c-" and "a,bx".split(Regex(",")) == ["a", "bx"]
