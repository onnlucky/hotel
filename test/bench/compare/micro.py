import time
N = 3_000_000
def id(x): return x
def bench(name, fn):
    start = time.perf_counter(); fn()
    print(f"{name}\t{round((time.perf_counter() - start) * 1e9 / N)} ns")
def f():
    i = 0
    while i < N: i += 1
bench("empty loop", f)
def f():
    i = 0; s = 0
    while i < N: s = s + i; i += 1
bench("+ 1 add", f)
def f():
    i = 0
    while i < N: a = i + 1; i += 1
bench("+ 1 add (local)", f)
def f():
    i = 0
    while i < N: id(i); i += 1
bench("+ 1 call", f)
def f():
    i = 0; s = 0
    while i < N:
        if i < 0: s = 1
        i += 1
bench("+ 1 if", f)
def f():
    xs = [1, 2, 3]; i = 0
    while i < N: xs[1]; i += 1
bench("+ 1 list index", f)
class O:
    def __init__(self): self.x = 1
def f():
    o = O(); i = 0
    while i < N: o.x; i += 1
bench("+ 1 field", f)
