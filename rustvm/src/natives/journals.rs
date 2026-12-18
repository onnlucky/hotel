// The natives of undo journals and tapes (journal.c of the C VM); see journal.rs.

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
        ("_journal_exempt", journal_exempt),
        ("_tape_new", tape_new),
        ("_tape_get", tape_get),
        ("_tape_put", tape_put),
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

/// _journal_new(readonly=false): a new undo journal, for Task.new(journal=j)
fn journal_new(_vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let readonly = args.named("readonly").is_some_and(|v| v.truthy());
    Value::Opaque(crate::heap::gc_opaque(Journal::new(readonly))).into()
}

fn journal_readonly(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Bool(vm.readonly()).into()
}

/// _journal_undo(journal): put back all the journal recorded; how many values
fn journal_undo(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let (mut rng, mut epoch) = (vm.rng, vm.rng_epoch);
    let n = j.undo(&mut rng, &mut epoch);
    vm.rng = rng;
    vm.rng_epoch = epoch;
    Value::Int(n as i64).into()
}

fn journal_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let n = j.entries.borrow().len();
    Value::Int(n as i64).into()
}

/// _journal_stats(journal): {replayed, live, random}
fn journal_stats(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    Value::Object(crate::collections::Object::from_pairs(vec![
        (sym("live"), Value::Int(j.live.get())),
        (sym("random"), Value::Int(j.random.get())),
        (sym("replayed"), Value::Int(j.replayed.get())),
    ]))
    .into()
}

/// _journal_pause(journal): stop the tasks of journal where they next run
fn journal_pause(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    j.paused.set(true);
    Value::Null.into()
}

/// _journal_resume(journal): let the tasks of journal run on; how many were stopped
fn journal_resume(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    j.paused.set(false);
    let parked = std::mem::take(&mut *j.parked.borrow_mut());
    let n = parked.len();
    for t in parked {
        vm.requeue(&t);
    }
    Value::Int(n as i64).into()
}

fn journal_parked(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let n = j.parked.borrow().len();
    Value::Int(n as i64).into()
}

/// _journal_tasks(journal): immutable List of all Tasks started under journal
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

/// _journal_abort(journal): abort all unfinished tasks started under journal (resuming parked ones)
fn journal_abort(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(j) = journal_of(args.get(0)) else { return vm.fail("expected a Journal") };
    let tasks = j.tasks.borrow().clone();
    let mut count = 0i64;
    for t in &tasks {
        if vm.abort_task(t) {
            count += 1;
        }
    }
    if j.paused.get() {
        j.paused.set(false);
        let parked = std::mem::take(&mut *j.parked.borrow_mut());
        for t in parked {
            vm.requeue(&t);
        }
    }
    Value::Int(count).into()
}

/// _journal_exempt(value): never record changes to value in a journal
fn journal_exempt(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let v = args.arg(0);
    match &v {
        Value::MList(l) => l.epoch.set(EXEMPT),
        Value::MMap(m) => m.epoch.set(EXEMPT),
        Value::MSet(s) => s.epoch.set(EXEMPT),
        Value::Opaque(o) => match downcast_opaque::<super::buffers::MutableBytes>(o) {
            Some(b) => b.epoch.set(EXEMPT),
            None => return vm.fail("expected a MutableList, MutableMap, MutableSet or MutableBytes"),
        },
        _ => return vm.fail("expected a MutableList, MutableMap, MutableSet or MutableBytes"),
    }
    v.into()
}

fn tape_new(_vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    Value::Opaque(crate::heap::gc_opaque(Tape::new())).into()
}

/// what to do for an outside effect (tlTapeGet)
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

/// record the result of an effect tape_lookup said to record (tlTapePut)
pub fn tape_record(vm: &mut Vm, key: Value, result: Value) {
    if vm.taping > 0 {
        vm.taping -= 1;
    }
    if let Some(tape) = vm.tape.clone() {
        tape.recorded.borrow_mut().entry(Key(key)).or_default().push(result);
    }
}

/// _tape_get(key): before doing effect key: the recorded result to replay ([value] or [null,
/// error]), true to just do it (no tape, or inside another recorded effect), or undefined to do it
/// and pass the result to _tape_put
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

/// _tape_put(key, result): record the result of an effect, after _tape_get returned undefined
fn tape_put(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (Some(key), Some(result)) = (args.get(0).cloned(), args.get(1).cloned()) else {
        return vm.fail("expected a key and a result");
    };
    tape_record(vm, key, result.clone());
    result.into()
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
            } else {
                return Value::Null.into();
            }
        }
        _ => return Value::Null.into(),
    };
    Value::Int(v).into()
}
