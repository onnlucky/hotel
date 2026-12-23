test "members":
    names = completion.membersOf(Map.mutable)
    assert names["set"] == "method"
    assert names["keys"] == "method"
    assert not names.has("+")
    fields = completion.membersOf({x=1, y=2})
    assert fields["x"] == "field"
    assert fields["y"] == "field"
    assert completion.memberNames(42).find("times")

test "user classes":
    Point = { x, y -> len = -> 0 }
    names = completion.membersOf(Point(1, 2))
    assert names["x"] == "field"
    assert names["len"] == "method"

test "names":
    assert completion.isIdent("MutableMap")
    assert completion.isIdent("\$total")
    assert not completion.isIdent("1x")
    assert not completion.isIdent("a.b")
    assert completion.globalNames().find("MutableMap")
    assert completion.moduleNames().find("io")
    assert not completion.moduleNames().find("completion")
    assert completion.keywords.find("return")

test "docs":
    key = completion.findDoc(completion.docKeysFor("xs", [1, 2], "map"))
    assert key == "List.map"
    assert completion.docSig("String.split").startsWith("(")
    assert completion.firstLine("String.split").size > 0
    assert completion.docText("no such thing") == []
    assert completion.typeNames(1) == ["Int", "Number"]

test "members by name only":
    assert completion.docKeysNamed("split") == ["String.split"]
    assert completion.docKeysNamed("size").find("List.size")
    assert completion.docKeysNamed("no such") == []

test "definitions of a source":
    source = """
        # adds two numbers
        # and more
        add = a, b(=2) -> a + b
        five = 5
        sq = (x -> x * x)
        none = -> 1
        xs = five.map: x -> x
        ys = f(x -> x)

        # not about Point

        class Point(x, y(=(1))):
            #. len: how far
            len = -> 1
            #. to(a, b): moves
            static to = a, b ->
                inner = q -> q
        mutable class P3(local x):
            extend Point(x, 1)
            var n = 0
        """
    found = completion.definitions(source)
    of = name -> found.defs[found.defs.find(d -> d.name == name)]
    assert of("add").sig == "(a, b(=2))"
    assert of("add").text == ["adds two numbers", "and more"]
    assert of("add").line == 3
    assert of("five").kind == "value"
    assert of("sq").sig == "(x)"
    assert of("none").kind == "function"
    assert of("none").sig == ""
    assert of("xs").kind == "value"
    assert of("ys").kind == "value"
    assert of("Point").kind == "class"
    assert of("Point").sig == "(x, y(=(1)))"
    assert of("Point").text == []
    assert of("len").owner == "Point"
    assert of("len").text == ["how far"]
    assert of("to").sig == "(a, b)"
    assert of("to").text == ["moves"]
    assert of("inner").owner == null
    assert completion.memberDefinition(found, "P3", "len").line == of("len").line
    assert completion.memberDefinition(found, "P3", "n").owner == "P3"
    assert completion.memberDefinition(found, "P3", "nope") == null
    assert of("xs").value == "five.map: x -> x"
    assert found.tops.has("five")
    assert not found.tops.has("len")
    assert completion.definitions("a, var b = f()\nc == 1\nd[1] = 2").tops == [|"a", "b"|]
