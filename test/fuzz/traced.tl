# runs a program as the live editor does: every body traced, in a journal, undone afterwards.
# traced.tl FILE prints what the program prints (TRACED=1 gen.py uses it)
source = io.File(args[1]).readString
m = compiler.load(source, _env)
_module_codes(m.module).each: c, at ->
    n = c[3]
    points = 1.to(n)
    _code_trace(c[1], at, points, points.map(i -> i % 2 + 1), points, null, null)
trace = _trace_new()
journal = _journal_new()
t = Task.new(trace=trace, journal=journal)
t.run: m.frame.run
bad = ( ->
    catch: e -> return "error: " + if(isObject(e) and isDefined(e?msg), e.msg, e)
    t.value
    null)()
# look at all values it kept, and put back what it changed
_trace_runs(trace).each: k, v -> repr(v)
_trace_stop(trace)
_journal_undo(journal)
print bad if bad
_set_exitcode(1) if bad
null
