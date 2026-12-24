test "parse":
    assert json.parse("{hello:42}").hello == 42

test "toString":
    assert json.toString({hello=42}) == "{\"hello\":42}"

test "toBytes":
    assert json.toBytes({hello=42}) == Bytes("{\"hello\":42}")

test "toBuffer":
    assert json.toBuffer({hello=42}).readString == "{\"hello\":42}"

test "map":
    assert isMap([hello=42])
    assert not isObject([hello=42])
    assert json.toString([hello=42]) == "{\"hello\":42}"

test "set":
    assert json.toString(Set("hello")) == "{\"hello\":true}"

test "array":
    assert json.toString(List.mutable(1,2,3)) == "[1,2,3]"

test "hashmap":
    assert json.toString(Map.mutable({hello=42})) == "{\"hello\":42}"

test "complex":
    a = [1,2,3,4,5,6,7,8,9,0]
    b = ["hello","world"]
    c = [3.14, 2.71]
    d = [true,false,null]
    ref = {{a,b,c,d}}
    assert json.parse(json.toString(ref)) == ref

test "floats":
    ref = [3.14159265359,2.71828182846]
    assert json.parse(json.toString(ref)) == ref

test "circular":
    a = Map.mutable({hello=42})
    a.set("test", true)
    a.set("self", a)
    assert a["test"]
    assert a["self"]
    assert not a["foobar"]
    json.toString(a)


test "strings with a dollar":
    assert json.toString(["a \$x", [k="\$"]]) == "[\"a \$x\",{\"k\":\"\$\"}]"
    assert json.parse(json.toString("cost: \$5")) == "cost: \$5"

test "control characters":
    s = String(11) + "a" + String(1) + String(0) + String(127) + "\t\n\"\\"
    assert json.toString(s) == "\"\\u000ba\\u0001\\u0000\\u007f\\t\\n\\\"\\\\\""

test "unicode escapes":
    assert json.parse("\"\\u00e9\\u20ac\"") == "é€"
    assert json.parse("\"\\ud83d\\ude00\"") == "😀"              # a surrogate pair
    assert json.parse("\"\\ud800x\"") == "\u{FFFD}x"            # a surrogate on its own
    assert json.parse("\"a\\/b\\bc\\fd\"") == "a/b" + 8.toChar + "c" + 12.toChar + "d"
    s = "h€😀\u{1}\"\\"
    assert json.parse(json.toString(s)) == s

test "sets, and keys that are not strings":
    assert json.toString([|1, "a"|]) == "{\"1\":true,\"a\":true}"
    assert json.toString([|1|].mutable) == "{\"1\":true}"
    assert json.toString([1="x"]) == "{\"1\":\"x\"}"

test "a mutable list twice, and in itself":
    xs = List.mutable(1)
    assert json.toString([xs, xs]) == "[[1],[1]]"
    xs.add(xs)
    assert json.toString(xs) == "[1,null]"

test "a parse error says what is wrong":
    said = text -> (catch: e -> return e.msg
        json.parse(text))
    assert said("[1, 2").startsWith("parse error: a closing ']' at: 1:"), said("[1, 2")
    assert said("{\"a\": 1").startsWith("parse error: a closing '}' at: 1:"), said("{\"a\": 1")
    assert said("nul") == "parse error: unexpected `nul` at: 1:1", said("nul")
    assert said("1 2") == "parse error: unexpected `2` at: 1:3", said("1 2")
