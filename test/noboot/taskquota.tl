# task limits: a quota of calls (loop counts too), a time limit no handler can catch away, abort,
# and tasks taking turns every 10_000 calls
if = cond, block -> bool(cond, block, (->))()
errorOf = t ->
    catch: e -> return e.msg
    t.value
    return null
t = Task.new(1000)
t.run: loop: 1 + 1
out errorOf(t), "\n"
var n = 0
c = Task.new(1000)
c.run: loop: n += 1
out errorOf(c), " ", n, "\n"
var m = 0
w = Task.new(5000)
w.run(->
    each = k, block -> loop: block(k)
    each(1): x -> m += x
)
out errorOf(w), " ", m, "\n"
s = Task.new(time=0.1)
s.run: loop: 1 + 1
out errorOf(s), "\n"
h = Task.new(time=0.05)
h.run:
    catch: e -> loop: 1 + 1
    loop: 1 + 1
out errorOf(h), "\n"
a = !(loop: Task.yield)
Task.yield
a.abort
out errorOf(a), "\n"
bad = (catch: e -> e.msg
       Task.new(time=-1))
out bad, "\n"
var turns = 0
var last = 0
note = id -> if last != id: turns += 1; last = id
p = !(var i = 0; loop: (note(1); i += 1; if i > 30000: break))
q = !(var j = 0; loop: (note(2); j += 1; if j > 30000: break))
p.wait; q.wait
out "turns: ", turns, "\n"
