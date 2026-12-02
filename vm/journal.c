// author: Onne Gorter, license: MIT (see license.txt)

// undo journal for mutable values, see journal.h

#include "platform.h"
#include "journal.h"

#include "value.h"
#include "task.h"

static tlKind _tlJournalKind = { .name = "Journal" };
tlKind* tlJournalKind;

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

//. _journal_new(): a new undo journal; give it to a task with Task.new(journal=j), and the
//. task (and the tasks it starts) records the var slots, Arrays and HashMaps it changes
static tlHandle _journal_new(tlTask* task, tlArgs* args) {
    return tlJournalNew();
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

static const tlNativeCbs __journal_natives[] = {
    { "_journal_new", _journal_new },
    { "_journal_undo", _journal_undo },
    { "_journal_size", _journal_size },
    { 0, 0 }
};

void journal_init() {
    tl_register_natives(__journal_natives);
    INIT_KIND(tlJournalKind);
}
