drawing = g -> json.parse(g.toJSON)

test "graphics records what is drawn":
    g = Graphics.new(200, 100)
    assert g.width == 200 and g.height == 100
    assert g.color("tomato").rectangle(10, 10, 50, 50).fill == g
    g.moveTo(1, 2).lineTo(3, 4).stroke(true)
    ops = drawing(g).ops
    assert ops.size == 6
    assert ops[2] == ["rectangle", 10, 10, 50, 50]
    assert ops[3] == ["fill", false]
    assert ops[6] == ["stroke", true]
    assert drawing(g).width == 200

test "graphics fills in defaults":
    g = Graphics.new(10)
    assert g.height == 10
    g.arc(5, 5, 2).scale(3).setLineWidth.setFont("serif", bold=true)
    ops = drawing(g).ops
    assert ops[1][1:5] == ["arc", 5, 5, 2, 0]
    assert ops[1][7] == false
    assert ops[2] == ["scale", 3, 3]
    assert ops[3] == ["setLineWidth", 2]
    assert ops[4] == ["setFont", "serif", 16, false, true]

test "graphics colors":
    g = Graphics.new(10, 10)
    g.color(1, 0, 0).color([0, 1, 0, 0.5]).color("#00f").color("#ffffff80").color("black")
    ops = drawing(g).ops
    assert ops[1] == ["color", 1, 0, 0, 1]
    assert ops[2] == ["color", 0, 1, 0, 0.5]
    assert ops[3] == ["color", 0, 0, 1, 1]
    assert ops[4][1:4] == ["color", 1, 1, 1]
    assert ops[5] == ["color", 0, 0, 0, 1]
    assert try(g.color("nope"), "failed") == "failed"
    assert try(g.moveTo("a", 1), "failed") == "failed"

test "graphics names":
    g = Graphics.new(10, 10)
    g.setLineCap(Graphics.round).setLineJoin("bevel").setFillRule(Graphics.even_odd).setOperator("add")
    assert drawing(g).ops.map(op -> op[2]) == ["round", "bevel", "even_odd", "add"]
    assert try(g.setLineCap("pointy"), "failed") == "failed"

test "graphics only draws, nothing reads back":
    g = Graphics.new(10, 10)
    assert try(g.measureText("x"), "none") == "none"
    assert try(g.fontSize, "none") == "none"

test "graphics json escapes text":
    g = Graphics.new(10, 10)
    g.fillText("a \"b\"\n</script>")
    assert drawing(g).ops[1] == ["fillText", "a \"b\"\n</script>"]
    assert g.toHTML.find("</script>\"") == null

test "graphics as it was":
    g = Graphics.new(10, 10)
    g.moveTo(1, 1)
    before = _mutable_version(g)
    g.lineTo(2, 2).stroke
    assert _mutable_version(g) == before + 2
    assert json.parse(g.toJSON(before)).ops.size == before

test "graphics undo":
    g = Graphics.new(10, 10)
    g.moveTo(1, 1)
    j = _journal_new()
    t = Task.new(journal=j)
    t.run(-> g.lineTo(2, 2).stroke)
    t.value
    assert drawing(g).ops.size == 3
    _journal_undo(j)
    assert drawing(g).ops.size == 1
    g.lineTo(5, 5)
    assert drawing(g).ops[2] == ["lineTo", 5, 5]

test "graphics read-only":
    g = Graphics.new(10, 10)
    t = Task.new(journal=_journal_new(readonly=true))
    t.run(-> g.fill)
    assert try(t.value, "refused") == "refused"
    assert drawing(g).ops.size == 0

test "image pixels":
    img = Image.new(3, 2)
    assert img.width == 3 and img.height == 2
    assert img.set(0, 0, "red") == img
    img.set(2, 1, [0, 0, 1]).set(1, 0, 0, 1, 0, 0.5).set(9, 9, "red").set(-1, 0, "red")
    d = img.data
    assert d.size == 24
    assert [d.readByte, d.readByte, d.readByte, d.readByte] == [255, 0, 0, 255]
    assert [d.readByte, d.readByte, d.readByte, d.readByte] == [0, 255, 0, 128]
    assert img.data.find(Buffer.new(0, 0, 255, 255)) == 21

test "image from data":
    img = Image.fromData(Buffer.new(10, 20, 30, 40, 50, 60), 2, 1, format="rgb")
    assert img.data.find(Buffer.new(10, 20, 30, 255, 40, 50, 60, 255)) == 1
    gray = Image.fromData(Buffer.new(7, 8), 1, 2, format="gray")
    assert gray.data.find(Buffer.new(7, 7, 7, 255, 8, 8, 8, 255)) == 1
    assert try(Image.fromData(Buffer.new(1, 2), 2, 2), "short") == "short"
    img.put(Buffer.new(1, 2, 3, 4), 1, 0)
    assert img.data.find(Buffer.new(1, 2, 3, 4)) == 5

test "image from grid":
    img = Image.fromGrid(["#.", ".#", "#"], ["#"="black", "."="white"])
    assert img.width == 2 and img.height == 3
    d = img.data
    assert d.find(Buffer.new(0, 0, 0, 255, 255, 255, 255, 255)) == 1
    # the missing character is transparent
    assert Image.fromGrid("ab\nc", ["a"="red"]).height == 2

test "image drawn as it was":
    img = Image.new(1, 1)
    img.set(0, 0, "red")
    g = Graphics.new(10, 10)
    g.image(img, 0, 0, 10, 10)
    img.set(0, 0, "blue")
    d = drawing(g)
    assert d.images.size == 1
    assert d.images[1].rgba == "/wAA/w=="
    assert d.ops[1][2].image == 0

test "image undo":
    img = Image.new(1, 1)
    j = _journal_new()
    t = Task.new(journal=j)
    t.run(-> img.set(0, 0, "white"))
    t.value
    assert img.data.find(Buffer.new(255, 255, 255, 255)) == 1
    _journal_undo(j)
    assert img.data.find(Buffer.new(0, 0, 0, 0)) == 1

test "image png":
    img = Image.new(2, 2, alpha=false)
    buf = Buffer.new
    img.writePNG(buf)
    assert buf.find(Buffer.new(137, 80, 78, 71, 13, 10, 26, 10)) == 1
    assert buf.find("IHDR") and buf.find("IDAT") and buf.find("IEND")
