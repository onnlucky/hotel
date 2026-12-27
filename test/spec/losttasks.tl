# the error of a task that nobody can ask for its result any more is printed

# what a script prints, without the lines that show where
printed = script ->
    path = "/tmp/tl-losttasks-spec-$(_unique()).tl"
    io.File(path).write("fail = x -> throw \"boom $$x\"\n" + script)
    out = io.run(system.exe, path, allowerror=true)
    io.Path(path).unlink
    out.split("\n", keepempty=false).filter(l -> not l.startsWith("  "))

test "as soon as it failed, when nothing refers to the task":
    assert printed("!fail(1)\nTask.sleep(0.02)\nprint \"after\"") == ["error in a task: boom 1", "after"]
    assert printed("!(throw Error(\"e\"))\nTask.sleep(0.02)\nprint \"after\"") == ["error in a task: e", "after"]
    # an error thrown in a handler, whose stack has the first one
    script = "!(\n    catch: e -> throw \"again: $$e\"\n    fail(1)\n)\nTask.sleep(0.02)\nprint \"after\""
    assert printed(script) == ["error in a task: again: boom 1", "after"]

test "at the end of the program, when somebody could still ask":
    assert printed("t = !fail(1)\nTask.sleep(0.02)\nprint \"after\"") == ["after", "error in a task: boom 1"]

test "not when somebody got the error":
    assert printed("t = !fail(1)\nprint try(t.value, \"caught\")") == ["caught"]
    assert printed("t = !fail(1)\nTask.sleep(0.02)\nprint try(t.value, \"caught\")") == ["caught"]
    assert printed("t = !fail(1)\nTask.sleep(0.02)\nprint t.result") == ["boom 1"]
    assert printed("print try(Task.waitAll(!fail(1), !2), \"caught\")") == ["caught"]
    # the error goes on in the one that waits
    assert printed("t = !fail(1)\nt.value") == ["error: boom 1"]

test "not when it was aborted":
    assert printed("t = !(loop: Task.yield)\nTask.yield\nt.abort\nTask.sleep(0.02)\nprint \"end\"") == ["end"]
    assert printed("t = !Task.sleep(5)\nTask.yield\nt.abort\nprint \"end\"") == ["end"]

test "a value with a toString that throws":
    script = "class Bad(x): toString = -> throw \"no text\"\n!(throw Bad(1))\nTask.sleep(0.02)\nprint \"after\""
    lines = printed(script)
    assert lines.size == 2 and lines[1].startsWith("error in a task: <Bad@") and lines[2] == "after"

test "many of them, each once":
    lines = printed("List.fill(500): i -> !fail(i)\nTask.sleep(0.05)\nnull")
    assert lines.size == 500 and lines.toSet.size == 500

test "a stream nobody refers to any more, with bytes that buffer held back":
    path = "/tmp/tl-loststream-spec-$(_unique())"
    script = "f = io.File(\"$path\").open(create=true)\n"
    # in a function, a list, a cycle, and still there at the end
    lines = printed("save = ->\n    $(script)    f.buffer; f.write(\"hello\")\n    null\nsave()\nTask.sleep(0.02)\nprint \"after\"")
    assert lines.size == 2 and lines[1].find("5 bytes") and lines[1].find(":4") and lines[2] == "after", lines
    lines = printed("xs = List.mutable\nadd = ->\n    $(script)    f.buffer; f.write(\"hello\")\n    xs.add(f); null\nadd()\nTask.sleep(0.02)\nprint \"one\"\nxs.clear\nTask.sleep(0.02)\nprint \"two\"")
    assert lines.size == 3 and lines[1] == "one" and lines[2].find("5 bytes") and lines[3] == "two", lines
    lines = printed("$(script)f.buffer; f.write(\"hello\")\nprint \"after\"")
    assert lines.size == 2 and lines[1] == "after" and lines[2].find("5 bytes"), lines
    # nothing lost: sent, dropped on purpose, or nothing written
    ["f.flush", "f.close", "f.writeclose", "f.abort"].each: end ->
        assert printed("(->\n    $(script)    f.buffer; f.write(\"hello\")\n    $end\n    null)()\nTask.sleep(0.02)\nprint \"after\"") == ["after"]
    assert printed("(->\n    $(script)    f.buffer\n    null)()\nprint \"after\"") == ["after"]
    assert printed("(->\n    $(script)    f.write(\"hello\")\n    null)()\nprint \"after\"") == ["after"]
    io.Path(path).unlink
