# modules/Persist.tl: a store that writes each change as a line of its file

name = "/tmp/tl-persist-spec-$(_unique())"
# without the warnings about lines that are broken on purpose
quiet = &work -> (!(log.setTaskLevel("ERROR"); work())).value

# what goes wrong when a store with this in its file is opened, changed, and opened again, or null
reopened = text ->
    catch: e -> return "$e"
    io.File(name).write(text)
    db = Persist.new(name)
    assert db.Object.get("user").name == "Ann"
    db.Object.get("user").city = "Delft"
    db.close
    db = Persist.new(name)
    user = db.Object.get("user")
    assert user.name == "Ann" and user.city == "Delft"
    db.close
    null

test "a store cut off in its last line keeps what came before, and what is stored after":
    io.File(name).write("") # of an earlier run
    db = Persist.new(name)
    user = db.Object.get("user")
    user.name = "Ann"
    before = io.File(name).readString
    user.visits = 12
    db.close
    whole = io.File(name).readString
    last = whole[before.size + 1:-2]
    assert reopened(before) == null and reopened(whole) == null

    # as a crash or a full disk leaves it: a part of the last line, without its new line
    failed = quiet(1.to(last.size).filter(n -> reopened(before + last[:n])))
    io.Path(name).unlink
    assert failed == [], "cut after this many characters of: $last"

test "a store skips the lines it cannot read, and leaves them in its file":
    io.File(name).write("")
    db = Persist.new(name)
    user = db.Object.get("user")
    user.name = "Ann"
    user.text = "two\nlines"
    user.nothing = null
    list = db.List.get("list")
    list.add(1)
    db.close
    good = io.File(name).readString.split("\n", keepempty=false)
    # not a record; two on one line; one for an object that is not there; no text; and a value
    bad = ["{id=\"user\"{id=", good[2] + good[2], "{id=\"other\",k=\"a\",set=true,v=1}", Bytes(0xFF, 0), "12", ""]
    io.File(name).write([good[1:2], bad, good[3:]].flatten.map(l -> Bytes(l, "\n")))
    db = quiet(Persist.new(name))
    user = db.Object.get("user")
    assert user.name == "Ann" and user.text == "two\nlines" and user.nothing == null
    db.List.get("list").add(2)
    db.close
    db = quiet(Persist.new(name))
    assert db.List.get("list").size == 2
    db.close
    # an editor can have changed how lines end
    io.File(name).write(good.join("\r\n"))
    db = Persist.new(name)
    assert db.Object.get("user").text == "two\nlines" and db.List.get("list").size == 1
    db.close
    assert io.File(name).read == Bytes(good.join("\r\n"))
    io.Path(name).unlink

HEADER = "{persist=true,version=1}\n"

test "a store tells about the first line it skips":
    script = "$name.tl"
    io.File(script).write("Persist.new(args[1]).close; null")
    opened = text ->
        io.File(name).write(HEADER + text)
        io.run(system.exe, script, name)
    good = "{id=\"user\",new=\"Object\"}\n"
    assert opened(good) == ""
    assert opened(good + "\n" + good) == ""
    one = opened(good + "{id=\"user\"")
    assert one.find("$name:3") and one.find("{id=") and not one.find("more"), one
    three = opened("oops\n" + good + "oops\noops\n" + good)
    assert three.find("$name:2") and three.find("2 more") and not three.find("$name:4"), three
    [script, name].each: f -> io.Path(f).unlink

test "a store starts with a line that says what it is":
    io.File(name).write("")
    Persist.new(name).close
    assert io.File(name).readString == HEADER
    2.times:
        db = Persist.new(name)
        db.Object.get("user").name = "Ann"
        db.close
    text = io.File(name).readString
    assert text.startsWith(HEADER) and text.split("persist").size == 2, text
    # only its new line is missing
    io.File(name).write(HEADER.trim)
    db = Persist.new(name)
    db.Object.get("user").name = "Ann"
    db.close
    db = Persist.new(name)
    assert db.Object.get("user").name == "Ann"
    db.close
    io.Path(name).unlink

test "a file that does not start with a good header is refused, and stays as it is":
    refused = text ->
        io.File(name).write(text)
        catch: e -> return if(io.File(name).readString == text, "$e", "changed")
        Persist.new(name).close
        "opened"
    good = "{id=\"user\",new=\"Object\"}\n"
    # something else; no header; a broken one, also with good lines after it; and one that is not on the first line
    texts = ["some notes\nand more\n", "x", "\n", "[1, 2]\n", "{a=1}\n", good, HEADER[2:] + good, good + HEADER, "\n" + HEADER]
    cut = 1.to(HEADER.size - 2).map(n -> HEADER[:n])
    all = texts + cut + cut.map(part -> part + "\n" + good)
    bad = all.filter(text -> not refused(text).find("not a Persist store"))
    assert bad == []
    assert refused("{persist=true,version=2}\n" + good).find("version 2")
    io.Path(name).unlink
