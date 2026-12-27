test "basic":
    assert "hello".size == 5
    assert "hello"[1] == 'h'
    assert "hello"[5] == 'o'
    assert "hello"[-5] == 'h'
    assert "hello"[-1] == 'o'
    assert isUndefined("hello"[6])
    assert isUndefined("hello"[-6])
    assert "hello".hash
    assert "hello".hash == ("he" + "llo").hash
    assert "hello" == "hello"
    assert "hello" == "h" +"ello"

test "get with weird index":
    # TODO maybe remove this?
    assert "hello".get == 'h'
    assert "hello".get() == 'h'
    assert "hello".get(null) == 'h'

    assert isUndefined("hello"[0])
    #assert isUndefined("hello"[null])
    assert isUndefined("hello"["1"])
    assert isUndefined("hello"[10000])
    assert isUndefined("hello"[-10000])

test "iterate":
    var $called = false
    "hello".each: l, n ->
        $called = true
        { n == 1 }: assert l == 'h'
        { n == 2 }: assert l == 'e'
        { n == 3 }: assert l == 'l'
        { n == 4 }: assert l == 'l'
        { n == 5 }: assert l == 'o'
        {        }: assert false
    assert $called

test "iterate fn":
    "hello".each(l, n -> assert n >= 1 and n <= 5)

test "iterate external function":
    var $at = 0
    test = l, n ->
        assert l == 'x'
        $at = n
    "xxx".each(test)
    assert $at == 3

test "map":
    assert "hello".map(l, n -> l) == ['h','e','l','l','o']
    assert "hello".map(l, n -> n) == [1,2,3,4,5]

test "isEmpty, as an empty string is true":
    assert "".isEmpty and not "a".isEmpty
    assert ("" and true)

test "map external function":
    test = l, n -> n
    assert "hello".map(test) == [1, 2, 3, 4, 5]
    assert "hello".map(String) == ["h", "e", "l", "l", "o"]

test "from various constructors":
    assert String(Bytes("hello")) == "hello"
    assert String(Bytes("hel"), Buffer.new("lo")) == "hello"
    assert String(Buffer.new("hello")) == "hello"
    assert String(104,101,108,108,111) == "hello"
    assert String([104,101,108,108,111]) == "hello"
    assert String(List.mutable(104,101,108,108,111)) == "hello"

test "from flattened list":
    assert String([[104,101],[108,108,[111]]]) == "hello"

test "reverse":
    assert "".reverse == ""
    assert "a".reverse == "a"
    assert "hello".reverse == "olleh"
    ref = "this is a very looooooooooooooooooooooooooong string that is veeeeeeeeeery long ..."
    assert ref.reverse.reverse == ref

test "upper":
    assert "hello".upper == "HELLO"

test "lower":
    assert "HELLO".lower == "hello"

test "slice":
    assert "hello"[1:-1] == "hello"
    assert "hello"[2:-2] == "ell"
    assert "hello"[2:4] == "ell"

    assert "hello"[1:0] == ""
    assert "hello"[1:1] == "h"
    assert "hello"[1:2] == "he"
    assert "hello"[1:3] == "hel"
    assert "hello"[1:4] == "hell"
    assert "hello"[1:5] == "hello"
    assert "hello"[1:6] == "hello"

    assert "hello"[1:-1] == "hello"
    assert "hello"[1:-2] == "hell"
    assert "hello"[1:-3] == "hel"
    assert "hello"[1:-4] == "he"
    assert "hello"[1:-5] == "h"
    assert "hello"[1:-6] == ""

    assert "hello"[0:0] == ""
    assert "hello"[0:1] == "h"
    assert "hello"[1:1] == "h"
    assert "hello"[2:1] == ""
    assert "hello"[3:1] == ""
    assert "hello"[10:1] == ""

test "split":
    assert "hello world".split == ["hello","world"]
    assert "a, b, , d, e".split(",",trim=true) == ["a","b","","d","e"]
    assert "a, b, , d, e".split(",",trim=true,keepempty=false) == ["a","b","d","e"]
    assert ", b, , d, ".split(",",trim=true,keepempty=true) == ["","b","","d",""]

test "split regex":
    assert "foobar".split(Regex("[aeiou]+")) == ["f","b","r"]

test "split into characters":
    assert "test".split("") == ["t", "e", "s", "t"]
    assert "".split("") == []
    assert "abcd".split("", limit=2) == ["a", "bcd"]
    assert "a b".split("") == ["a", " ", "b"]

test "split empty":
    assert "".split("\n") == [""]

# a long text past ascii keeps where every so many characters start (Str::index in src/value.rs):
# its positions must be those of the same text in ascii, "é" and "€" (2 and 3 bytes) standing
# where "e" and "E" are, at any position, also around the steps of that index (64 characters)
UTF = ("é" + "x".times(70) + "€\n").times(20) + "€"
ASC = ("e" + "x".times(70) + "E\n").times(20) + "E"
toAscii = s -> s.replace("é", "e").replace("€", "E")
AT = [null, 1, 2, 63, 64, 65, 72, 73, 74, 128, 129, 500, 1459, 1460, 1461, 1462, -1, -64, -100]

test "split a long text past ascii":
    assert UTF.size == ASC.size
    assert UTF.split("\n").map(toAscii) == ASC.split("\n")
    assert UTF.split("\n").size == 21
    assert UTF.split("€").map(toAscii) == ASC.split("E")
    assert UTF.split("€\né").map(toAscii) == ASC.split("E\ne")
    assert UTF.split("\n", limit=3).map(toAscii) == ASC.split("\n", limit=3)
    utf = UTF + "\n\n"
    asc = ASC + "\n\n"
    assert utf.split("\n", keepempty=true).map(toAscii) == asc.split("\n", keepempty=true)
    assert UTF.split("€", trim=true, keepempty=false).map(toAscii) == ASC.split("E", trim=true, keepempty=false)
    assert UTF[1:200].split("").map(toAscii) == ASC[1:200].split("")
    assert UTF.split("x").map(toAscii) == ASC.split("x")

test "find in a long text past ascii":
    [["é", "e"], ["€", "E"], ["€\né", "E\ne"], ["x€", "xE"], ["x", "x"], ["", ""], ["q", "q"]].each: n ->
        AT.each: from ->
            assert UTF.find(n[1], from) == ASC.find(n[2], from)
            assert UTF.find(n[1], from, backward=true) == ASC.find(n[2], from, backward=true)
            AT.each: upto ->
                assert UTF.find(n[1], from, upto) == ASC.find(n[2], from, upto)
                assert UTF.find(n[1], from, upto, backward=true) == ASC.find(n[2], from, upto, backward=true)
    # code points too
    AT.each: from ->
        assert UTF.find(8364, from) == ASC.find('E'.code, from)
        assert UTF.find(233, from, backward=true) == ASC.find('e'.code, from, backward=true)
    assert UTF.find("€") == 72
    assert UTF.find("€", 73) == 145
    assert UTF.find("€", backward=true) == 1461
    assert UTF.find("é", from=1461, backward=true) == 1388
    assert UTF.find("€", from=1460, backward=true) == 1459

test "positions in a long text past ascii":
    AT.each: a ->
        if a == null: continue
        { isUndefined(ASC[a]) }: assert isUndefined(UTF[a])
        {                     }: assert toAscii(UTF[a]) == ASC[a]
        if isDefined(ASC.code(a)):
            code = { ASC[a] == "e" }: 233
                   { ASC[a] == "E" }: 8364
                   {               }: ASC.code(a)
            assert UTF.code(a) == code
        AT.each: b -> if b != null: assert toAscii(UTF[a:b]) == ASC[a:b]
        assert UTF.startsWith(UTF[a:], a) == ASC.startsWith(ASC[a:], a)
    assert UTF[72] == "€"
    assert UTF[1461] == "€"
    assert UTF[1388:1389] == "éx"

test "find":
    assert "12345a789a12345".find('a') == 6
    assert "12345a789a12345".find("a") == 6
    assert "12345a789a12345".find("a7") == 6
    assert "12345a789a12345".find("a1") == 10

test "find from":
    assert "12345a789a12345".find('a', from=6) == 6
    assert "12345a789a12345".find('a', from=7) == 10
    assert "12345a789a12345".find("a", from=6) == 6
    assert "12345a789a12345".find("a", from=7) == 10
    assert "12345a789a12345".find("a7", from=7) == null

test "find backward":
    assert "12345a789a12345".find('a', backward=true) == 10
    assert "12345a789a12345".find("a", backward=true) == 10

test "find backward from":
    assert "12345a789a12345".find('a', from=9, backward=true) == 6
    assert "12345a789a12345".find("a", from=9, backward=true) == 6
    assert "12345a789a12345".find('a', from=10, backward=true) == 10
    assert "12345a789a12345".find("a", from=10, backward=true) == 10
    assert "12345a789a12345".find("a7", from=10, backward=true) == 6

test "find backward upto":
    assert "12345a789a12345".find('a', from=9, upto=7, backward=true) == null
    assert "12345a789a12345".find("a", from=9, upto=7, backward=true) == null
    assert "12345a789a12345".find('a', from=9, upto=6, backward=true) == 6
    assert "12345a789a12345".find("a", from=9, upto=6, backward=true) == 6

test "startsWith":
    assert "hello".startsWith("hello")
    assert "hello".startsWith("hell")
    assert "hello".startsWith("hel")

    assert "hello".startsWith("ello", 2)

test "url decode":
    assert _urldecode("foo%2Fbar") == "foo/bar"
    assert _urldecode("foo+bar") == "foo+bar"
    assert _urldecode("%") == ""
    assert _urldecode("%22Aardvark-._~s%20lurk%2C%20OK%3F%22") == "\"Aardvark-._~s lurk, OK?\""

test "url encode":
    assert _urlencode("foo/bar") == "foo%2Fbar"
    assert _urlencode("foo+bar") == "foo%2Bbar"
    assert _urlencode("\"Aardvark-._~s lurk, OK?\"") == "%22Aardvark-._~s%20lurk%2C%20OK%3F%22"
    assert _urlencode("//////////") == "%2F%2F%2F%2F%2F%2F%2F%2F%2F%2F"

test "url self encode":
    x = "!!!foo bar/?&&&%%%%"
    assert _urldecode(_urlencode(x)) == x
    utf = "café € 😀 日本語"
    assert _urldecode(_urlencode(utf)) == utf, "got: $(_urldecode(_urlencode(utf)))"

test "base64 decode":
    assert _base64decode("aA==") == "h"
    assert _base64decode("aGVsbG8=") == "hello"
    assert _base64decode("aGVsbG8x") == "hello1"
    assert _base64decode("aGVsbG8xMg==") == "hello12"
    assert _base64decode("aGVsbG8xMjM=") == "hello123"
    assert _base64decode("aGVsbG8xMjM0") == "hello1234"

test "base64 encode":
    assert _base64encode("h") == "aA=="
    assert _base64encode("hello") == "aGVsbG8="
    assert _base64encode("hello1") == "aGVsbG8x"
    assert _base64encode("hello12") == "aGVsbG8xMg=="
    assert _base64encode("hello123") == "aGVsbG8xMjM="
    assert _base64encode("hello1234") == "aGVsbG8xMjM0"

test "base64 self encode":
    x = "!!!foo bar/?&&&%%%%"
    assert _base64decode(_base64encode(x)) == x

test "base64 invalid decodes":
    assert not try(_base64decode("a"))
    assert not try(_base64decode("aG"))
    assert not try(_base64decode("aGV"))
    assert not try(_base64decode("aGVsbG8!MjM="))
    assert not try(_base64decode("aGVsbG8xMj!="))
    assert not try(_base64decode("aGVsbG8xMj#="))
    assert not try(_base64decode("#GVsbG8xMjM="))
    assert not try(_base64decode("!!!!"))
    assert not try(_base64decode("aA.="))
    assert not try(_base64decode("aA=."))

test "escape control characters":
    s = String(11) + "a" + String(127)
    assert s.escape == "\\u000ba\\u007f"
    assert "a\tb\n".escape == "a\\tb\\n"
    assert repr(String(0)) == "\"\\u0000\""

test "interpolation writes values as toString does":
    class P(x, y)
    mutable class C(var n)
    class T(v):
        toString = -> "T<$v>"
    xs = [1, "a"]
    assert "$xs" == "[1, \"a\"]"
    assert "$(P(1, 2)) $(C(3))" == "P(x=1, y=2) *C(n=3)"
    assert "$([a=1]) $([|1|]) $(xs.mutable)" == "[a=1] [|1|] [1, \"a\"]"
    assert "$({y=2, x=1})" == "{x=1, y=2}"
    assert "<$(T(1))>" == "<T<1>>"
    assert "$(1) $(1.5) $('c') $(true) $(null) $("s")" == "1 1.5 c true null s"
    assert "a$(xs)b$(2)c" == "a[1, \"a\"]b2c"
    assert toString({b=1, a=[2]}) == "{a=[2], b=1}"

test "print writes values as toString does":
    script = "class P(x, y)\nprint P(1, 2), [1, \"a\"], {y=2, x=1}, \"s\", 1\nprint 1, [2], sep=\", \", end=\"!\\n\"\nprint [1], begin=[0], end=null\nprint \"\"\nprint 1, 2, sep=null\n"
    path = "/tmp/tl-print-spec-$(_unique()).tl"
    io.File(path).write(script)
    out = io.run(system.exe, path)
    io.run("rm -f", path)
    assert out == "P(x=1, y=2) [1, \"a\"] {x=1, y=2} s 1\n1, [2]!\n[0][1]\n12\n", repr(out)

test "a $ that starts no name or ( is just a $":
    n = 5
    assert "costs $5" == "costs " + "\$" + "5"
    assert "a $ b".size == 5
    assert "end$"[-1] == '$'
    assert "$$n" == "\$n"
    assert "$$$n" == "\$5"
    assert "p$(n)$$" == "p5\$"
    assert "$$(n)" == "\$(n)"

test "true, false, null and undefined after $ are an error":
    errorOf = code ->
        catch: e -> return "$e"
        code.eval
        null
    assert errorOf("\"a \$true\"").find("'\$true' in a string on line 1: true is no variable")
    assert errorOf("x = 1\n\"\$null\"").find("'\$null' in a string on line 2")
    assert errorOf("\"\$false \$undefined\"").find("'\$false'")
    assert errorOf("\"\$(null) \$(true)\"") == null

test "+ with a string writes the other side as toString does":
    n = 3
    assert "n is " + n == "n is 3"
    assert 1 + " apple" == "1 apple"
    assert "list: " + [1, "a"] == "list: [1, \"a\"]"
    class P(x, y)
    assert "p = " + P(1, 2) == "p = P(x=1, y=2)"
    assert "a" + "b" == "ab"

test "a $$name in a string ends at the next $$":
    what = "a"
    label = "b"
    assert "$what$label" == "ab"
    assert "$what-$label" == "a-b"
    $total = 3
    assert "$($total)" == "3"
    assert "costs $5 and $$what" == "costs " + "$$" + "5 and " + "$$" + "what"

test "a character of a string is a string of one character":
    assert "hello"[1] == "h" and isString("hello"[1])
    assert "hello"[1].size == 1
    assert "h€llo"[2] == "€" and "h€llo"[2].byteSize == 3
    assert "hello".map(c -> c).join == "hello"
    assert _same("ab"[1], "ba"[2])                      # ascii ones are made once
    assert "b" > "a" and "a" < "€"

test "code gives the code point of a character, toChar the character of a code point":
    assert "a".code == 97 and "hi".code(2) == 105 and "hi".code(-1) == 105
    assert "€".code == 0x20AC
    assert isUndefined("hi".code(3)) and isUndefined("".code)
    assert 97.toChar == "a" and 0x20AC.toChar == "€"
    assert "z".code - "a".code == 25
    assert [104, 105].toChar == "hi"

test "a 'text' has no $$ in it":
    x = 1
    assert 'a $x b' == "a " + "$$" + "x b"
    assert 'a $(x) b'.size == 8
    assert 'it\'s' == "it's" and 'say "hi"' == "say \"hi\""
    assert 'tab\there\n'.size == 9 and '\\' == "\\"
    assert '' == "" and 'a' == "a"
    assert [a=1, 'b c'=2]["b c"] == 2

test "a \"\"\" text has several lines, without the indentation of its closing quotes":
    x = 5
    t = """
        one "$x"
          two
        three $(x + 1)
        """
    assert t == "one \"5\"\n  two\nthree 6"
    assert """
        a
        """ == "a"
    empty = """
        """
    assert empty == ""
    assert """
        a

        b
        """.split("\n", keepempty=true) == ["a", "", "b"]

test "a ''' text has several lines and no $$ in it":
    x = 5
    t = '''
        one "$x"
          two
        '''
    assert t == "one \"" + "$$" + "x\"\n  two"

test "texts end on their line, a line of a \"\"\" text is not indented less than its closing quotes":
    errorOf = code ->
        catch: e -> return "$e"
        code.eval
        null
    assert errorOf("x = \"a\nb\"").find("a closing '\"' on this line")
    assert errorOf("x = 'a\nb'").find("a closing \"'\" on this line")
    assert errorOf("x = \"\"\"\n    a\n  b\n    \"\"\"").find("indented at least as deep as the closing \"\"\"")
    assert errorOf("x = \"\"\"\n    a\n").find("a closing '\"\"\"'")
    assert errorOf("x = \"\"\" a\n\"\"\"").find("a new line after the opening quotes")
    assert errorOf("x = '''\n    a\n").find("a closing \"'''\"")

test "replace a Regex":
    assert "a1b22".replace(Regex("[0-9]+"), "#") == "a#b#"
    assert "abc".replace(Regex("x*"), "-") == "-a-b-c-"
    assert "aaa".replace(Regex("^a"), "-") == "-aa"
    assert "h\u{e9}\u{e9}1".replace(Regex("\u{e9}"), "e") == "hee1"
    assert "abc".replace(Regex("x"), "-") == "abc"

test "times":
    assert "ab".times(3) == "ababab" and "ab".times(1) == "ab"
    assert "ab".times(0) == "" and "ab".times(-1) == ""
    assert "é€".times(2) == "é€é€" and "é€".times(2).size == 4
    [2.5, "2", null].each: n -> assert try("ab".times(n), "threw") == "threw", "$n"
    # too much for the memory there is: an error, not the end of the program
    assert try("ab".times(10 ** 15), "threw") == "threw"

test "times and join take time by the size of the text, not by its square":
    start = time()
    big = "x".times(1_000_000)
    assert big.size == 1_000_000
    xs = 1.to(300_000).map(i -> "x")
    assert xs.join.size == 300_000 and xs.join(", ").size == 899_998
    # the same through a toString in hotel
    lists = 1.to(50_000).map(i -> [i])
    assert lists.join(" ").startsWith("[1] [2] [3]")
    # about 0.2 s, it was minutes
    assert time() - start < 10
