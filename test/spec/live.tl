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

# the values the page shows, one per statement, for a script
shows = source, mode(="all") ->
    body = json.toString({source=source, mode=mode})
    res, _ = http.send("POST", "http://127.0.0.1:$port/run", body, contentType="application/json")
    res.results.map(r -> r.value).toList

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

io.shell('kill "$0"; rm -r "$1"', PID, DIR)
