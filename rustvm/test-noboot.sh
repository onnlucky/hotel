#!/bin/sh
# Run test/noboot with the Rust VM: each .tl compiled to .tlb by the C `tl`, run by `tlr --init`
# and diffed against its .ref (as test/noboot/run.sh does for the C VM).
# Skips the tests that need tasks (the Rust VM has none yet).
cd "$(dirname "$0")"
cargo build --release -q || exit 1
TLR="$(pwd)/target/release/tlr"
ERRS="$(pwd)/target/noboot"; mkdir -p "$ERRS"
SKIP="asynctask taskwait latch task-yield variable suspendedcall"
cd ../test/noboot
make -s >/dev/null 2>&1
pass=0; fail=0; failed=""
for tl in *.tl; do
    t="${tl%.tl}"
    case " $SKIP " in *" $t "*) continue;; esac
    if [ -n "$1" ] && [ "$1" != "$t" ]; then continue; fi
    out=$(perl -e "alarm 10; exec @ARGV" "$TLR" --init "$t.tlb" 2>"$ERRS/$t.err")
    if [ "$out" = "$(cat "$t.ref")" ]; then
        pass=$((pass + 1))
    else
        fail=$((fail + 1)); failed="$failed $t"
        if [ -n "$1" ]; then echo "$out" | diff "$t.ref" - ; fi
    fi
done
echo "passed: $pass, failed: $fail"
[ -n "$failed" ] && echo "failed:$failed"
[ $fail -eq 0 ]
