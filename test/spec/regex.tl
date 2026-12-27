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

test "alternation, greedy/lazy quantifiers, and subexpression semantics":
    assert Regex("a|ab").match("ab").main == "a"
    assert Regex("ab|a").match("ab").main == "ab"
    m = Regex("(a|ab)(c|bc)").match("abc")
    assert m.main == "abc" and m[1] == "a" and m[2] == "bc"
    m2 = Regex("^((a|ab)(b|bc))$").match("abc")
    assert m2.main == "abc" and m2[1] == "abc" and m2[2] == "a" and m2[3] == "bc"
    m4 = Regex("(a*)*").match("aaa")
    assert m4.main == "aaa" and m4[1] == "aaa"
    # each repetition of a group updates its subexpressions
    m5 = Regex("((a)|b)+").match("aba")
    assert m5.main == "aba" and m5[1] == "a" and m5[2] == "a"
    m7 = Regex("(a?)(a?)").match("a")
    assert m7.main == "a" and m7[1] == "a" and m7[2] == ""
    m8 = Regex("()").match("abc")
    assert m8.main == "" and m8[1] == ""
    b, e = m8.group(0)
    assert b == 1 and e == 0
    # lazy quantifiers and non-capturing groups
    assert Regex("a.+?b").match("a1b2b").main == "a1b"
    assert Regex("a.+b").match("a1b2b").main == "a1b2b"
    nc = Regex("(?:foo|bar)-(\\d+)").match("bar-42")
    assert nc.size == 1 and nc[1] == "42"

test "modern syntax: shorthands, named groups, lookaround, and backreferences":
    # \d, \w, \s, \b
    m = Regex("\\b(\\w+)\\s*=\\s*(\\d+)\\b").match("  port = 8080; ")
    assert m[1] == "port" and m[2] == "8080"
    # named capture groups
    nm = Regex("(?<key>[a-z]+)=(?<val>\\d+)").match("x=42")
    assert nm["key"] == "x" and nm["val"] == "42" and nm[1] == "x" and nm[2] == "42"
    gb, ge = nm.group("val")
    assert gb == 3 and ge == 4
    assert isUndefined(nm["nope"])
    # lookahead and lookbehind
    assert Regex("\\w+(?==)").match("a=1").main == "a"
    assert Regex("\\b(?!foo)\\w+").match("foo bar").main == "bar"
    assert Regex("(?<=\\$)\\d+").match("cost $99").main == "99"
    assert Regex("(?<!-)\\b\\d+").match("-5 12").main == "12"
    # backreferences
    dup = Regex("\\b(\\w+)\\s+\\1\\b").match("hello the the world")
    assert dup.main == "the the" and dup[1] == "the"
    tag = Regex("<(\\w+)>(.*?)</\\1>").match("<b>hi</b>")
    assert tag.main == "<b>hi</b>" and tag[1] == "b" and tag[2] == "hi"
    assert Regex("<(\\w+)>(.*?)</\\1>").match("<b>hi</i>") == null

test "bounded repetitions {m}, {m,}, {m,n} and groups inside them":
    assert Regex("a{0}").match("bbb").main == ""
    assert Regex("a{3}").match("aa") == null
    assert Regex("a{3}").match("aaaa").main == "aaa"
    assert Regex("a{2,4}").match("aaaaa").main == "aaaa"
    assert Regex("a{2,}").match("aaaaa").main == "aaaaa"
    assert Regex("a{0,2}").match("aaa").main == "aa"
    assert Regex("a{0,2}").match("bbb").main == ""
    m = Regex("(ab|a){2}").match("abab")
    assert m.main == "abab" and m[1] == "ab"
    ip = Regex("([0-9]{1,3}\\.){3}[0-9]{1,3}").match("host 192.168.1.42!")
    assert ip.main == "192.168.1.42" and ip[1] == "1."

test "anchors, word boundaries, and string/numeric flags":
    assert Regex("^foo$").match("foo").main == "foo"
    assert Regex("^foo$").match("afoo") == null
    assert Regex("^foo$").match("fooa") == null
    # from > 1 does not match ^
    assert Regex("^foo").match("afoo", from=2) == null
    # multiline flag "m" and legacy 8
    assert Regex("^bar$", "m").match("foo\nbar\nbaz").main == "bar"
    assert Regex("^bar$", 8).match("foo\nbar\nbaz").main == "bar"
    # dot does not match \n unless "s" flag is given
    assert Regex(".*").match("line1\nline2").main == "line1"
    assert Regex(".*", "s").match("line1\nline2").main == "line1\nline2"
    # word boundaries \b
    b, e = Regex("\\bcat\\b").find("scatter cat dog")
    assert b == 9 and e == 11
    assert Regex("\\bcat\\b").match("scatter") == null
    # ignore case "i", flags="i", inline (?i), and legacy 2
    assert Regex("hello", "i").match("HeLLo").main == "HeLLo"
    assert Regex("hello", flags="i").match("HeLLo").main == "HeLLo"
    assert Regex("(?i)hello").match("HeLLo").main == "HeLLo"
    assert Regex("hello", 2).match("HeLLo").main == "HeLLo"
    assert Regex("[^a]+", "i").match("aAbBc").main == "bBc"

test "bracket classes and escaped specials":
    assert Regex("[[:digit:]]+").match("ab123cd").main == "123"
    assert Regex("[[:alpha:]]+").match("12abc34").main == "abc"
    assert Regex("[[:xdigit:]]+").match("zz0aF9g").main == "0aF9"
    assert Regex("[[:space:]]+").match("a \t\nb").main == " \t\n"
    assert Regex("[\\]a-]+").match("x]a-]y").main == "]a-]"
    assert Regex("[-a]+").match("x-a-y").main == "-a-"
    assert Regex("\\.\\(\\)\\*\\+\\?\\[\\^\\$").match(".()*+?[^$").main == ".()*+?[^$"

test "invalid regex patterns throw":
    ["(abc", "abc)", "[abc", "a{3,1}", "*a", "+a", "?a", "a**", "a\\",
     "[z-a]", "\\p{Nope}"].each: bad ->
        assert try(Regex(bad), "err") == "err", "accepted invalid pattern: $(repr(bad))"
    assert try(Regex("abc", "z"), "err") == "err"

# ---- #12 DoS & scaling tests ----

test "deeply nested regex parentheses are rejected cleanly":
    assert try(Regex("(".times(200) + "a" + ")".times(200)), "too-deep") == "too-deep"
    assert try(Regex("(".times(10_000) + "a" + ")".times(10_000)), "too-deep") == "too-deep"

test "exponential bounded repetition {m,n} is rejected cleanly":
    assert try(Regex("(((a{20}){20}){20}){20}"), "too-complex") == "too-complex"
    assert try(Regex("(((a{255}){255}){255})"), "too-complex") == "too-complex"

test "capture dissection stays fast on nested quantifiers and long strings":
    s1 = "a".times(1500) + "b"
    s2 = "x".times(2500)
    start = time()
    m1 = Regex("(((a+)+)+)(b)").match(s1)
    m2 = Regex("(.*)(.*)").match(s2)
    took = time() - start
    assert m1.main == s1 and m1[1] == "a".times(1500) and m1[4] == "b"
    assert m2.main == s2 and m2[1] == s2 and m2[2] == ""
    assert took < 0.05, "Regex capture dissection took $(took)s (cubic/quadratic blowup)"

test "pathological backreference backtracking hits step limit instead of hanging":
    # uses backreference so it enters fancy-regex's bounded backtracker
    re = Regex("(a+)+\\1b")
    start = time()
    res = try(re.match("a".times(60) + "c"), "limit")
    took = time() - start
    assert res == "limit" and took < 1.0, "backtracking took $(took)s: $res"

test "UTF-8 regex find and replace scale linearly":
    s = "éa".times(6000)
    re = Regex("a")
    start = time()
    out = s.replace(re, "b")
    took = time() - start
    assert out.size == 12_000 and out[:4] == "ébéb"
    assert took < 0.05, "UTF-8 regex replace took $(took)s (quadratic char_for_byte)"
