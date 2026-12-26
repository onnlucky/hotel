# the live editor's server, asked to run scripts as its page does (POST /run)

DIR = io.shell("mktemp -d").trim
FILE = "$DIR/script.tl"
io.File(FILE).write("")
MODULES = Task.locals.cwd + "/../modules"
# it takes the first free port from the one asked for, and prints that
PID = io.shell('TL_MODULE_PATH="$0" "$1" "$0/live/server.tl" "$2" 8400 > "$3/out" 2>&1 & echo $!',
    MODULES, system.exe, FILE, DIR).trim
var port = null
200.times:
    m = Regex("localhost:([0-9]+)/").match(io.File("$DIR/out").readString)
    if m: port = m[1]; break
    Task.sleep(0.05)

# what the page gets for a request
run = req ->
    res, _ = http.send("POST", "http://127.0.0.1:$port/run", json.toString(req), contentType="application/json")
    res

# the values the page shows, one per statement, for a script
shows = source, mode(="all") -> run({source=source, mode=mode}).results.map(r -> r.value).toList

SCRIPT = """
    f = n ->
        g(n) + 1
    g = n -> n * 2
    f(3)
    """

test "functions that call each other":
    even = "even = n -> n == 0 or odd(n - 1)\nodd = n -> n != 0 and even(n - 1)\neven(10)"
    assert shows(even, "restart")[3] == "true"

test "a function calls one defined below it, also after edits":
    assert shows(SCRIPT, "restart")[3] == "7"
    assert shows(SCRIPT.replace("* 2", "* 10"))[3] == "31"
    assert shows(SCRIPT.replace("g = ", "h = "))[3] == "'g' is not known"
    assert shows(SCRIPT)[3] == "7"

test "a name below hides the global with that name":
    assert shows("f = -> gcd(4, 2)\ngcd = a, b -> 9\nf()", "restart")[3] == "9"

test "a value and a class defined below":
    assert shows("f = -> C(W)\nW = 21\nclass C(x)\nf()", "restart")[4] == "C(x=21)"

test "as in a file, a function sees no names defined after its first use":
    used = "f = n -> g(n)\nfs = [f]\ng = n -> n\nfs[1](5)"
    assert shows(used, "restart")[4] == "'g' is not known"

test "an error in the first statement shows there, and the rest runs":
    ["foo", "null + 1", "throw \"a\""].each: first ->
        all = shows("$first\nx = 1\nx + 1", "restart")
        assert all.size == 3 and all[3] == "2", first
    assert shows("foo", "restart") == ["'foo' is not known"]
    assert shows("assert 1 == 2", "restart") == ["✗ 1 == 2"]
    assert shows("# hi\nfoo\ny = 2", "restart") == ["'foo' is not known", "2"]

test "the first statement runs again once its error is gone":
    assert shows("f = foo\ng = 2\ng", "restart")[1] == "'foo' is not known"
    assert shows("f = -> g\ng = 2\nf()")[3] == "2"
    assert shows("foo\ng = 2\nf()")[3] == "'f' is not known"

test "an error of the compiler names the line in the script, also when that moved":
    code = "var n = 0\ntotal = 0\n\n[1, 2].each: x ->\n    n += x\n    total += x"
    assert shows(code, "restart")[3].startsWith("cannot change 'total' on line 6:")
    assert shows(code.replace("\n\n", "\n\n\n\n"))[3].startsWith("cannot change 'total' on line 8:")
    assert shows(code.replace("\n\n", "\n"))[3].startsWith("cannot change 'total' on line 5:")
    assert shows("total = 0\ntotal += 5", "restart")[2].startsWith("cannot change 'total' on line 2:")
    # not a line that a script says something about
    assert shows("\n\nthrow \"bad on line 1\"", "restart") == ["bad on line 1"]

test "an error of the compiler names the line in the script in focus too":
    code = "total = 0\nf = x ->\n    y = x\n    y + 1\n\ntotal += 5\nf(3)"
    b = run({source=code, mode="restart"}).traced.bodies[1]
    focus = mode, source, changes -> run({source=source, mode=mode, changes=changes, path=[[b.id, 1]], body=b.id, line=b.line, col=b.col})
    res = focus("focus", code, null)
    assert res.focus.value == "4"
    assert res.results[3].value.startsWith("cannot change 'total' on line 6:")
    at = code.find("y = x") - 1
    wrong = focus("focusEdit", code.replace("y = x", "total += x"), [at, [5, "total += x"], code.size - at - 5])
    assert wrong.focus.value.startsWith("cannot change 'total' on line 3:")
    run({source=code, mode="all"})

test "values inside a function show the names its patterns and ..rest took apart":
    r = run({source="f = [a, {{x, d(=7)}}], ..more ->\n    b, [c, e(=8)] = a, more\n    c\nf([1, {x=2}], 3)", mode="restart"})
    assert r.results[2].value == "3"
    text = json.toString(r)
    ["a", "x", "d", "more", "b", "c", "e"].each: name -> assert text.find("\"name\":\"$name\""), name

test "what another language writes gets a hint":
    assert shows("f(...xs)", "restart")[1].startsWith("parse error: did you mean `..`?")

test "guards below each other are one statement":
    code = "x = 5\n{ x == 1 }: \"one\"\n{ x == 5 }: \"five\"\n{        }: \"many\"\nx + 1"
    assert shows(code, "restart") == ["5", "\"five\"", "6"]
    assert shows(code.replace("x = 5", "x = 2")) == ["2", "\"many\"", "3"]

test "a var of a statement above can be set in a condition, a new name can not":
    assert shows("var n = 3\nif (n = 5): n\nn", "restart") == ["3", "5", "5"]
    assert shows("n = 3\nif (n = 5): n", "restart")[2] == "did you mean `==` on line 2? An assignment in ( ) can only set a var, 'n' is a new name"

test "a parse error says what is wrong in the words of the command line":
    assert shows("x = )", "restart") == ["parse error: expected a value"]
    assert shows("x 3 = 4", "restart") == ["parse error: unexpected `=`"]
    assert shows("x = 1 +", "restart") == ["parse error: missing a value"]
    assert shows("x = (1", "restart") == ["parse error: missing `)`?"]

test "an undefined says why there is no value, and where it came from":
    code = "xs = [1, 2]\nf = i ->\n    v = xs[i]\n    v\ny = f(0)\ny\nxs[0] or 4\nundefined"
    res = run({source=code, mode="restart"})
    rs = res.results
    why = "no index 0, a list starts at 1"
    assert rs.map(r -> r.value)[3:] == ["undefined", "undefined", "4", "undefined"]
    assert rs.map(r -> r.cause)[3:] == [why, why, null, null]
    assert rs.map(r -> r.errVal)[3:] == [true, true, false, false]
    # in the function too, for its overlay
    values = res.traced.runs[1].runs[1].values
    assert values.filter(v -> v.line == 3).map(v -> v.cause) == [why]
    # and when a name in it is hovered
    hovered = http.send("POST", "http://127.0.0.1:$port/value", json.toString({id=values.filter(v -> v.line == 3)[1].id}), contentType="application/json")
    assert hovered.value == "undefined" and hovered.cause == why
    error = id -> http.send("POST", "http://127.0.0.1:$port/error", json.toString({id=id, source=code}), contentType="application/json")
    e = error(rs[4].id)
    assert e.value == "undefined: " + why and e.undef
    # from the call to the line that made it
    assert e.stack.filter(f -> f.inFile).map(f -> f.line) == [3, 5]
    assert shows("xs = [1]\nassert xs[3]", "restart")[2] == "✗ undefined: no index 3, the list has 1 element"

io.shell('kill "$0"; rm -r "$1"', PID, DIR)
