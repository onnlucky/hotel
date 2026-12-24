_results = List.mutable
var $_test = null

starttest = title ->
    $_test = title

endtest = ->
    title = $_test
    pass = _results.count(r -> r.pass) # (filter would drop the failed ones from _results)
    total = _results.size
    _results.each: r ->
        if not r.pass: print "FAIL:", r.name, r.msg
        if r.pass: print "pass:", r.name
    print "pass: $pass (of $total) for '$title'"
    _results.clear
    $_test = null
    return pass, total

test = title ->
    old = $_test
    name = { not old }: starttest(title)
           {         }: "$old - $title"
    $_test = name
    (
        catch: e ->
            msg = try(e.toString, try(e.msg), e)
            _results.add({pass=false,{name,msg}})
        size = _results.size
        args.block.call
        if _results.size == size: # no sub tests were done, assuming this was the test
            _results.add({pass=true, {name}})
    )
    $_test = old
    if not old: endtest()

env = Env.current

var $pass = 0
var $total = 0
runtest = file ->
    starttest(file[:-4])
    (
        # a spec that does not run (to its end) is a failed test
        catch: e -> _results.add({pass=false, name="$(file[:-4]) - running the spec", msg=try(e.toString, e)})
        io.File("spec/$file").readString.eval(env)
    )
    starttest(file[:-4])
    p, t = endtest()
    $pass += p
    $total += t

if args.size == 0:
    io.Path("spec").each: n ->
        if not n.endsWith(".tl"): continue
        runtest(n)
if args.size > 0:
    args.each: n ->
        runtest(n + ".tl")

percent = { $total == 0 }: 0
          {             }: $pass / $total * 100
percent = { percent >= 100       }: 100
          { percent.round == 100 }: 99
          {                      }: percent.round
print "specification: $percent% pass (total: $($total) failed: $($total - $pass))"
_set_exitcode(1) if $pass < $total or $total == 0
