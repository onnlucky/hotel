# tl without arguments and without a terminal runs its input as if it was typed in the repl

# what tl prints for this input, and its exit status
piping = input ->
    out, status = io.shell('printf "%s" "$0" | TL_MODULE_PATH="$1" "$2" 2>&1',
        input, Task.locals.cwd + "/../modules", system.exe, allowerror=true)
    return out, status

test "statements and their values":
    assert piping("print 1+1") == "2\n"
    assert piping("1 + 1\n") == "2\n"
    assert piping("x = 5\nx * 2\n\"a\"\nnull\n") == "10\na\n"
    assert piping("var n = 1\nn += 1\nprint n") == "2\n2\n"

test "statements of more lines":
    out = piping("sq = x ->\n    y = x * x\n    y\nif sq(3) > 3:\n    print \"big\"\nelse: print \"small\"\n")
    assert out == "big\n", out
    assert piping("  x = 1\n  x + 1\n") == "2\n"

test "nothing to run":
    ["", "\n", "# hi\n"].each: input ->
        out, status = piping(input)
        assert out == "" and status == 0, out

test "commands of the repl":
    out = piping("/doc List.map\n/quit\n5\n")
    assert out.find("List.map") and not out.find("5\n"), out

test "an error does not stop the rest, but shows in the exit status":
    out, status = piping("nope\n(1 +\nthrow \"no\"\n7\n")
    assert status == 1
    assert out.find("error: 'nope' is not known") and out.find("line 1: nope"), out
    assert out.find("line 2: (1 +"), out
    assert out.find("error: no\n  line 3: "), out
    assert out.endsWith("7\n"), out
    out, status = piping("1")
    assert status == 0

test "a function sees what is defined after it":
    assert piping("f = n -> g(n) + 1\ng = n -> h(n)\nh = n -> n * 2\nf(3)") == "7\n"
    assert piping("f = -> A(W)\nW = 2\nclass A(x)\nf()") == "A(x=2)\n"
    assert piping("f = -> gcd(4, 2)\ngcd = a, b -> 9\nf()") == "9\n"

test "a function that failed on a name works when that is defined":
    out = piping("f = -> g()\nf()\ng = -> 5\nf()\ng = -> 6\nf()")
    assert out.find("error: 'g' is not known") and out.endsWith("5\n5\n"), out

test "a function that was used keeps the globals it used":
    assert piping("f = -> gcd(4, 2)\nf()\ngcd = a, b -> 9\nf()") == "2\n2\n"
