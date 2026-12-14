#!/bin/sh
# Benchmark the Rust VM against the C VM: compile each bench/*.tl with the C tl (no boot), check
# both VMs print the same, and time them.  ./bench/run.sh [name]
cd "$(dirname "$0")"
cargo build --release -q || exit 1
for tl in ${1:-*}.tl; do
    t="${tl%.tl}"
    TL_MODULE_PATH=../../modules ../../tl ../../tlcompiler "$tl" >/dev/null || exit 1
    c=$( { /usr/bin/time -p ../../tl --init "$t.tlb" > "../target/$t.c.out"; } 2>&1 | awk '/^real/ {print $2}')
    r=$( { /usr/bin/time -p ../target/release/tlr --init "$t.tlb" > "../target/$t.r.out"; } 2>&1 | awk '/^real/ {print $2}')
    same=$(cmp -s "../target/$t.c.out" "../target/$t.r.out" && echo same || echo DIFFERENT)
    echo "$t: C ${c}s, Rust ${r}s, output $same"
done
