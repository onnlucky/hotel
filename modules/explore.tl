#. module: test concurrent code by running it in every order its tasks could take

# Runs a block repeatedly under a controlled #Scheduler, undoing external mutations with a #Journal
# between runs, and explores all non-equivalent task interleavings and random(n) choices using
# Dynamic Partial Order Reduction (DPOR) with sleep sets.

# Assign stable 1-based birth IDs to tasks and locks within a single replay.
mutable class IdTable():
    var map = Map.mutable()
    var rev = List.mutable()
    var next = 0
    id = obj ->
        existing = map[obj]
        if existing != undefined: return existing
        next += 1
        map[obj] = next
        rev.add(obj)
        next
    has = obj -> map.has(obj)
    get = n -> rev[n]

# Fast-forward all ready tasks whose pending action is purely local ("start", "ready", "yield").
# Returns err (if any task threw), released (tid -> MutableSet of released lockIds), spawned
# (childTid -> parentTid), and waited (tid -> MutableSet of taskIds waited on).
fastForward = sched, tids, lids, held, allTasks, yieldIsChoice ->
    var err = null
    var released = Map.mutable()
    var spawned = Map.mutable()
    var waited = Map.mutable()
    loop:
        ready = sched.ready
        ready.each: t ->
            tid = tids.id(t)
            if not allTasks.has(tid): allTasks[tid] = t
        var local = null
        ready.each: t ->
            if local == null:
                p = sched.pending(t)
                if p != null and (p.kind == "start" or p.kind == "ready" or (p.kind == "yield" and not yieldIsChoice)):
                    local = t
        if local == null: break
        tid = tids.id(local)
        before = held.get(tid, null)
        r = sched.step(local)
        # Register any tasks spawned by this local step
        sched.ready.each: nt ->
            if not tids.has(nt):
                ntid = tids.id(nt)
                allTasks[ntid] = nt
                spawned[ntid] = tid
        if r.event == "wait" and r.target != null and tids.has(r.target):
            wtid = tids.id(r.target)
            var wset = waited[tid]
            if wset == undefined:
                wset = Set.mutable()
                waited[tid] = wset
            wset.add(wtid)
        if r.event == "error":
            err = r
            break
        if before != null:
            var still = List.mutable()
            before.each: entry ->
                lobj = entry[1]
                lid = entry[2]
                if _same(sched.owner(lobj), local):
                    still.add(entry)
                else:
                    var rset = released[tid]
                    if rset == undefined:
                        rset = Set.mutable()
                        released[tid] = rset
                    rset.add(lid)
            held[tid] = still
    return err, released, spawned, waited

# Cleanly abort and drain any remaining tasks so no locks on external objects stay held.
cleanupRun = sched, allTasks ->
    sched.pauseLocks(false)
    sched.pauseRandom(false)
    allTasks.each: tid, t ->
        if not t.isDone: t.abort
    var guard = 0
    while not sched.ready.isEmpty and guard < 10000:
        guard += 1
        sched.step(sched.ready[1])
    # Mark finished task results as read so GC finalizer does not warn on aborted tasks
    allTasks.each: tid, t ->
        if t.isDone: t.result

# Compute next sleep set after executing step `st` (which touches `st.lock` and `st.released`),
# given current `sleepMap` (tid -> lockId or null) and newly added sleepers from `doneAtDepth`.
advanceSleep = sleepMap, doneSleep, st ->
    next = Map.mutable()
    if st.kind == "random":
        sleepMap.each: tid, lid -> next[tid] = lid
        return next
    if st.kind == "yield":
        # Conservative: yields wake all sleepers
        return next
    # Keep sleepers whose pending lock does not conflict with st
    keep = tid, lid ->
        if tid == st.tid: return
        if lid == null: return
        if st.lock != null and lid == st.lock: return
        if st.released.has(lid): return
        next[tid] = lid
    sleepMap.each: tid, lid -> keep(tid, lid)
    if doneSleep != null:
        doneSleep.each: tid, lid -> keep(tid, lid)
    next

# Execute one trace following `prefix` choices (and `prefixSleeps` sleep sets per depth),
# then extend greedily to completion (skipping sleeping tasks).
runTrace = fn, journal, prefix, prefixSleeps, topDoneLocks, opts ->
    yieldIsChoice = opts.get("yields", false)
    maxSteps = opts.get("maxSteps", 500)
    sched = _scheduler_new(locks=true, random=opts.get("random", true))
    tids = IdTable()
    lids = IdTable()
    held = Map.mutable()       # tid -> MutableList of [lockObj, lid]
    allTasks = Map.mutable()   # tid -> Task
    spawnStep = Map.mutable()  # childTid -> step index where parent spawned it (0 = before step 1)
    waitedOn = Map.mutable()   # waiterTid -> MutableSet of targetTids it waited on

    root = Task.new(journal=journal, scheduler=sched, trace=null).run(fn)
    tids.id(root)
    allTasks[1] = root

    steps = List.mutable()
    var failure = null
    var sleepBlocked = false
    var depth = 0
    var curSleep = Map.mutable()  # tid -> lockId (pending lock while asleep)

    loop:
        err, rel, spawned, waited = fastForward(sched, tids, lids, held, allTasks, yieldIsChoice)
        waited.each: wtid, tset ->
            var dst = waitedOn[wtid]
            if dst == undefined:
                dst = Set.mutable()
                waitedOn[wtid] = dst
            tset.each: targetTid -> dst.add(targetTid)
        # Attach releases to last step of releasing task, and wake any sleeper whose lock was released
        rel.each: rtid, rset ->
            var k = steps.size
            while k >= 1:
                st = steps[k]
                if st.tid == rtid:
                    rset.each: lid -> st.released.add(lid)
                    break
                k -= 1
            rset.each: lid ->
                var wake = List.mutable()
                curSleep.each: stid, slid ->
                    if slid == lid: wake.add(stid)
                wake.each: stid -> curSleep.del(stid)
        spawned.each: ctid, ptid ->
            var k = steps.size
            var found = 0
            while k >= 1:
                if steps[k].tid == ptid:
                    found = k
                    break
                k -= 1
            spawnStep[ctid] = found

        if err != null:
            failure = {kind="error", error=err.target, task=tids.id(err.task)}
            break

        ready = sched.ready
        if ready.isEmpty:
            if root.isDone: break
            if sched.wait: continue
            failure = {kind="deadlock", error="all tasks blocked (no runnable tasks)", task=null}
            break

        if depth >= maxSteps:
            failure = {kind="limit", error="exceeded maxSteps ($maxSteps)", task=null}
            break

        depth += 1
        # When replaying prefix, use the exact sleep set stored on the DFS stack frame
        if depth <= prefixSleeps.size:
            curSleep = prefixSleeps[depth]

        # 1. If any ready task is at "random", branch on its values first (independent of locks)
        var randTask = null
        ready.each: t ->
            p = sched.pending(t)
            if p != null and p.kind == "random":
                if randTask == null or tids.id(t) < tids.id(randTask):
                    randTask = t

        var chosenTask = null
        var chosenChoice = null
        var enabled = List.mutable()

        if randTask != null:
            rtid = tids.id(randTask)
            upto = sched.pending(randTask).target
            upto.times: i -> enabled.add({tid=rtid, kind="random", choice=i - 1, upto=upto, lock=null, lockObj=null, immutable=false})
            if depth <= prefix.size:
                chosenTask = randTask
                chosenChoice = prefix[depth]
            else:
                chosenTask = randTask
                chosenChoice = enabled[1]
        else:
            # Partition ready tasks into free-lock/yield vs. blocked-on-held-lock
            freeList = List.mutable()
            blockedList = List.mutable()
            var externalHeld = false
            ready.each: t ->
                tid = tids.id(t)
                p = sched.pending(t)
                if p != null and p.kind == "lock":
                    lid = lids.id(p.target)
                    owner = sched.owner(p.target)
                    entry = {tid=tid, kind="lock", choice=null, upto=null, lock=lid, lockObj=p.target, immutable=p.immutable}
                    if owner == null:
                        freeList.add(entry)
                    else:
                        blockedList.add(entry)
                        externalHeld = true if not tids.has(owner)
                else:
                    freeList.add({tid=tid, kind="yield", choice=null, upto=null, lock=null, lockObj=null, immutable=false})

            if freeList.isEmpty:
                if externalHeld:
                    # An uncontrolled task holds a needed lock; wait for it
                    depth -= 1
                    if sched.wait: continue
                # All ready controlled tasks want locks held by other controlled tasks!
                # Step them (without lock pausing) so VM's DeadlockError triggers with full stack!
                sched.pauseLocks(false)
                var deadErr = null
                blockedList.each: b ->
                    if deadErr == null:
                        bt = allTasks[b.tid]
                        # bt might have been stepped already? No, each is distinct in ready
                        r = sched.step(bt)
                        if r.event == "error": deadErr = r
                if deadErr != null:
                    failure = {kind="error", error=deadErr.target, task=tids.id(deadErr.task)}
                else:
                    failure = {kind="deadlock", error="all tasks blocked on locks", task=null}
                break

            freeList.each: e -> enabled.add(e)

            if depth <= prefix.size:
                want = prefix[depth]
                enabled.each: e ->
                    if e.tid == want.tid: chosenChoice = e
                chosenTask = allTasks[want.tid]
            else:
                # Pick lowest birth-ID enabled task NOT in curSleep
                var best = null
                enabled.each: e ->
                    if not curSleep.has(e.tid):
                        if best == null or e.tid < best.tid: best = e
                if best == null:
                    # Every enabled task is asleep -> redundant trace, prune!
                    sleepBlocked = true
                    break
                chosenChoice = best
                chosenTask = allTasks[best.tid]

        # Snapshot locks held by chosenTask before stepping
        ctid = chosenChoice.tid
        beforeHeld = held.get(ctid, null)
        heldCount = beforeHeld != null and beforeHeld.size or 0

        var res = null
        if chosenChoice.kind == "random":
            res = sched.step(chosenTask, chosenChoice.choice)
        else:
            res = sched.step(chosenTask)

        if res.event == "wait" and res.target != null and tids.has(res.target):
            wtid = tids.id(res.target)
            var dst = waitedOn[ctid]
            if dst == undefined:
                dst = Set.mutable()
                waitedOn[ctid] = dst
            dst.add(wtid)

        # Register any tasks spawned directly by this step
        sched.ready.each: nt ->
            if not tids.has(nt):
                ntid = tids.id(nt)
                allTasks[ntid] = nt
                spawnStep[ntid] = depth

        acquired = Set.mutable()
        released = Set.mutable()
        if chosenChoice.kind == "lock":
            lobj = chosenChoice.lockObj
            lid = chosenChoice.lock
            if _same(sched.owner(lobj), chosenTask):
                acquired.add(lid)
                var h = held[ctid]
                if h == undefined:
                    h = List.mutable()
                    held[ctid] = h
                var already = false
                h.each: entry -> if entry[2] == lid: already = true
                if not already: h.add([lobj, lid])

        if beforeHeld != null:
            var still = List.mutable()
            beforeHeld.each: entry ->
                lobj = entry[1]
                lid = entry[2]
                if _same(sched.owner(lobj), chosenTask):
                    still.add(entry)
                else:
                    released.add(lid)
            held[ctid] = still

        # Snapshot sleep set at this depth (before advancing)
        sleepSnap = Map.mutable()
        curSleep.each: k, v -> sleepSnap[k] = v

        stepObj = {
            depth=depth,
            tid=ctid,
            kind=chosenChoice.kind,
            choice=chosenChoice.choice,
            upto=chosenChoice.upto,
            lock=chosenChoice.lock,
            immutable=chosenChoice.immutable,
            heldCount=heldCount,
            acquired=acquired,
            released=released,
            enabled=enabled.toList,
            sleep=sleepSnap,
            event=res.event
        }
        steps.add(stepObj)

        # Advance sleep set for the next depth
        if depth == prefix.size:
            curSleep = advanceSleep(curSleep, topDoneLocks, stepObj)
        else if depth > prefix.size:
            curSleep = advanceSleep(curSleep, null, stepObj)

        if res.event == "error":
            failure = {kind="error", error=res.target, task=tids.id(res.task)}
            break

    # Record all task joins (including already-finished tasks) and close transitively
    sched.joins.each: pair ->
        wt = pair[1]
        tt = pair[2]
        if tids.has(wt) and tids.has(tt):
            wtid = tids.id(wt)
            ttid = tids.id(tt)
            var dst = waitedOn[wtid]
            if dst == undefined:
                dst = Set.mutable()
                waitedOn[wtid] = dst
            dst.add(ttid)
    var changed = true
    while changed:
        changed = false
        waitedOn.each: wtid, dst ->
            add = List.mutable()
            dst.each: mid ->
                sub = waitedOn.get(mid, null)
                if sub != null:
                    sub.each: endTid ->
                        if not dst.has(endTid): add.add(endTid)
            add.each: endTid ->
                dst.add(endTid)
                changed = true

    cleanupRun(sched, allTasks)
    _journal_undo(journal)
    return {steps=steps.toList, failure=failure, sleepBlocked=sleepBlocked, spawnStep=spawnStep, waitedOn=waitedOn}

# Two steps by different tasks conflict if they acquire the same lock (or either is a yield).
# Pure immutable field reads (e.g. a.id on a sealed class) commute with other immutable reads,
# and when holding 0 locks they also commute with lock operations of tasks that don't wait on them.
stepsConflict = si, sj, waitedOn ->
    if si.tid == sj.tid: return false
    if si.kind == "random" or sj.kind == "random": return false
    if si.kind == "yield" or sj.kind == "yield": return true
    if si.lock == null or sj.lock == null or si.lock != sj.lock: return false
    if si.immutable and sj.immutable: return false
    if si.immutable and si.heldCount == 0:
        w = waitedOn.get(sj.tid, null)
        if w == null or not w.has(si.tid): return false
    if sj.immutable and sj.heldCount == 0:
        w = waitedOn.get(si.tid, null)
        if w == null or not w.has(sj.tid): return false
    true

choiceKey = c ->
    if c.kind == "random": return "r:$(c.tid):$(c.choice)"
    "t:$(c.tid)"

mutable class DfsFrame(initialChoice, done, doneLocks, todo, todoKeys, sleep):
    var choice = initialChoice

#. check(fn, maxRuns=50000, maxSteps=500, stopOnError=true): run a function or block in every order its tasks could take
#. gives `{ok, error, truncated, runs, pruned, failures}`; `ok` is true if it never threw an error
#. [maxRuns] [maxSteps] how many orders to try, and how many steps each may take
#. [stopOnError] false to go on after the first failure
check = ->
    fn = args["block"] or args[1]
    if not fn: throw "explore.check expects a function or block"
    maxRuns = args.get("maxRuns", 50000)
    stopOnError = args.get("stopOnError", true)
    opts = [
        yields = args.get("yields", false),
        random = args.get("random", true),
        maxSteps = args.get("maxSteps", 500)
    ]

    journal = _journal_new()
    stack = List.mutable()
    var runs = 0
    var pruned = 0
    var truncated = false
    failures = List.mutable()

    addBacktrack = frame, choiceObj ->
        k = choiceKey(choiceObj)
        if not frame.done.has(k) and not frame.todoKeys.has(k) and not frame.sleep.has(choiceObj.tid):
            frame.todoKeys.add(k)
            frame.todo.add(choiceObj)

    var prefix = []
    var prefixSleeps = []
    var topDoneLocks = null

    loop:
        runs += 1
        res = runTrace(fn, journal, prefix, prefixSleeps, topDoneLocks, opts)
        steps = res.steps
        spawnStep = res.spawnStep
        waitedOn = res.waitedOn

        if res.sleepBlocked:
            pruned += 1
        else:
            if res.failure != null:
                compactTrace = steps.map: st ->
                    {step=st.depth, task=st.tid, kind=st.kind, choice=st.choice, lock=st.lock, event=st.event}
                failures.add({failure=res.failure, trace=compactTrace})
                if stopOnError: break

            # Push frames for newly visited depths
            var d = prefix.size + 1
            while d <= steps.size:
                st = steps[d]
                taken = st.kind == "random" and {tid=st.tid, kind="random", choice=st.choice, upto=st.upto, lock=null, lockObj=null, immutable=false} or {tid=st.tid, kind=st.kind, choice=null, upto=null, lock=st.lock, lockObj=null, immutable=st.immutable}
                doneSet = Set.mutable(choiceKey(taken))
                doneLocks = Map.mutable()
                if st.kind == "lock": doneLocks[st.tid] = st.lock
                todoList = List.mutable()
                todoKeys = Set.mutable()
                if st.kind == "random":
                    st.enabled.each: e ->
                        k = choiceKey(e)
                        if not doneSet.has(k):
                            todoKeys.add(k)
                            todoList.add(e)
                stack.add(DfsFrame(taken, doneSet, doneLocks, todoList, todoKeys, st.sleep))
                d += 1

            # DPOR race detection: compute happens-before hb[j] and self/spawn-predecessor hbPrev[j]
            nSteps = steps.size
            hb = List.mutable()
            hbPrev = List.mutable()
            var j = 1
            while j <= nSteps:
                sj = steps[j]
                s = Set.mutable()
                sPrev = Set.mutable()
                sp = spawnStep.get(sj.tid, 0)
                if sp > 0 and sp < j:
                    s.add(sp)
                    sPrev.add(sp)
                    hb[sp].each: k ->
                        s.add(k)
                        sPrev.add(k)
                var prevSelf = 0
                var i = j - 1
                while i >= 1:
                    si = steps[i]
                    if si.tid == sj.tid:
                        if prevSelf == 0:
                            prevSelf = i
                            sPrev.add(i)
                            hb[i].each: k -> sPrev.add(k)
                        s.add(i)
                        hb[i].each: k -> s.add(k)
                    else if stepsConflict(si, sj, waitedOn) or (sj.lock != null and si.released.has(sj.lock) and not (sj.immutable and sj.heldCount == 0)):
                        s.add(i)
                        hb[i].each: k -> s.add(k)
                    i -= 1
                hb.add(s)
                hbPrev.add(sPrev)
                j += 1

            # For each step j, find the latest conflicting step i < j (Flanagan & Godefroid DPOR)
            j = 1
            while j <= nSteps:
                sj = steps[j]
                if sj.kind != "random":
                    var i = j - 1
                    var foundRace = false
                    while i >= 1 and not foundRace:
                        si = steps[i]
                        if stepsConflict(si, sj, waitedOn):
                            foundRace = true
                            # Reversible race only if i does NOT already happen-before j's own predecessor
                            if not hbPrev[j].has(i) and i <= stack.size:
                                frame = stack[i]
                                var direct = null
                                si.enabled.each: e ->
                                    if e.tid == sj.tid: direct = e
                                if direct != null:
                                    addBacktrack(frame, direct)
                                else:
                                    # Add one enabled task at depth i that causally leads to j
                                    var picked = null
                                    si.enabled.each: e ->
                                        if picked == null and e.tid != si.tid:
                                            var leads = false
                                            hbPrev[j].each: k ->
                                                if k > i and steps[k].tid == e.tid: leads = true
                                            if leads: picked = e
                                    if picked != null:
                                        addBacktrack(frame, picked)
                                    else:
                                        si.enabled.each: e ->
                                            if e.tid != si.tid: addBacktrack(frame, e)
                        i -= 1
                j += 1

        if runs >= maxRuns:
            truncated = true
            break

        # Pop exhausted frames
        while not stack.isEmpty and stack[-1].todo.isEmpty:
            stack.pop

        if stack.isEmpty: break

        top = stack[-1]
        nextChoice = top.todo.pop
        top.done.add(choiceKey(nextChoice))
        if nextChoice.kind == "lock": top.doneLocks[nextChoice.tid] = nextChoice.lock
        top.choice = nextChoice

        # Build next prefix and sleep sets per depth
        p = List.mutable()
        ps = List.mutable()
        var idx = 1
        while idx <= stack.size:
            fr = stack[idx]
            p.add(fr.choice)
            ps.add(fr.sleep)
            idx += 1
        prefix = p.toList
        prefixSleeps = ps.toList
        topDoneLocks = top.doneLocks

    var firstErr = null
    if not failures.isEmpty: firstErr = failures[1].failure.error
    {
        ok = failures.isEmpty and not truncated,
        runs = runs,
        error = firstErr,
        truncated = truncated,
        pruned = pruned,
        failures = failures.toList
    }

{{ check }}
