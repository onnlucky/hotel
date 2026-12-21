# the same small programs as bench.tl; prints ms per benchmark
# run: python3 test/bench/compare/bench.py [name]
import sys, time
only = sys.argv[1] if len(sys.argv) > 1 else None

def bench(name, fn):
    if only and only != name: return
    start = time.perf_counter()
    result = fn()
    print(f"{name}\t{round((time.perf_counter() - start) * 1000)}\t{result}")

def fib(n):
    if n < 2: return n
    return fib(n - 1) + fib(n - 2)
bench("fib", lambda: fib(30))

def loop():
    s = 0
    i = 0
    while i < 3_000_000:
        s += i * i % 7
        i += 1
    return s
bench("loop", loop)

def sieve():
    n = 2_000_000
    flags = []
    k = 0
    while k <= n:
        flags.append(True)
        k += 1
    count = 0
    i = 2
    while i <= n:
        if flags[i]:
            count += 1
            j = i * i
            while j <= n:
                flags[j] = False
                j += i
        i += 1
    return count
bench("sieve", sieve)

def dict_():
    counts = {}
    i = 0
    while i < 1_000_000:
        k = f"k{i % 1000}"
        counts[k] = counts.get(k, 0) + 1
        i += 1
    return len(counts)
bench("dict", dict_)

class Vec:
    def __init__(self, x, y):
        self.x = x
        self.y = y
    def add(self, o):
        return Vec(self.x + o.x, self.y + o.y)

def objects():
    v = Vec(0, 0)
    d = Vec(1, 2)
    i = 0
    while i < 1_000_000:
        v = v.add(d)
        i += 1
    return v.x + v.y
bench("objects", objects)

from functools import reduce
def closures():
    xs = []
    i = 0
    while i < 300_000:
        xs.append(i)
        i += 1
    total = 0
    for _ in range(5):
        total += reduce(lambda a, b: a + b, filter(lambda x: x % 2 == 0, map(lambda x: x * 3, xs)), 0)
    return total
bench("closures", closures)

def sort():
    xs = []
    r = 42
    i = 0
    while i < 300_000:
        r = (r * 1103515245 + 12345) % 2147483648
        xs.append(r)
        i += 1
    s = sorted(xs)
    return s[0] + s[-1]
bench("sort", sort)

def strings():
    total = 0
    i = 0
    while i < 300_000:
        line = f"item {i}, value {i * 2}, done"
        total += len(line.split(", ")) + len(line)
        i += 1
    return total
bench("strings", strings)
