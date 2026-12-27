# Benchmark Baseline (Hotel vs Python)

Recorded on **2026-12-27** on `Darwin arm64`, release build (`make tl`), base commit `1529e57` + fixes for #1, #3, #4, #5, #6, #7, #8, #18, #19.
Compared against **Python 3.15.3**. All numbers are **best of 3 runs** (lower is faster; ratio = `hotel / python`, so `< 1.0x` means hotel is faster).

Re-run:
```sh
./tl test/bench/compare/bench.tl
python3 test/bench/compare/bench.py
./tl test/bench/compare/micro.tl
python3 test/bench/compare/micro.py
./tl test/bench/suite.tl
```

## Macro Benchmarks (`bench.tl` vs `bench.py`)

| Benchmark | Hotel (ms) | Python 3.15.3 (ms) | Hotel / Python |
|---|---:|---:|---:|
| `fib` (`fib(30)`) | 205 | 72 | 2.85x |
| `loop` (3M iters) | 189 | 177 | 1.07x |
| `sieve` (n = 2M) | 726 | 194 | 3.74x |
| `dict` (1M updates, 1k keys) | 299 | 150 | 1.99x |
| `objects` (1M `Vec.add`) | 360 | 133 | 2.71x |
| `closures` (5 × 300k map/filter/reduce) | 192 | 143 | 1.34x |
| `sort` (300k ints) | 73 | 104 | **0.70x** (1.42x faster) |
| `strings` (300k format + split) | 175 | 86 | 2.03x |
| **Geometric mean** | — | — | **1.81x** |

## Micro Benchmarks (`micro.tl` vs `micro.py`, ns per iteration, N = 3M)

| Benchmark | Hotel (ns) | Python 3.15.3 (ns) | Hotel / Python |
|---|---:|---:|---:|
| `empty loop` | 37 | 17 | 2.18x |
| `+ 1 add` | 57 | 36 | 1.58x |
| `+ 1 add (local)` | 53 | 26 | 2.04x |
| `+ 1 call` | 75 | 34 | 2.21x |
| `+ 1 if` | 57 | 22 | 2.59x |
| `+ 1 list index` | 66 | 21 | 3.14x |
| `+ 1 field` | 55 | 20 | 2.75x |
| **Geometric mean** | — | — | **2.31x** |

## Interpreter Suite (`test/bench/suite.tl`, best of 3 runs, ms)

| Benchmark | Hotel (ms) |
|---|---:|
| `fib` | 2.693 |
| `fib-guards` | 2.971 |
| `while` | 6.268 |
| `loop-break` | 4.927 |
| `if-else` | 7.233 |
| `and-or` | 5.343 |
| `times-each` | 1.959 |
| `calls` | 4.800 |
| `named-args` | 4.871 |
| `sieve` | 10.925 |
| `dict` | 8.976 |
| `objects` | 7.215 |
| `mutable-objects` | 5.239 |
| `map-filter-reduce` | 2.286 |
| `sort-by` | 2.478 |
| `list-add` | 3.853 |
| `strings` | 4.610 |
| `life` | 1.495 |
| `trees` | 7.657 |
| `grid-bfs` | 10.373 |
| `eval` | 37.476 |
| `json` | 1.548 |
