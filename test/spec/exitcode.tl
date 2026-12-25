# tl and the test runners tell with their exit status that something failed: make and CI go by that

TL = system.exe
MODULES = Task.locals.cwd + "/../modules"
DIR = io.shell("mktemp -d").trim

# the exit status of tl running code, and what it printed
running = code ->
    io.File("$DIR/script.tl").write(code)
    out, status = io.shell('TL_MODULE_PATH="$0" "$1" "$2" 2>&1', MODULES, TL, "$DIR/script.tl", allowerror=true)
    return status, out

# the exit status of the spec runner on one spec, and what it printed
speccing = code, name(="it") ->
    io.mkdir("$DIR/spec", parents=true)
    io.File("$DIR/spec/it.tl").write(code)
    out, status = io.shell('cd "$0" && TL_MODULE_PATH="$1" "$2" "$3" "$4" 2>&1',
        DIR, MODULES, TL, Task.locals.cwd + "/runspec.tl", name, allowerror=true)
    return status, out

test "a script":
    assert running("1 + 1") == 0
    assert running("throw \"no\"") == 1
    assert running("x = (1 +") == 1

test "a script with a task that failed":
    # nobody can ask for its result, or nobody did
    assert running("!(throw \"no\")") == 1
    assert running("t = !(throw \"no\")") == 1
    # somebody got the error, or it was aborted
    assert running("t = !(throw \"no\")\ntry(t.value)") == 0
    assert running("t = !Task.sleep(5)\nTask.yield\nt.abort") == 0
    # a status the script set itself stays
    assert running("_set_exitcode(3)\n!(throw \"no\")") == 3
    assert running("!(throw \"no\")\nTask.sleep(0.02)\n_set_exitcode(3)") == 3

test "a script that waits for ever":
    status, out = running("q = Queue.new; q.get")
    assert status == 1, out
    assert out.find("deadlock"), out

test "options":
    asking = option -> (out, status = io.shell('"$0" "$1" 2>&1', TL, option, allowerror=true); [out, status])
    ["--help", "-h"].each: option ->
        res = asking(option)
        assert res[2] == 0 and res[1].startsWith("usage: tl ") and res[1].find("--editor"), res
    assert asking("--version")[1].startsWith("hotel ")
    res = asking("--nope")
    assert res[2] == 1 and res[1].find("unknown option --nope, see tl --help"), res

test "a boot that fails":
    out, status = io.shell('TL_MODULE_PATH="$0" "$1" "$2" 2>&1', "$DIR/nothing", TL, "$DIR/script.tl", allowerror=true)
    assert status == 1, out

test "the spec runner":
    assert speccing("test \"a\": assert true") == 0
    assert speccing("test \"a\": assert false") == 1
    assert speccing("test \"a\": assert true\ntest \"b\": throw \"no\"") == 1

test "the spec runner, on a spec that does not run":
    assert speccing("x = (1 +") == 1
    assert speccing("test \"a\": assert true\nthrow \"no\"") == 1
    assert speccing("", "missing") == 1

io.shell('rm -r "$0"', DIR)
