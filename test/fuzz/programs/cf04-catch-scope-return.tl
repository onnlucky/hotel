f = x ->
    v = (
        catch: e -> return "h:$e"
        if x == 1: throw "one"
        if x == 2: return "two"
        "v$x"
    )
    w = (
        catch: e -> "w:$e"
        throw v if x == 3
        v.upper
    )
    "$v/$w"
1.to(4): i -> print f(i)
g = xs ->
    var total = 0
    xs.each: x ->
        n = (catch: e -> return 0
             if x < 0: throw "neg"
             x * 2)
        total += n
    total
print g([1, -2, 3]), g([]), g([-1])
h = ->
    catch: e -> "got $e"
    x = (throw "in scope")
    print "not here", x
print h()
rec = n ->
    catch: e -> throw e + n
    throw 100 if n == 0
    rec(n - 1)
print try(rec(5), "failed")
r = (catch: e -> return e; rec(10))
print r
r2 = (catch: e -> return e
      rec(10))
print r2
