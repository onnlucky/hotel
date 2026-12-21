#!/bin/sh
# Time the benchmarks that run without the boot script: compile each with tlcompiler, run it with
# `tl --init`, and print its time.  test/bench/run.sh [name]  (the others: ./tl test/bench/controlflow.tl)
cd "$(dirname "$0")"
make -s -C ../.. tl || exit 1
mkdir -p ../../target/bench
for t in ${1:-blocks fib grid listloop methods}; do
    ../../tl ../../tools/tlcompiler "$t.tl" >/dev/null || exit 1
    s=$( { /usr/bin/time -p ../../tl --init "$t.tlb" > "../../target/bench/$t.out"; } 2>&1 | awk '/^real/ {print $2}')
    echo "$t: ${s}s"
done
