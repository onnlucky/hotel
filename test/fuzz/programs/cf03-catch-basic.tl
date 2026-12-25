safe = f ->
    catch: e -> return "caught $e"
    "ok $(f())"
print safe(-> 1)
print safe(-> throw "x")
print safe(-> throw 42)
print safe(-> throw [1, 2])
nested = n ->
    catch: e -> "outer($e)"
    inner = ->
        catch: e ->
            throw "re-$e" if n == 2
            "inner($e)"
        throw "boom" if n > 0
        "fine"
    r = inner()
    "r=$r"
print nested(0), nested(1), nested(2)
loopcatch = ->
    var out = []
    1.to(6): i ->
        catch: e ->
            out = out.add("e$i")
            continue
        throw "odd" if i % 2 == 1
        out = out.add(i)
    out.join(",")
print loopcatch()
stop = ->
    var out = []
    1.to(6): i ->
        catch: e ->
            out = out.add("stop$i")
            break
        throw "x" if i == 4
        out = out.add(i)
    out.join(",")
print stop()
ret = ->
    [1, 2, 3].each: i ->
        catch: e -> return "ret $e"
        throw i * 10 if i == 2
    "end"
print ret()
order = ->
    print "a"
    catch: e -> print "h", e; "val"
    print "b"
    throw "t"
    print "never"
print order()
