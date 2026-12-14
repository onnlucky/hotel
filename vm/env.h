#ifndef _env_h_
#define _env_h_

#include "tl.h"

TL_REF_TYPE(tlEnv);

struct tlEnv {
    tlHead head;
    tlEnv* parent; // scopes go down, though though stopping at the module level
    tlArgs* args;
    tlEnv* link;   // for repl and such, envs can be linked so mutable variables can be closed over
    tlObject* imports;
    tlList* names;
    intptr_t epoch; // see journal.h
    tlHandle run;   // the run the live editor traces this call in (trace.c), or null
    tlHandle data[];
};

tlEnv* tlEnvNew(tlList* names, tlEnv* parent);
int tlEnvSize(tlEnv* env);

void tlEnvLink_(tlEnv* env, tlEnv* link, tlList* localvars);
void tlEnvImport_(tlEnv* env, tlObject* names);

tlHandle tlEnvGetName(tlEnv* env, tlSym name, int depth);
tlHandle tlEnvGetFull(tlEnv* env, int depth, int at);

tlHandle tlEnvGet(tlEnv* env, int at);
tlHandle tlEnvGetArg(tlEnv* env, int at);
tlEnv* tlEnvGetParentAt(tlEnv* env, int depth);
tlHandle tlEnvSet_(tlEnv* env, int at, tlHandle value);
tlHandle tlEnvGetVar(tlEnv* env, int at);
tlHandle tlEnvSetVar_(tlEnv* env, int at, tlHandle value);
// as tlEnvSet_ and tlEnvSetVar_, for stores into mutable variables: recorded in the journal of task
tlHandle tlEnvStore(tlTask* task, tlEnv* env, int at, tlHandle value);
tlHandle tlEnvStoreVar(tlTask* task, tlEnv* env, int at, tlHandle value);

tlObject* tlEnvLocalObject(tlFrame* frame);

void env_init();
void env_vm_default(tlVm* vm);

#endif
