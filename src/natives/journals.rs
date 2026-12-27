// The natives of undo journals and tapes; see journal.rs.

use crate::args::Args;
use crate::collections::Key;
use crate::heap::Gc;
use crate::journal::{Journal, Tape, EXEMPT};
use crate::value::{sym, Value};
use crate::vm::{downcast_opaque, Flow, Vm};

pub fn install(vm: &mut Vm) {
    vm.natives(&[
        ("_journal_new", journal_new),
        ("_journal_readonly", journal_readonly),
        ("_journal_undo", journal_undo),
        ("_journal_size", journal_size),
        ("_journal_stats", journal_stats),
        ("_journal_pause", journal_pause),
        ("_journal_resume", journal_resume),
        ("_journal_parked", journal_parked),
        ("_journal_tasks", journal_tasks),
        ("_journal_abort", journal_abort),
        ("_journal_limit_pause", journal_limit_pause),
        ("_journal_wait", journal_wait),
        ("_journal_grant", journal_grant),
        ("_journal_exempt", journal_exempt),
        ("_tape_new", tape_new),
        ("_tape_get", tape_get),
        ("_tape_put", tape_put),
        ("_untaped", untaped),
        ("_tape_guard", tape_guard),
        ("_tape_outside", tape_outside),
        ("_outside", outside_fn),
        ("_mutable_version", mutable_version),
    ]);
}

pub fn journal_of(v: Option<&Value>) -> Option<Gc<Journal>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<Journal>(o),
        _ => None,
    }
}

pub fn tape_of(v: Option<&Value>) -> Option<Gc<Tape>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<Tape>(o),
        _ => None,
    }
}

// _journal_new(): a new undo journal; give it to a task with Task.new(journal=j), and the
// task (and the tasks it starts) records the var slots, MutableLists and MutableMaps it changes
// [readonly] true: record nothing, instead changing a var slot, MutableList, MutableMap or
// MutableSet made before the journal throws, and so do mutable fields, outside effects (#io.effect)
// and random numbers; for running code of the script that should not change anything (toString)
fn journal_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let readonly = args.named("readonly").is_some_and(|v| v.truthy());
    let parent = if readonly { None } else { vm.journal.clone() };
    Value::Opaque(crate::heap::gc_opaque(Journal::new(readonly, parent))).into()
}

// _journal_readonly(): whether the current task runs with a read-only journal (see #_journal_new)
fn journal_readonly(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Bool(vm.readonly()).into()
}

// _journal_undo(journal): put back all var slots, MutableLists and MutableMaps the journal recorded,
// to how they were before the first change; returns how many values were put back
fn journal_undo(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let (mut rng, mut epoch) = (vm.rng, vm.rng_epoch);
    let n = j.undo(&mut rng, &mut epoch);
    vm.rng = rng;
    vm.rng_epoch = epoch;
    Value::Int(n as i64).into()
}

// _journal_size(journal): how many values the journal recorded
fn journal_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let n = j.entries.borrow().len();
    Value::Int(n as i64).into()
}

// _journal_stats(journal): what the tasks of journal did that depends on the outside:
// {replayed, live, random}: effects replayed from the tape, effects done for real, random numbers
fn journal_stats(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    Value::Object(crate::collections::Object::from_pairs(vec![
        (sym("live"), Value::Int(j.live.get())),
        (sym("random"), Value::Int(j.random.get())),
        (sym("replayed"), Value::Int(j.replayed.get())),
    ]))
    .into()
}

// _journal_pause(journal): stop the tasks of journal (those the task it was given to started)
// where they next run, until #_journal_resume
fn journal_pause(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    j.paused.set(true);
    Value::Null.into()
}

// _journal_resume(journal): let the tasks of journal run on; returns how many were stopped
fn journal_resume(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    j.paused.set(false);
    let n = vm.unpark_journal(&j);
    Value::Int(n as i64).into()
}

// _journal_parked(journal): how many tasks of journal are stopped now
fn journal_parked(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let n = j.parked.borrow().len();
    Value::Int(n as i64).into()
}

// _journal_tasks(journal): immutable #List of all #Task values started under journal
fn journal_tasks(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let items: Vec<Value> = j
        .tasks
        .borrow()
        .iter()
        .map(|t| Value::Opaque(t.clone().into_opaque()))
        .collect();
    Value::list(items).into()
}

// _journal_abort(journal): abort all unfinished tasks started under journal (resuming any
// parked by #_journal_pause so they unwind); returns how many tasks were aborted
fn journal_abort(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    j.limit_pause.set(false);
    *j.limit_hit.borrow_mut() = None;
    *j.limit_task.borrow_mut() = None;
    let tasks = j.tasks.borrow().clone();
    let mut count = 0i64;
    for t in &tasks {
        if vm.abort_task(t) {
            count += 1;
        }
    }
    let parked = j.parked.borrow().clone();
    for t in &parked {
        let same_j = t.inner.borrow().journal.as_ref().is_some_and(|tj| Gc::ptr_eq(tj, &j));
        if !same_j && vm.abort_task(t) {
            count += 1;
        }
    }
    if j.paused.get() || !j.parked.borrow().is_empty() {
        j.paused.set(false);
        vm.unpark_journal(&j);
    }
    let root_done = j.limit_root.borrow().as_ref().is_none_or(|r| r.is_done());
    if root_done {
        if let Some(w) = j.limit_waiter.borrow_mut().take() {
            *j.limit_root.borrow_mut() = None;
            vm.ready(&w, Ok(Value::str("done")));
        }
    }
    Value::Int(count).into()
}

// _journal_limit_pause(journal, on): when on is true, tasks under journal pause instead of
// throwing when they hit their call quota or time limit (see #_journal_wait, #_journal_grant)
fn journal_limit_pause(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let was = j.limit_pause.get();
    if let Some(v) = args.get(1) {
        if !matches!(v, Value::Undef(_)) {
            j.limit_pause.set(v.truthy());
        }
    }
    Value::Bool(was).into()
}

// _journal_wait(journal, task): wait until task finishes ("done") or a task under journal pauses
// on a limit ("quota" or "time")
fn journal_wait(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let Some(root) = (match args.get(1) {
        Some(Value::Opaque(o)) => downcast_opaque::<crate::task::Task>(o),
        _ => None,
    }) else {
        return vm.fail("expected a Task");
    };
    if let Some(hit) = *j.limit_hit.borrow() {
        return Value::str(hit).into();
    }
    if root.is_done() {
        return Value::str("done").into();
    }
    if j.limit_waiter.borrow().is_some() {
        return vm.fail("already waiting on this journal");
    }
    *j.limit_root.borrow_mut() = Some(root);
    *j.limit_waiter.borrow_mut() = Some(vm.task.clone());
    let _ = vm.wait_for(None);
    Flow::Wait
}

fn grant_task(vm: &mut Vm, task: &Gc<crate::task::Task>, clear_limit: bool, extra_calls: u64, extra_time: f64) {
    if task.is_done() {
        return;
    }
    if Gc::ptr_eq(task, &vm.task) {
        if !vm.own_limit {
            if clear_limit {
                vm.limit = 0;
                vm.init_limit = 0;
            } else if extra_calls > 0 {
                if vm.limit > 0 {
                    vm.limit = vm.limit.saturating_add(extra_calls);
                }
                if vm.init_limit > 0 {
                    vm.init_limit = vm.init_limit.saturating_add(extra_calls);
                }
            }
        }
        if extra_time > 0.0 && !vm.own_time_limit {
            if vm.time_limit > 0.0 {
                let base = vm.time_limit.max(vm.run_time);
                vm.time_limit = base + extra_time;
            }
            if vm.init_time_limit > 0.0 {
                vm.init_time_limit += extra_time;
            }
        }
    } else {
        let mut t = task.inner.borrow_mut();
        if !t.own_limit {
            if clear_limit {
                t.limit = 0;
                t.init_limit = 0;
            } else if extra_calls > 0 {
                if t.limit > 0 {
                    t.limit = t.limit.saturating_add(extra_calls);
                }
                if t.init_limit > 0 {
                    t.init_limit = t.init_limit.saturating_add(extra_calls);
                }
            }
        }
        if extra_time > 0.0 && !t.own_time_limit {
            if t.time_limit > 0.0 {
                let base = t.time_limit.max(t.run_time);
                t.time_limit = base + extra_time;
            }
            if t.init_time_limit > 0.0 {
                t.init_time_limit += extra_time;
            }
        }
    }
}

// _journal_grant(journal, calls, time): add calls (or null to remove call quota) and time to
// all unfinished tasks under journal, clear any limit pause, and resume parked tasks; returns
// how many tasks were resumed
fn journal_grant(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let clear_limit = matches!(args.get(1), Some(Value::Null));
    let extra_calls = match args.get(1) {
        Some(v) if v.is_number() => crate::number::to_f64(v).max(0.0) as u64,
        _ => 0,
    };
    let extra_time = match args.get(2) {
        Some(v) if v.is_number() => crate::number::to_f64(v).max(0.0),
        _ => 0.0,
    };
    let tasks = j.tasks.borrow().clone();
    for t in &tasks {
        grant_task(vm, t, clear_limit, extra_calls, extra_time);
    }
    let parked = j.parked.borrow().clone();
    for t in &parked {
        let same_j = t.inner.borrow().journal.as_ref().is_some_and(|tj| Gc::ptr_eq(tj, &j));
        if !same_j {
            grant_task(vm, t, clear_limit, extra_calls, extra_time);
        }
    }
    *j.limit_hit.borrow_mut() = None;
    *j.limit_task.borrow_mut() = None;
    j.paused.set(false);
    let n = vm.unpark_journal(&j);
    Value::Int(n as i64).into()
}

// _journal_exempt(value): never record changes to value (a MutableList, MutableMap or MutableSet) in a journal, for
// state that is not the script's, like the cache of loaded modules; returns value
fn journal_exempt(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    match &v {
        Value::MList(l) => l.epoch.set(EXEMPT),
        Value::MMap(m) => m.epoch.set(EXEMPT),
        Value::MSet(s) => s.epoch.set(EXEMPT),
        Value::Opaque(o) => match downcast_opaque::<super::buffers::MutableBytes>(o) {
            Some(b) => b.epoch.set(EXEMPT),
            None => match super::weakmap::weakmap_of(Some(&v)) {
                Some(m) => m.epoch.set(EXEMPT),
                None => return vm.fail("expected a MutableList, MutableMap, MutableSet, MutableBytes or WeakMap"),
            },
        },
        _ => return vm.fail("expected a MutableList, MutableMap, MutableSet or MutableBytes"),
    }
    v.into()
}

// _tape_new(): a new tape, give it to a task with Task.new(tape=t) to record and replay the outside
// effects the task does (see #io.effect)
fn tape_new(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Opaque(crate::heap::gc_opaque(Tape::new())).into()
}

/// what to do for an outside effect
pub enum Hit {
    /// replay this recorded result
    Replay(Value),
    /// do it, without recording (no tape, or inside another recorded effect)
    Just,
    /// do it, and record the result with tape_record
    Record,
}

pub fn tape_lookup(vm: &mut Vm, key: &Value) -> Result<Hit, Flow> {
    let Some(tape) = vm.tape.clone() else { return Ok(Hit::Just) };
    if vm.taping > 0 {
        return Ok(Hit::Just);
    }
    // values without a hash of their own
    if matches!(key, Value::MList(_) | Value::MMap(_) | Value::MSet(_) | Value::Closure(_) | Value::Opaque(_)) {
        return Ok(Hit::Just);
    }
    // the used counts are rewound by undoing the journal
    if let Some(f) = vm.change(&tape.used) {
        return Err(f);
    }
    let n = {
        let mut used = tape.used.table.borrow_mut();
        let n = used.get(key).and_then(|v| v.as_int()).unwrap_or(0);
        used.set(key.clone(), Value::Int(n + 1));
        n as usize
    };
    let replay = tape.recorded.borrow().get(&Key(key.clone())).and_then(|r| r.get(n).cloned());
    Ok(match replay {
        Some(r) => {
            if let Some(j) = &vm.journal {
                j.replayed.set(j.replayed.get() + 1);
            }
            Hit::Replay(r)
        }
        None => {
            if let Some(j) = &vm.journal {
                j.live.set(j.live.get() + 1);
            }
            vm.taping += 1;
            Hit::Record
        }
    })
}

/// record the result of an effect tape_lookup said to record
pub fn tape_record(vm: &mut Vm, key: Value, result: Value) {
    if vm.taping > 0 {
        vm.taping -= 1;
    }
    if let Some(tape) = vm.tape.clone() {
        tape.recorded.borrow_mut().entry(Key(key)).or_default().push(result);
    }
}

// _tape_get(key): before doing effect key: the recorded result to replay ([value] or [null, error]),
// true to just do it (no tape, or inside another recorded effect), or undefined to do it and pass
// the result to #_tape_put
fn tape_get(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    if vm.readonly() {
        return vm.fail("cannot do outside effects while read-only");
    }
    match tape_lookup(vm, &args.arg(0)) {
        Err(f) => f,
        Ok(Hit::Replay(r)) => r.into(),
        Ok(Hit::Just) => Value::Bool(true).into(),
        Ok(Hit::Record) => Value::undef().into(),
    }
}

// _untaped(): whether outside effects are just done, so there is no need to make a key for #_tape_get:
// this task has no tape, or is inside another recorded effect
fn untaped(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Bool(is_untaped(vm)).into()
}
pub fn is_untaped(vm: &Vm) -> bool {
    !vm.readonly() && (vm.tape.is_none() || vm.taping > 0)
}

// _tape_put(key, result): record the result of an effect, after #_tape_get returned undefined
fn tape_put(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (Some(key), Some(result)) = (args.get(0).cloned(), args.get(1).cloned()) else {
        return vm.fail("expected a key and a result");
    };
    tape_record(vm, key, result.clone());
    result.into()
}

// _tape_guard(tape, on): whether tasks with this tape are stopped when they are about to change something
// outside the program: write or delete a file, start a program, use a socket. The live editor runs a script
// nobody asked to run that way. Reading is fine, and so is http.get
fn tape_guard(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(tape) = tape_of(args.get(0)) else { return vm.fail("expected a Tape") };
    tape.guard.set(args.arg(1).truthy());
    Value::Null.into()
}

// _tape_outside(tape): what the first task that was stopped was about to do ("write out.txt"), or null
fn tape_outside(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(tape) = tape_of(args.get(0)) else { return vm.fail("expected a Tape") };
    let what = tape.outside.borrow().clone();
    what.map_or(Value::Null, Value::string).into()
}

/// call this right before changing something outside the program; gives the error to throw when the tape of
/// this task is guarded (#_tape_guard). The task is aborted too, so a script that catches it gets no further
pub fn outside(vm: &mut Vm, what: impl FnOnce() -> String) -> Option<Flow> {
    let tape = vm.tape.clone().filter(|t| t.guard.get())?;
    tape.outside.borrow_mut().get_or_insert_with(what);
    let me = vm.task.clone();
    vm.abort_task(&me);
    Some(vm.fail("Out of quota"))
}

// _outside(what): the same, for hotel code that is about to do what (in io.tl)
fn outside_fn(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let what = args.arg(0);
    outside(vm, || what.as_str().map_or("change something outside", |s| s.as_str()).to_string()).unwrap_or(Value::Null.into())
}

/// _mutable_version(value): how many times a mutable value changed so far, null for others
fn mutable_version(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = match args.get(0) {
        Some(Value::MList(l)) => l.version.get(),
        Some(Value::MMap(m)) => m.version.get(),
        Some(Value::MSet(s)) => s.version.get(),
        Some(Value::Opaque(o)) => {
            if let Some(b) = downcast_opaque::<super::buffers::MutableBytes>(o) {
                b.version.get()
            } else if let Some(i) = downcast_opaque::<super::image::Image>(o) {
                i.pixels.version.get()
            } else if let Some(c) = downcast_opaque::<super::canvas::Canvas>(o) {
                c.version()
            } else if let Some(h) = downcast_opaque::<super::crypto::Hash>(o) {
                h.version.get()
            } else if let Some(m) = downcast_opaque::<super::weakmap::WeakMap>(o) {
                m.version()
            } else {
                return Value::Null.into();
            }
        }
        _ => return Value::Null.into(),
    };
    Value::Int(v).into()
}
