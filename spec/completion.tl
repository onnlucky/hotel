test "members":
    names = completion.membersOf(HashMap.new)
    assert names["set"] == "method"
    assert names["keys"] == "method"
    assert not names.has("+")
    fields = completion.membersOf({x=1, y=2})
    assert fields["x"] == "field"
    assert fields["y"] == "field"
    assert completion.memberNames(42).find("times")

test "user classes":
    Point = { this.x, this.y -> len = -> 0 }
    names = completion.membersOf(Point(1, 2))
    assert names["x"] == "field"
    assert names["len"] == "method"

test "names":
    assert completion.isIdent("HashMap")
    assert completion.isIdent("\$total")
    assert not completion.isIdent("1x")
    assert not completion.isIdent("a.b")
    assert completion.globalNames().find("HashMap")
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
