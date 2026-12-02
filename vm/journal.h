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
};

// the epoch newly created mutable values get, the epoch of the newest journal
extern intptr_t tlJournalEpochNow;

tlJournal* tlJournalNew();
void tlJournalAdd(tlJournal* journal, tlJournalRestore restore, tlHandle obj, intptr_t epoch, void* data, intptr_t a, intptr_t b);
int tlJournalUndo(tlJournal* journal);

// returns the journal of task if a value with *epoch must be recorded in it, and moves *epoch
// to the journal's epoch; returns null if not (no journal, or recorded/created already)
static inline tlJournal* tlJournalFor(tlTask* task, intptr_t* epoch) {
    tlJournal* journal = task? task->journal : null;
    if (!journal || *epoch >= journal->epoch) return null;
    *epoch = journal->epoch;
    return journal;
}

void journal_init();

#endif
