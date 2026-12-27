# Canvas on the Rust VM, with a host that keeps what is drawn as text (see natives/canvas.rs):
# test/runspec.sh canvas

# run f in a task with journal j
inJournal = j, f ->
    t = Task.new(journal=j)
    t.run(f)
    t.value

test "canvas draws":
    c = Canvas.new(100, 50)
    assert c.width == 100 and c.height == 50
    assert "$c" == "<Canvas 100x50>"
    c.fillStyle = "red"
    assert c.fillRect(0, 0, 10, 10) == c
    c.beginPath; c.arc(5, 5, 2, 0, 3.5, true); c.fill
    assert c.fillStyle == "red"
    assert _canvas_log(c) == ["fillStyle = \"red\"", "fillRect(0, 0, 10, 10)", "beginPath()", "arc(5, 5, 2, 0, 3.5, true)", "fill()", "? fillStyle"]

test "canvas reads":
    c = Canvas(20, 20)
    assert c.measureText("hi").width == 20
    img = c.getImageData(0, 0, 2, 3)
    assert img.width == 2 and img.height == 3
    c.putImageData(img, 1, 1)
    c.drawImage(img, 0, 0, 4, 6)
    assert _canvas_log(c)[-1] == "drawImage(<Image 2x3>, 0, 0, 4, 6)"

test "canvas sizes":
    c = Canvas.new
    assert c.width == 300 and c.height == 150
    c.width = 40
    assert c.width == 40
    assert _canvas_log(c) == ["width = 40"]

test "canvas paths, gradients and patterns":
    c = Canvas.new(10, 10)
    p = Path2D.new.moveTo(0, 0).lineTo(5, 5)
    p.closePath
    c.stroke(p)
    g = c.createLinearGradient(0, 0, 10, 0)
    g.addColorStop(0, "red").addColorStop(1, "blue")
    c.fillStyle = g
    c.fillStyle = c.createPattern(Image.new(1, 1), "repeat")
    c.fill(Path2D("M 0 0 L 1 1"), "evenodd")
    assert _canvas_log(c) == ["stroke(Path2D(moveTo(0, 0) lineTo(5, 5) closePath()))", "fillStyle = linearGradient(0, 0, 10, 0; 0 \"red\", 1 \"blue\")", "fillStyle = Pattern(<Image 1x1>, \"repeat\")", "fill(Path2D(svg(\"M 0 0 L 1 1\")), \"evenodd\")"]

test "canvas errors":
    c = Canvas.new(10, 10)
    assert try(c.fillRect(1), "x") == "x"
    assert try(c.nope, "x") == "x"
    assert try(c.fillRect(1, 2, 3, [a=1]), "x") == "x"
    assert try(Canvas.new(0, 10), "x") == "x"
    assert try(Canvas.new(16384, 16384), "x") == "x"
    c.width = 16384
    assert try((c.height = 16384), "x") == "x"
    c.width = 10
    c.fillStyle = "blue"

test "canvas does not draw twice what ran again":
    c = Canvas.new(10, 10)
    j1 = _journal_new()
    inJournal(j1, -> c.fillRect(0, 0, 1, 1); c.measureText("abc"))
    j2 = _journal_new()
    inJournal(j2, -> c.fillRect(1, 1, 1, 1))
    assert _canvas_log(c).size == 3
    # the second statement runs again: drawn before, not again
    _journal_undo(j2)
    inJournal(_journal_new(), -> c.fillRect(1, 1, 1, 1))
    assert _canvas_log(c).size == 3
    # both run again; what measureText gave is given again
    _journal_undo(j1)
    w = inJournal(_journal_new(), -> c.fillRect(0, 0, 1, 1); c.measureText("abc").width)
    assert w == 30
    assert _canvas_log(c).size == 3
    assert _canvas_history(c) == 3

test "canvas forks when it runs differently":
    c = Canvas.new(10, 10)
    j1 = _journal_new()
    inJournal(j1, -> c.fillRect(0, 0, 1, 1))
    j2 = _journal_new()
    inJournal(j2, -> c.fillRect(1, 1, 1, 1); c.fillRect(2, 2, 1, 1))
    _journal_undo(j2)
    inJournal(_journal_new(), -> c.fillRect(1, 1, 1, 1); c.fillRect(5, 5, 1, 1))
    assert _canvas_log(c) == ["fillRect(0, 0, 1, 1)", "fillRect(1, 1, 1, 1)", "fillRect(2, 2, 1, 1)", "reset(10, 10)", "fillRect(0, 0, 1, 1)", "fillRect(1, 1, 1, 1)", "fillRect(5, 5, 1, 1)"]
    assert _canvas_history(c) == 3

test "canvas settles where the run ended":
    c = Canvas.new(10, 10)
    j1 = _journal_new()
    inJournal(j1, -> c.fillRect(0, 0, 1, 1))
    j2 = _journal_new()
    inJournal(j2, -> c.fillRect(1, 1, 1, 1))
    _journal_undo(j2)
    _canvas_settle()
    assert _canvas_log(c)[-2:] == ["reset(10, 10)", "fillRect(0, 0, 1, 1)"]
    assert _canvas_history(c) == 1
    # settled, nothing changes
    n = _canvas_log(c).size
    _canvas_settle()
    assert _canvas_log(c).size == n

test "canvas gives up its history past the limit":
    c = Canvas.new(10, 10)
    j = _journal_new()
    inJournal(j, -> 1001.times: c.lineTo(1, 1))
    assert _canvas_history(c) == null
    _journal_undo(j)
    inJournal(_journal_new(), -> c.lineTo(1, 1))
    assert _canvas_log(c).size == 1002

test "canvas in a read-only journal":
    c = Canvas.new(10, 10)
    c.fillStyle = "red"
    t = Task.new(journal=_journal_new(readonly=true))
    t.run(-> c.fillRect(0, 0, 1, 1))
    assert try(t.value, "refused") == "refused"
    # reading looks at the canvas as it is
    t2 = Task.new(journal=_journal_new(readonly=true))
    t2.run(-> c.fillStyle)
    assert t2.value == "red"

test "path undo":
    p = Path2D.new
    j = _journal_new()
    inJournal(j, -> p.lineTo(1, 1))
    assert "$p" == "<Path2D 1>"
    _journal_undo(j)
    assert "$p" == "<Path2D 0>"
