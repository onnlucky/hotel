# tasks write, buffer and flush on one stream while another closes it: each write that did not throw has to
# arrive, once, whole and in the order of its task. Arguments: the first seed, and how many
from = Number(args.get(1, 1))
many = Number(args.get(2, 60))
srv = io.Socket.listen(null, host="127.0.0.1")

round = seed ->
    _random_seed(seed)
    other = !srv.accept
    out = io.Socket.open("127.0.0.1", srv.port)
    conn = other.value
    slow = random(3) == 1
    reader = !(
        if slow: Task.sleep(0.02)
        conn.readString
    )
    done = List.mutable
    work = id ->
        1.to(8): n ->
            size = { random(3) == 1 }: random(400_000)
                   {                }: random(20)
            text = "<$id:$n:" + "x".times(size) + ">"
            act = random(8)
            if act == 1: out.buffer
            if act == 2: try(out.flush, null)
            if act == 3: Task.sleep(random(3) / 1000)
            if act == 4: Task.yield
            if try((out.write(text); true), false): done.add([id, n, text])
    tasks = List.fill(4): id -> !work(id)
    Task.sleep(random(12) / 1000)
    if random(2) == 1: out.buffer
    if try((out.write("<9:1:end>"); true), false): done.add([9, 1, "<9:1:end>"])
    if random(2) == 1: out.close
    else: out.writeclose
    Task.waitAll(tasks)
    if not out.file.isClosed: out.close
    got = reader.value
    conn.close
    last = Map.mutable(default=0)
    done.each: d ->
        at = got.find(d[3])
        if not at: print "seed $seed: lost", d[1], d[2], d[3].size; continue
        if got.find(d[3], at + 1): print "seed $seed: twice", d[1], d[2]
        if at <= last[d[1]]: print "seed $seed: order", d[1], d[2]
        last[d[1]] = at
    done.size

total = from.to(from + many - 1).map(seed -> round(seed)).sum
print "ok" if total > many
