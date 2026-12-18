// author: Onne Gorter, license: MIT (see license.txt)

// undo journal for mutable values, see journal.h

#include "platform.h"
#include "journal.h"

#include "value.h"
#include "task.h"
#include "hashmap.h"
#include "array.h"
#include "mutableset.h"
#include "mutablebytes.h"

static tlKind _tlJournalKind = { .name = "Journal" };
tlKind* tlJournalKind;
static tlKind _tlTapeKind = { .name = "Tape" };
tlKind* tlTapeKind;

intptr_t tlJournalEpochNow = 0;

tlJournal* tlJournalNew() {
    tlJournal* journal = tlAlloc(tlJournalKind, sizeof(tlJournal));
    journal->epoch = ++tlJournalEpochNow;
    return journal;
}

void tlJournalAdd(tlJournal* journal, tlJournalRestore restore, tlHandle obj, intptr_t epoch, void* data, intptr_t a, intptr_t b) {
    if (journal->size == journal->alloc) {
        journal->alloc = journal->alloc? journal->alloc * 2 : 16;
        journal->entries = realloc(journal->entries, journal->alloc * sizeof(tlJournalEntry));
        assert(journal->entries);
    }
    journal->entries[journal->size++] = (tlJournalEntry){ restore, obj, epoch, data, a, b };
}

// put everything recorded back, newest first; the journal is empty after
int tlJournalUndo(tlJournal* journal) {
    int count = journal->size;
    for (intptr_t i = journal->size - 1; i >= 0; i--) {
        tlJournalEntry* entry = &journal->entries[i];
        entry->restore(entry);
    }
    journal->size = 0;
    journal->alloc = 0;
    journal->entries = null;
    return count;
}

tlHandle tlJournalRefuse(tlTask* task) {
    return tlErrorThrow(task, tlSTR("cannot change values from outside while read-only"));
}

tlTape* tlTapeNew() {
    tlTape* tape = tlAlloc(tlTapeKind, sizeof(tlTape));
    tape->recorded = tlHashMapNew();
    tape->used = tlHashMapNew();
    return tape;
}

tlHandle tlTapeGet(tlTask* task, tlHandle key) {
    tlTape* tape = task->tape;
    if (!tape || task->taping) return tlTrue;
    if (!tlRefIs(key) && !tlIntIs(key) && !tlSymIs(key)) return tlTrue;
    if (!tl_kind(key)->hash) return tlTrue;

    // the used counts are rewound by undoing the journal
    tlHashMapRecord(task, tape->used);
    int n = tl_int_or(tlHashMapGet(tape->used, key), 0);
    tlHashMapSet(tape->used, key, tlINT(n + 1));

    tlJournal* journal = task->journal;
    tlArray* results = tlArrayCast(tlHashMapGet(tape->recorded, key));
    if (results && n < tlArraySize(results)) {
        if (journal) journal->replayed += 1;
        return tlArrayGet(results, n);
    }
    if (journal) journal->live += 1;
    task->taping += 1;
    return null;
}

void tlTapePut(tlTask* task, tlHandle key, tlHandle result) {
    tlTape* tape = task->tape;
    if (task->taping > 0) task->taping -= 1;
    if (!tape) return;
    // the results are kept for good, not part of any journal
    tlArray* results = tlArrayCast(tlHashMapGet(tape->recorded, key));
    if (!results) {
        results = tlArrayNew();
        tlHashMapSet(tape->recorded, key, results);
    }
    tlArrayAdd(results, result);
}

//. _tape_new(): a new tape, give it to a task with Task.new(tape=t) to record and replay the outside
//. effects the task does (see #io.effect)
static tlHandle _tape_new(tlTask* task, tlArgs* args) {
    return tlTapeNew();
}

//. _tape_get(key): before doing effect key: the recorded result to replay ([value] or [null, error]),
//. true to just do it (no tape, or inside another recorded effect), or undefined to do it and pass
//. the result to #_tape_put
static tlHandle _tape_get(tlTask* task, tlArgs* args) {
    if (tlJournalReadOnly(task)) TL_THROW("cannot do outside effects while read-only");
    tlHandle res = tlTapeGet(task, tlArgsGet(args, 0));
    return tlOR_UNDEF(res);
}

//. _tape_put(key, result): record the result of an effect, after #_tape_get returned undefined
static tlHandle _tape_put(tlTask* task, tlArgs* args) {
    tlHandle key = tlArgsGet(args, 0);
    tlHandle result = tlArgsGet(args, 1);
    if (!key || !result) TL_THROW("expected a key and a result");
    tlTapePut(task, key, result);
    return result;
}

//. _journal_exempt(value): never record changes to value (an Array, HashMap or MutableSet) in a journal, for
//. state that is not the script's, like the cache of loaded modules; returns value
static tlHandle _journal_exempt(tlTask* task, tlArgs* args) {
    tlHandle v = tlArgsGet(args, 0);
    if (tlArrayIs(v)) tlArrayJournalExempt(tlArrayAs(v));
    else if (tlHashMapIs(v)) tlHashMapJournalExempt(tlHashMapAs(v));
    else if (tlMutableSetIs(v)) tlMutableSetJournalExempt(tlMutableSetAs(v));
    else if (tlMutableBytesIs(v)) tlMutableBytesJournalExempt(tlMutableBytesAs(v));
    else TL_THROW("expected a MutableList, MutableMap, MutableSet or MutableBytes");
    return v;
}

static intptr_t uniqueCounter = 0;

//. _unique(): a number that was not returned before; to tell objects apart in effect keys
static tlHandle _unique(tlTask* task, tlArgs* args) {
    return tlINT(++uniqueCounter);
}

//. _journal_stats(journal): what the tasks of journal did that depends on the outside:
//. {replayed, live, random}: effects replayed from the tape, effects done for real, random numbers
static tlHandle _journal_stats(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    tlObject* res = tlObjectEmpty();
    res = tlObjectSet(res, tlSYM("replayed"), tlINT(journal->replayed));
    res = tlObjectSet(res, tlSYM("live"), tlINT(journal->live));
    res = tlObjectSet(res, tlSYM("random"), tlINT(journal->random));
    return res;
}

//. _journal_new(): a new undo journal; give it to a task with Task.new(journal=j), and the
//. task (and the tasks it starts) records the var slots, Arrays and HashMaps it changes
//. [readonly] true: record nothing, instead changing a var slot, MutableList, MutableMap or
//. MutableSet made before the journal throws, and so do mutable fields, outside effects (#io.effect)
//. and random numbers; for running code of the script that should not change anything (toString)
static tlHandle _journal_new(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalNew();
    journal->readonly = tl_bool(tlArgsGetNamed(args, tlSYM("readonly")));
    if (!journal->readonly) journal->parent = task->journal;
    return journal;
}

//. _journal_readonly(): whether the current task runs with a read-only journal (see #_journal_new)
static tlHandle _journal_readonly(tlTask* task, tlArgs* args) {
    return tlBOOL(tlJournalReadOnly(task));
}

//. _journal_undo(journal): put back all var slots, Arrays and HashMaps the journal recorded,
//. to how they were before the first change; returns how many values were put back
static tlHandle _journal_undo(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    return tlINT(tlJournalUndo(journal));
}

//. _journal_size(journal): how many values the journal recorded
static tlHandle _journal_size(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    return tlINT(journal->size);
}

static tlJournal* journalPausedRoot(tlJournal* journal) {
    if (!journal) return null;
    if (!journal->paused && !journal->parent) return null;
    for (tlJournal* j = journal; j; j = j->parent) {
        if (j->paused) return j;
    }
    return null;
}

tlJournal* tlJournalLimitPauseRoot(tlJournal* journal) {
    if (!journal) return null;
    if (!journal->limitPause && !journal->parent) return null;
    for (tlJournal* j = journal; j; j = j->parent) {
        if (j->limitPause) return j;
    }
    return null;
}

static void journalAddParked(tlJournal* journal, tlTask* task) {
    if (!journal->parked) {
        journal->parked = tlArrayNew();
        tlArrayJournalExempt(journal->parked);
    }
    tlArrayAdd(journal->parked, task);
    task->journalParked = true;
}

static int journalUnpark(tlJournal* journal) {
    tlArray* parked = journal->parked;
    journal->parked = null;
    int n = parked? tlArraySize(parked) : 0;
    for (int i = 0; i < n; i++) tlTaskUnparkFromJournal(tlTaskAs(tlArrayGet(parked, i)));
    return n;
}

void tlJournalParkOnLimit(tlJournal* root, tlTask* task, tlHandle kind) {
    journalAddParked(root, task);
    root->paused = 1;
    if (!root->limitHit) {
        root->limitHit = kind;
        root->limitTask = task;
    }
    if (root->limitWaiter) {
        tlTask* w = root->limitWaiter;
        root->limitWaiter = null;
        root->limitRoot = null;
        w->value = root->limitHit;
        tlTaskReady(w);
    }
}

void tlJournalTaskDone(tlTask* task) {
    for (tlJournal* j = task->journal; j; j = j->parent) {
        if (j->limitWaiter && j->limitRoot == task) {
            tlTask* w = j->limitWaiter;
            j->limitWaiter = null;
            j->limitRoot = null;
            w->value = tlSTR("done");
            tlTaskReady(w);
        }
    }
}

// A paused journal stops its tasks where they would next run (when they start, resume after
// waiting, or take their turn after running a while); its tasks are those the task it was given to
// started. Only for a vm with one worker: parked is not shared safely between threads.
bool tlJournalParks(tlTask* task) {
    tlJournal* root = journalPausedRoot(task->journal);
    if (!root) return false;
    journalAddParked(root, task);
    tlTaskWaitFor(task, null);
    return true;
}

//. _journal_pause(journal): stop the tasks of journal (those the task it was given to started)
//. where they next run, until #_journal_resume
static tlHandle _journal_pause(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    journal->paused = 1;
    return tlNull;
}

//. _journal_resume(journal): let the tasks of journal run on; returns how many were stopped
static tlHandle _journal_resume(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    journal->paused = 0;
    return tlINT(journalUnpark(journal));
}

//. _journal_limit_pause(journal, on): when on is true, tasks under journal pause instead of
//. throwing when they hit their call quota or time limit (see #_journal_wait, #_journal_grant)
static tlHandle _journal_limit_pause(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    bool was = journal->limitPause != 0;
    tlHandle on = tlArgsGet(args, 1);
    if (on && !tlUndefinedIs(on)) journal->limitPause = tl_bool(on) ? 1 : 0;
    return tlBOOL(was);
}

//. _journal_wait(journal, task): wait until task finishes ("done") or a task under journal pauses
//. on a limit ("quota" or "time")
static tlHandle _journal_wait(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    tlTask* root = tlTaskCast(tlArgsGet(args, 1));
    if (!root) TL_THROW("expected a Task");
    if (journal->limitHit) return journal->limitHit;
    if (tlTaskIsDone(root)) return tlSTR("done");
    if (journal->limitWaiter) TL_THROW("already waiting on this journal");
    journal->limitRoot = root;
    journal->limitWaiter = task;
    task->value = tlNull;
    tlTaskWaitFor(task, null);
    return null;
}

static void grantTask(tlTask* t, bool clearLimit, long extraCalls, double extraTime) {
    if (!t || tlTaskIsDone(t)) return;
    if (!t->ownLimit) {
        if (clearLimit) {
            t->limit = 0;
            t->initLimit = 0;
        } else if (extraCalls > 0) {
            if (t->limit > 0) t->limit += extraCalls;
            if (t->initLimit > 0) t->initLimit += extraCalls;
        }
    }
    if (extraTime > 0 && !t->ownTimelimit) {
        if (t->timelimit > 0) {
            double base = t->timelimit > t->runtime ? t->timelimit : t->runtime;
            t->timelimit = base + extraTime;
        }
        if (t->initTimelimit > 0) t->initTimelimit += extraTime;
    }
}

//. _journal_grant(journal, calls, time): add calls (or null to remove call quota) and time to
//. all unfinished tasks under journal, clear any limit pause, and resume parked tasks; returns
//. how many tasks were resumed
static tlHandle _journal_grant(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    tlHandle callsArg = tlArgsGet(args, 1);
    tlHandle timeArg = tlArgsGet(args, 2);
    bool clearLimit = callsArg && tlNullIs(callsArg);
    long extraCalls = (callsArg && tlNumberIs(callsArg)) ? tl_int(callsArg) : 0;
    double extraTime = (timeArg && tlNumberIs(timeArg)) ? tl_double(timeArg) : 0.0;
    if (extraCalls < 0) extraCalls = 0;
    if (extraTime < 0) extraTime = 0.0;
    if (journal->tasks) {
        int n = tlArraySize(journal->tasks);
        for (int i = 0; i < n; i++) grantTask(tlTaskAs(tlArrayGet(journal->tasks, i)), clearLimit, extraCalls, extraTime);
    }
    if (journal->parked) {
        int n = tlArraySize(journal->parked);
        for (int i = 0; i < n; i++) {
            tlTask* t = tlTaskAs(tlArrayGet(journal->parked, i));
            if (t->journal != journal) grantTask(t, clearLimit, extraCalls, extraTime);
        }
    }
    journal->limitHit = null;
    journal->limitTask = null;
    journal->paused = 0;
    return tlINT(journalUnpark(journal));
}

void tlJournalAddTask(tlJournal* journal, tlTask* task) {
    if (!journal) return;
    if (!journal->tasks) {
        journal->tasks = tlArrayNew();
        tlArrayJournalExempt(journal->tasks);
    }
    tlArrayAdd(journal->tasks, task);
}

//. _journal_tasks(journal): immutable #List of all #Task values started under journal
static tlHandle _journal_tasks(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    if (!journal->tasks) return tlListEmpty();
    return tlArrayToList(journal->tasks);
}

//. _journal_abort(journal): abort all unfinished tasks started under journal (resuming any
//. parked by #_journal_pause so they unwind); returns how many tasks were aborted
static tlHandle _journal_abort(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    journal->limitPause = 0;
    journal->limitHit = null;
    journal->limitTask = null;
    int count = 0;
    if (journal->tasks) {
        int n = tlArraySize(journal->tasks);
        for (int i = 0; i < n; i++) {
            tlTask* t = tlTaskAs(tlArrayGet(journal->tasks, i));
            if (tlTaskAbort(t)) count++;
        }
    }
    if (journal->parked) {
        int n = tlArraySize(journal->parked);
        for (int i = 0; i < n; i++) {
            tlTask* t = tlTaskAs(tlArrayGet(journal->parked, i));
            if (t->journal != journal && tlTaskAbort(t)) count++;
        }
    }
    if (journal->paused || journal->parked) {
        journal->paused = 0;
        journalUnpark(journal);
    }
    if (journal->limitWaiter && (!journal->limitRoot || tlTaskIsDone(journal->limitRoot))) {
        tlTask* w = journal->limitWaiter;
        journal->limitWaiter = null;
        journal->limitRoot = null;
        w->value = tlSTR("done");
        tlTaskReady(w);
    }
    return tlINT(count);
}

//. _journal_parked(journal): how many tasks of journal are stopped now
static tlHandle _journal_parked(tlTask* task, tlArgs* args) {
    tlJournal* journal = tlJournalCast(tlArgsGet(args, 0));
    if (!journal) TL_THROW("expected a Journal");
    return tlINT(journal->parked? tlArraySize(journal->parked) : 0);
}

static const tlNativeCbs __journal_natives[] = {
    { "_journal_pause", _journal_pause },
    { "_journal_resume", _journal_resume },
    { "_journal_parked", _journal_parked },
    { "_journal_tasks", _journal_tasks },
    { "_journal_abort", _journal_abort },
    { "_journal_limit_pause", _journal_limit_pause },
    { "_journal_wait", _journal_wait },
    { "_journal_grant", _journal_grant },
    { "_journal_new", _journal_new },
    { "_journal_readonly", _journal_readonly },
    { "_journal_undo", _journal_undo },
    { "_journal_size", _journal_size },
    { "_journal_stats", _journal_stats },
    { "_tape_new", _tape_new },
    { "_tape_get", _tape_get },
    { "_tape_put", _tape_put },
    { "_unique", _unique },
    { "_journal_exempt", _journal_exempt },
    { 0, 0 }
};

void journal_init() {
    tl_register_natives(__journal_natives);
    INIT_KIND(tlJournalKind);
    INIT_KIND(tlTapeKind);
}
