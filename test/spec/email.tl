# email.send input validation and CLI option-injection protection (modules/email.tl)

errOf = fn ->
    catch: e -> return e.msg
    fn()
    return null

test "email.send rejects flag injection and header CRLF injection":
    # leading '-' in any address would be interpreted as a mail(1) option flag
    e1 = errOf(-> email.send("hi", "body", to="-Ssendmail=/bin/sh"))
    assert e1 and e1.find("invalid"), "expected invalid address error for to='-S...', got: $e1"

    e2 = errOf(-> email.send("hi", "body", to="ok@example.com", from="-Sfoo"))
    assert e2 and e2.find("invalid"), "expected invalid address error for from='-S...', got: $e2"

    e3 = errOf(-> email.send("hi", "body", to="ok@example.com", cc="-v"))
    assert e3 and e3.find("invalid"), "expected invalid address error for cc='-v', got: $e3"

    e4 = errOf(-> email.send("hi", "body", to="ok@example.com", bcc="-q"))
    assert e4 and e4.find("invalid"), "expected invalid address error for bcc='-q', got: $e4"

    # CR/LF in subject or addresses allows header injection
    e5 = errOf(-> email.send("hi\r\nBcc: evil@example.com", "body", to="ok@example.com"))
    assert e5 and e5.find("invalid"), "expected invalid subject error for CRLF, got: $e5"

    e6 = errOf(-> email.send("hi", "body", to="ok@example.com\nBcc: evil@example.com"))
    assert e6 and e6.find("invalid"), "expected invalid address error for newline, got: $e6"

test "email.send separates options from recipients with --":
    dir = io.shell("mktemp -d").trim
    stub = io.File("$dir/mail")
    stub.write("#!/bin/sh\nprintf '%s\\n' \"\$@\" > \"$dir/argv\"\ncat > \"$dir/body\"\n")
    io.shell('chmod +x "$0"', "$dir/mail")
    tl = system.exe
    mods = Task.locals.cwd + "/../modules"
    io.File("$dir/run.tl").write('email.send("Hello", "Body text", to=["a@example.com", "b@example.com"], from="me@example.com")\n')
    out, status = io.shell('PATH="$0:$PATH" TL_MODULE_PATH="$1" "$2" "$3" 2>&1', dir, mods, tl, "$dir/run.tl", allowerror=true)
    argv = try(io.File("$dir/argv").readString.trim.split("\n"), [])
    body = try(io.File("$dir/body").readString, "")
    io.shell('rm -rf "$0"', dir)
    assert status == 0, "stub mail failed: $out"
    assert argv.has("--"), "mail command missing '--' separator: $argv"
    sep = argv.indexOf("--")
    assert argv[sep + 1:] == ["a@example.com", "b@example.com"], "recipients after '--' wrong: $argv"
    assert body == "Body text", "body mismatch: $body"
