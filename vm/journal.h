#ifndef _journal_h_
#define _journal_h_

// An undo journal: records the state of mutable values (var slots, Arrays, HashMaps) the first
// time a task writes to them, so all those writes can be undone later. Used by the live editor
// to put the values back to how they were before a statement ran.
//
// Every journal has an epoch, higher than any before it. Mutable values carry the epoch they
// were last recorded in (or created in). A task with a journal records a value only when the
// value's epoch is older than the journal: values created during the journal are not recorded,
// and each value is recorded once per journal.

#include "tl.h"
#include "task.h"

TL_REF_TYPE(tlJournal);
TL_REF_TYPE(tlTape);

typedef struct tlJournalEntry tlJournalEntry;
typedef void (*tlJournalRestore)(tlJournalEntry* entry);

struct tlJournalEntry {
    tlJournalRestore restore; // puts the saved state back into obj, and its epoch
    tlHandle obj;
    intptr_t epoch;           // epoch of obj before it was recorded
    void* data;               // saved state, meaning depends on the kind of obj
    intptr_t a;
    intptr_t b;
};

struct tlJournal {
    tlHead head;
    intptr_t epoch;
    intptr_t size;
    intptr_t alloc;
    tlJournalEntry* entries;
    // what the tasks of this journal did that depends on the outside (see tlTape)
    intptr_t replayed; // effects that returned a recorded result
    intptr_t live;     // effects that were done for real (and recorded)
    intptr_t random;   // random numbers drawn
    // while paused, the tasks of this journal do not run: one that would run is parked here, and
    // runs on when the journal is resumed (see tlJournalParks)
    intptr_t paused;
    tlArray* parked;
    // all tasks started under this journal (for aborting and reporting counts)
    tlArray* tasks;
    // journal of the task that created this one, for propagating pause/limit-pause to nested journals
    tlJournal* parent;
    // when set, tasks hitting quota or time pause here instead of throwing "Out of quota"/"Out of time"
    intptr_t limitPause;
    tlHandle limitHit;   // "quota" or "time" when paused on a limit, null otherwise
    tlTask* limitTask;   // task that hit the limit
    tlTask* limitRoot;   // root task waited on by _journal_wait
    tlTask* limitWaiter; // task suspended in _journal_wait
    // a read-only journal records nothing: its tasks may only change values they created
    // themselves (newer than the journal), changing any other throws (see tlJournalRefuses)
    intptr_t readonly;
};

// A tape records the results of outside effects (reading files, sockets, time), so doing the
// same effect again replays the result instead. An effect is a key (what is done, on what) and
// its occurrence: the 3rd read of a line from the same stream is the 3rd occurrence of that key.
// The results are kept for good; how many occurrences of each key were used is a HashMap that is
// recorded in the journal of the task, so undoing a journal rewinds the tape to before it.
struct tlTape {
    tlHead head;
    tlHashMap* recorded; // key -> Array of results ([value] or [null, error])
    tlHashMap* used;     // key -> occurrences used so far
};

tlTape* tlTapeNew();
// before doing effect key: returns the recorded result to replay, or tlTrue to do the effect without
// recording it (no tape, or inside another recorded effect), or null to do it and then pass the result
// to tlTapePut
tlHandle tlTapeGet(tlTask* task, tlHandle key);
void tlTapePut(tlTask* task, tlHandle key, tlHandle result);

// the epoch newly created mutable values get, the epoch of the newest journal
extern intptr_t tlJournalEpochNow;

tlJournal* tlJournalNew();
void tlJournalAdd(tlJournal* journal, tlJournalRestore restore, tlHandle obj, intptr_t epoch, void* data, intptr_t a, intptr_t b);
int tlJournalUndo(tlJournal* journal);
// called by a task about to run: when its journal (or an ancestor) is paused, parks it and returns true
bool tlJournalParks(tlTask* task);
// ancestor (or self) journal that currently has limitPause enabled, or null
tlJournal* tlJournalLimitPauseRoot(tlJournal* journal);
// park task on its limit-pausing root journal and wake any _journal_wait waiter
void tlJournalParkOnLimit(tlJournal* root, tlTask* task, tlHandle kind);
// notify any _journal_wait waiter when task finishes
void tlJournalTaskDone(tlTask* task);
// record a task started under journal
void tlJournalAddTask(tlJournal* journal, tlTask* task);

// returns the journal of task if a value with *epoch must be recorded in it, and moves *epoch
// to the journal's epoch; returns null if not (no journal, or recorded/created already)
static inline tlJournal* tlJournalFor(tlTask* task, intptr_t* epoch) {
    tlJournal* journal = task? task->journal : null;
    if (!journal || journal->readonly || *epoch >= journal->epoch) return null;
    *epoch = journal->epoch;
    return journal;
}

// whether task may not change a value with epoch: its journal is read-only and the value is older
static inline bool tlJournalRefuses(tlTask* task, intptr_t epoch) {
    tlJournal* journal = task? task->journal : null;
    return journal && journal->readonly && epoch < journal->epoch;
}
// whether task runs with a read-only journal
static inline bool tlJournalReadOnly(tlTask* task) {
    return task && task->journal && task->journal->readonly;
}
// throws the error for a change a read-only journal refuses; returns null, like TL_THROW
tlHandle tlJournalRefuse(tlTask* task);

void journal_init();

#endif
