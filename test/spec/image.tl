# Image, pixels in memory (src/natives/image.rs)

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

test "Image.put rejects overflow and extreme dimensions without panicking":
    img = Image.new(2, 2)
    buf = Buffer.new(1, 2, 3, 4)
    assert try(img.put(buf, 0, 0, 1 << 32, 1 << 32), "err") == "err"
    assert try(img.put(buf, 0, 0, 1 << 62), "err") == "err"
    assert img.put(buf, 0, 0, 2, -5) == img
    assert img.put(buf, 1 << 62, 0, 1, 1) == img
