#!/usr/bin/env python3
"""Random operations on values, checked against Python: gen_values.py FROM TO [--keep DIR], or SEED to print one.

Each line of a program prints one value, or ERR when it throws."""
import concurrent.futures, os, random, sys
from fractions import Fraction
import gen

PRELUDE = '''p = &x ->
    catch: e -> print "ERR"
    v = x()
    print(if(isUndefined(v), "undefined", toString([v])))
'''
class E(Exception): pass
U = gen.UNDEF
class D:            # a Decimal: value and digits after the point
    def __init__(s, v, n): s.v = Fraction(v); s.n = n
    def __eq__(s, o): return isinstance(o, D) and s.v == o.v or isinstance(o, int) and s.v == o
    def __hash__(s): return hash(s.v)
class S:            # a Set in the order added
    def __init__(s, xs):
        s.xs = []
        for x in xs: s.add(x)
    def has(s, x): return any(eq(x, y) for y in s.xs)
    def add(s, x):
        if not s.has(x): s.xs.append(x)
class M:            # a Map
    def __init__(s, kv=()):
        s.kv = []
        for k, v in kv: s.set(k, v)
    def at(s, k): return next((i for i, (q, _) in enumerate(s.kv) if eq(k, q)), None)
    def get(s, k, d=U): i = s.at(k); return d if i is None else s.kv[i][1]
    def set(s, k, v):
        i = s.at(k)
        if i is None: s.kv.append((k, v))
        else: s.kv[i] = (s.kv[i][0], v)
def val(x): return x.v if isinstance(x, D) else x
def num(x): return isinstance(x, (int, D)) and not isinstance(x, bool)
def eq(a, b):
    if num(a) and num(b): return val(a) == val(b)
    if type(a) != type(b): return False
    if isinstance(a, list): return len(a) == len(b) and all(map(eq, a, b))
    if isinstance(a, S): return len(a.xs) == len(b.xs) and all(b.has(x) for x in a.xs)
    if isinstance(a, M): return len(a.kv) == len(b.kv) and all(b.at(k) is not None and eq(v, b.get(k)) for k, v in a.kv)
    return a == b
def rnd(f, n, how="half"):
    x = f * 10 ** n; fl = x.numerator // x.denominator; r = x - fl; h = Fraction(1, 2)
    if how == "floor": return fl
    if how == "ceil": return fl + (r > 0)
    if how == "trunc": return fl + (r > 0 and x < 0)
    if r > h or r == h and (x > 0 if how == "half" else fl % 2 == 1): return fl + 1
    return fl
def dec(v, n):
    """v with the digits it needs: at least n, at most 6 or n"""
    least = n; most = max(6, n)
    while n < most and (v * 10 ** n).denominator != 1: n += 1
    i = rnd(v, n)
    while n > least and i % 10 == 0: i //= 10; n -= 1
    return D(Fraction(i, 10 ** n), n)
def digits(x): return x.n if isinstance(x, D) else 0
def dtext(x):
    i = rnd(x.v, x.n); s = str(abs(i)).rjust(x.n + 1, "0")
    return ("-" if i < 0 else "") + (s[:-x.n] + "." + s[-x.n:] if x.n else s)
def text(v):
    if isinstance(v, str): return '"' + v.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'
    if isinstance(v, D): return dtext(v)
    if isinstance(v, list): return "[" + ", ".join(map(text, v)) + "]"
    if isinstance(v, S): return "[|" + ", ".join(map(text, v.xs)) + "|]"
    if isinstance(v, M): return "[" + (", ".join(key(k) + "=" + text(x) for k, x in v.kv) or "=") + "]"
    return gen.text(v)
def key(k): return k if isinstance(k, str) and k.isalpha() and k.isascii() else text(k)
def lt(a, b):
    if num(a) and num(b): return val(a) < val(b)
    if isinstance(a, str) and isinstance(b, str): return a.encode() < b.encode()
    if isinstance(a, list) and isinstance(b, list):
        for x, y in zip(a, b):
            if not eq(x, y): return lt(x, y)
        return len(a) < len(b)
    raise E()
def rank(x): return 0 if x is None else 1 if num(x) else 2
def total(a, b): return rank(a) < rank(b) if rank(a) != rank(b) else a is not None and lt(a, b)
def ties(xs): return any(eq(a, b) and text(a) != text(b) for a in xs for b in xs)   # sort may give 1 and 1.0 either way
def order(xs, less=total):
    r = []
    for x in xs:        # stable
        i = len(r)
        while i > 0 and less(x, r[i - 1]): i -= 1
        r.insert(i, x)
    return r
def arith(op, a, b):
    if not num(a) or not num(b): raise E()
    d = isinstance(a, D) or isinstance(b, D); n = max(digits(a), digits(b)); x, y = Fraction(val(a)), Fraction(val(b))
    if op in "+-*": v = x + y if op == "+" else x - y if op == "-" else x * y; return dec(v, n) if d else int(v)
    if y == 0: raise E()
    if op == "/": v = x / y; return dec(v, n) if d or v.denominator != 1 else int(v)
    q = (x / y).__floor__()
    if op == "//": return q if not d else D(q, 0) if False else q
    return dec(x - q * y, n) if d else int(x - q * y)
def sl(xs, a, b):
    """xs[a:b], from 1 and inclusive"""
    n = len(xs); a = 1 if a is None else a; b = n if b is None else b
    if a < 0: a = max(1, n + a + 1)
    if b < 0: b = n + b + 1
    a = max(a, 1); return xs[a - 1:max(b, a - 1)]
def at(xs, i):
    if i < 0: i += len(xs) + 1
    return xs[i - 1] if 1 <= i <= len(xs) else U

class Make:
    def __init__(self, seed): self.r = random.Random(seed); self.src = []; self.out = []; self.vars = []
    def show(self, code, f):
        """a line that prints code, whose value is what f gives"""
        try: v = f(); t = "undefined" if v is U else "[" + text(v) + "]"
        except E: t = "ERR"
        self.src.append(f"p({code})"); self.out.append(t)
    def int(self): r = self.r; return r.choice([r.randrange(-12, 13), r.randrange(0, 6), r.randrange(-10 ** 6, 10 ** 6), r.randrange(-2 ** 66, 2 ** 66)] if r.random() < .5 else [r.randrange(0, 9)])
    def number(self):
        r = self.r
        if r.random() < .5: return self.int()
        n = r.choice([1, 1, 2, 2, 3, 6, 9]); return D(Fraction(r.randrange(-10 ** (n + 1), 10 ** (n + 2)), 10 ** n), n)
    def str(self):
        r = self.r; return "".join(r.choice(r.choice(["ab", "abc ", "xyz", "é€a😀", "a\"\\\n", "AbC1"])) for _ in range(r.choice([0, 1, 2, 5, 9, 20])))
    def small(self): r = self.r; return r.choice([r.randrange(0, 5), r.randrange(0, 5), r.choice(["a", "b", "x y"]), D(r.randrange(0, 8) * 5, 1) if False else D(Fraction(r.randrange(0, 8), 2), 1)])
    def ints(self): return [self.r.randrange(-3, 9) for _ in range(self.r.choice([0, 1, 2, 3, 5, 8, 25]))]
    def mixed(self): return [self.small() for _ in range(self.r.choice([0, 1, 2, 4, 7]))]
    def lit(self, v): return text(v)
    def par(self, v): t = text(v); return "(" + t + ")" if t[0] == "-" else t
    def pick(self): self.r.choice([self.numbers, self.numbers, self.strings, self.strings, self.lists, self.lists, self.sets, self.maps, self.mutable, self.mutmap])()
    def numbers(self):
        r = self.r; a, b = self.number(), self.number(); k = r.randrange(6); A, B = self.par(a), self.par(b)
        if k < 3: op = r.choice(["+", "-", "*", "/", "//", "%"]); self.show(f"{A} {op} {B}", lambda: arith(op, a, b))
        elif k == 3: op = r.choice(["<", "<=", "==", "!="]); self.show(f"{A} {op} {B}", lambda: {"<": val(a) < val(b), "<=": val(a) <= val(b), "==": eq(a, b), "!=": not eq(a, b)}[op])
        elif k == 4:
            n = r.randrange(0, 4); how = r.choice(["half", "even", "floor", "ceil", "trunc"])
            self.show(f'{A}.round({n}, "{how}")', lambda: D(Fraction(rnd(Fraction(val(a)), n, how), 10 ** n), n) if n else rnd(Fraction(val(a)), 0, how))
        else:
            c = self.number(); o, q = r.choice("+-*"), r.choice("+-*"); C = self.par(c)
            self.show(f"({A} {o} {B}) {q} {C}", lambda: arith(q, arith(o, a, b), c))
    def strings(self):
        r = self.r; s = self.str(); t = r.choice([self.str()[:3], s[2:4], s[:1], "a"]); T = text(s); k = r.randrange(17); i, j = r.randrange(-6, 9), r.randrange(-6, 9)
        if k == 0: self.show(f"{T}[{i}:{j}]", lambda: sl(s, i or 1, j) if i else sl(s, 1, j))
        elif k == 1: self.show(f"{T}[{i}]", lambda: at(s, i) if i else U)
        elif k == 2 and t: self.show(f"{T}.find({text(t)})", lambda: s.find(t) + 1 or None)
        elif k == 3 and t: self.show(f"{T}.find({text(t)}, backward=true)", lambda: s.rfind(t) + 1 or None)
        elif k == 4 and t: self.show(f"{T}.split({text(t)})", lambda: s.split(t))
        elif k == 5 and t: self.show(f"{T}.split({text(t)}, keepempty=false)", lambda: [x for x in s.split(t) if x])
        elif k == 6 and t: u = self.str()[:3]; self.show(f"{T}.replace({text(t)}, {text(u)})", lambda: s.replace(t, u))
        elif k == 7: self.show(f"{T}.{r.choice(['upper', 'lower'])}", (lambda: s.upper()) if self.r.random() < 0 else None) if False else self.show(f"{T}.upper", lambda: s.upper())
        elif k == 8: self.show(f"{T}.reverse", lambda: s[::-1])
        elif k == 9: self.show(f"{T}.size", lambda: len(s)); self.show(f"{T}.byteSize", lambda: len(s.encode()))
        elif k == 10: self.show(f"{T}.trim", lambda: s.strip())
        elif k == 11: self.show(f"{T}.startsWith({text(t)})", lambda: s.startswith(t)); self.show(f"{T}.endsWith({text(t)})", lambda: s.endswith(t))
        elif k == 12: self.show(f"{T}.map(c -> c.code)", lambda: [ord(c) for c in s])
        elif k == 13: n = r.randrange(0, 4); self.show(f"{T}.times({n})", lambda: s * n)
        elif k == 14: self.show(f"{T} < {text(t)}", lambda: lt(s, t))
        elif k == 15: self.show(f"{T}.split(\"\").sort.join({text(t)})", lambda: t.join(order(list(s))))
        else: n = self.number(); self.show(f'"<$({text(n)})>" + {T}', lambda: "<" + text(n) + ">" + s)
    def lists(self):
        r = self.r; xs = self.ints() if r.random() < .6 else self.mixed(); ys = self.mixed(); X = text(xs); ok = all(num(x) for x in xs)
        i, j = r.randrange(-6, 9), r.randrange(-6, 9); v = self.small(); V = text(v); k = r.randrange(22)
        if k == 0: self.show(f"{X}[{i or 1}:{j}]", lambda: sl(xs, i or 1, j))
        elif k == 1: self.show(f"{X}[{i}]", lambda: at(xs, i) if i else U)
        elif k in (2, 3, 4) and ties(xs): return
        elif k in (2, 3): self.show(f"{X}.sort", lambda: order(xs))
        elif k == 4 and ok: self.show(f"{X}.sort(a, b -> a > b)", lambda: order(xs, lambda a, b: lt(b, a)))
        elif k == 5: self.show(f"{X}.reverse", lambda: xs[::-1])
        elif k == 6: self.show(f"{X}.indexOf({V})", lambda: next((n + 1 for n, x in enumerate(xs) if eq(x, v)), None))
        elif k == 7: self.show(f"{X} + {text(ys)}", lambda: xs + ys)
        elif k == 8: self.show(f"{X}.{'max' if i % 2 else 'min'}", lambda: self.best(xs, i % 2)) if ok else None
        elif k == 9 and ok: self.show(f"{X}.sum", lambda: self.total(xs))
        elif k == 10: self.show(f"{X}.toSet", lambda: S(xs))
        elif k == 11: self.show(f"{X} == {text(ys)}", lambda: eq(xs, ys))
        elif k == 12: self.show(f"{X}.add({V}).prepend({V})", lambda: [v] + xs + [v])
        elif k == 13: n = r.randrange(1, 10); self.show(f"{X}.set({n}, {V})", lambda: (xs + [None] * (n - 1 - len(xs)))[:n - 1] + [v] + xs[n:])
        elif k == 14: self.show(f"[{X}, [{V}, {text(ys)}]].flatten", lambda: self.flat([xs, [v, ys]]))
        elif k == 15: self.show(f"{X}.map(x, i -> [i, x])", lambda: [[n + 1, x] for n, x in enumerate(xs)])
        elif k == 16: self.show(f"{X}.filter(x -> x == {V})", lambda: [x for x in xs if eq(x, v)]); self.show(f"{X}.count(x -> x != {V})", lambda: sum(not eq(x, v) for x in xs))
        elif k == 17: self.show(f'{X}.join(", ")', lambda: ", ".join(x if isinstance(x, str) else text(x) for x in xs))
        elif k == 18: n = r.randrange(-9, 14); self.show(f"{X}.get({n}, \"none\")", lambda: "none" if not n or at(xs, n) is U else at(xs, n))
        elif k == 19 and ok and not ties(xs): self.show(f"{X}.median(null)", lambda: self.median(xs)); self.show(f"{X}.mean(null)", lambda: arith("/", self.total(xs), len(xs)) if xs else None)
        elif k == 20: self.show(f"{X}.first", lambda: at(xs, 1)); self.show(f"{X}.last", lambda: at(xs, -1))
        else: self.show(f"({X}.reduce(0): a, x -> [a, x])", lambda: self.nest(xs))
    def nest(self, xs):
        a = 0
        for x in xs: a = [a, x]
        return a
    def total(self, xs):
        a = 0
        for x in xs: a = arith("+", a, x)
        return a
    def best(self, xs, hi):
        if not xs: return U
        b = xs[0]
        for x in xs[1:]:
            if lt(b, x) if hi else lt(x, b): b = x
        return b
    def median(self, xs):
        if not xs: return None
        s = order(xs); n = len(s); return s[n // 2] if n % 2 else arith("/", arith("+", s[n // 2 - 1], s[n // 2]), 2)
    def flat(self, xs): return [y for x in xs for y in (self.flat(x) if isinstance(x, list) else [x])]
    def sets(self):
        r = self.r; a, b = S(self.mixed()), S(self.mixed()); A, B = text(a), text(b); k = r.randrange(7); v = self.small()
        if k == 0: self.show(f"{A} | {B}", lambda: S(a.xs + b.xs))
        elif k == 1: self.show(f"{A} & {B}", lambda: S([x for x in a.xs if b.has(x)]))
        elif k == 2: self.show(f"{A} - {B}", lambda: S([x for x in a.xs if not b.has(x)]))
        elif k == 3: self.show(f"{A} == {B}", lambda: eq(a, b)); self.show(f"{A}.subsetOf({B})", lambda: all(b.has(x) for x in a.xs))
        elif k == 4: self.show(f"{A}.add({text(v)}).size", lambda: len(S(a.xs + [v]).xs)); self.show(f"{A}.has({text(v)})", lambda: a.has(v))
        elif k == 5: self.show(f"{A}.del({text(v)})", lambda: S([x for x in a.xs if not eq(x, v)]))
        else: self.show(f"{A}.disjoint({B})", lambda: not any(b.has(x) for x in a.xs)); self.show(f"{A}.toList", lambda: list(a.xs))
    def amap(self): return M([(self.small(), self.r.randrange(0, 9)) for _ in range(self.r.randrange(0, 6))])
    def maps(self):
        r = self.r; a = self.amap(); A = text(a); k = r.randrange(9); v = self.small(); V = text(v)
        if k == 0: self.show(f"{A}[{V}]", lambda: a.get(v)); self.show(f"{A}.get({V}, null)", lambda: a.get(v, None))
        elif k == 1: self.show(f"{A}.sort", lambda: M(order(a.kv, lambda x, y: total(x[1], y[1]) or eq(x[1], y[1]) and total(x[0], y[0]))))
        elif k == 2: self.show(f"{A}.keys", lambda: S([k for k, _ in a.kv])); self.show(f"{A}.values", lambda: [v for _, v in a.kv])
        elif k == 3: self.show(f"{A}.filter(k, v -> v > 3)", lambda: M([x for x in a.kv if x[1] > 3]))
        elif k == 4: self.show(f"{A}.set({V}, 7)", lambda: self.mset(a, v, 7))
        elif k == 5: self.show(f"{A}.del({V})", lambda: M([x for x in a.kv if not eq(x[0], v)]))
        elif k == 6: self.show(f"{A}.toList", lambda: [list(x) for x in a.kv]); self.show(f"{A}.toList.toMap" if False else f"{A}.size", lambda: len(a.kv))
        elif k == 7: b = M(r.sample(a.kv, len(a.kv))); self.show(f"{A} == {text(b)}", lambda: True); self.show(f"[|{A}, {text(b)}|].size", lambda: 1)
        else: self.show(f"{A}.map(k, v -> v * 2)", lambda: [x[1] * 2 for x in a.kv])
    def mset(self, a, k, v): b = M(a.kv); b.set(k, v); return b
    def mutable(self):
        """a run of changes to one MutableList"""
        r = self.r; xs = self.ints(); n = f"m{len(self.src)}"; self.src.append(f"{n} = {text(xs)}.mutable")
        def go(code, f):
            self.show(code, f); self.src.append(f"p({n}.toList)"); self.out.append("[" + text(xs) + "]")
        for _ in range(r.randrange(2, 7)):
            k = r.randrange(11); v = self.small(); V = text(v); i = r.randrange(1, len(xs) + 3); w = self.mixed()
            if k == 0: go(f"{n}.add({V}, 1).size", lambda: (xs.extend([v, 1]), len(xs))[1])
            elif k == 1:
                def rem():
                    if i > len(xs): raise E()
                    return xs.pop(i - 1)
                go(f"{n}.remove({i})", rem)
            elif k == 2: go(f"{n}.pop", lambda: xs.pop() if xs else U)
            elif k == 3 and i <= len(xs) + 1: go(f"{n}.insert({i}, {V}, 5).size", lambda: (xs.__setitem__(slice(i - 1, i - 1), [v, 5]), len(xs))[1])
            elif k == 4: go(f"{n}.reverseInPlace.size", lambda: (xs.reverse(), len(xs))[1])
            elif k == 5 and not ties(xs): go(f"{n}.sortInPlace.size", lambda: (xs.__setitem__(slice(None), order(xs)), len(xs))[1])
            elif k == 6: go(f"{n}.filterInPlace(x -> x != {V}).size", lambda: (xs.__setitem__(slice(None), [x for x in xs if not eq(x, v)]), len(xs))[1])
            elif k == 7 and len(xs) >= 2: a = r.randrange(1, len(xs)); b = r.randrange(a, len(xs) + 1); go(f"{n}.splice({a}, {b}, {text(w)}).size", lambda: (xs.__setitem__(slice(a - 1, b), w), len(xs))[1])
            elif k == 8: go(f"{n}.addAll({text(w)}).size", lambda: (xs.extend(w), len(xs))[1])
            elif k == 9 and i <= len(xs) and num(xs[i - 1]): go(f"({n}[{i}] += 2)", lambda: (xs.__setitem__(i - 1, arith("+", xs[i - 1], 2)), xs[i - 1])[1])
            elif k == 10: self.src.append(f"{n}[{i}] = {V}"); xs.extend([None] * (i - len(xs))); xs[i - 1] = v; self.src.append(f"p({n}.toList)"); self.out.append("[" + text(xs) + "]")
    def mutmap(self):
        r = self.r; m = M(); n = f"m{len(self.src)}"; self.src.append(f"{n} = Map.mutable(default=0)")
        sorted_ = lambda: S([])
        for _ in range(r.randrange(2, 9)):
            v = self.small(); V = text(v); k = r.randrange(4)
            if k == 0: self.show(f"{n}[{V}]", lambda: m.get(v, 0))
            elif k == 1: self.show(f"({n}[{V}] += 3)", lambda: (m.set(v, m.get(v, 0) + 3), m.get(v))[1])
            elif k == 2:
                def dele():
                    x = m.get(v); m.kv = [q for q in m.kv if not eq(q[0], v)]; return x
                self.show(f"{n}.del({V})", dele)
            else: self.src.append(f"{n}[{V}] = 4"); m.set(v, 4)
            self.show(f"{n}.size", lambda: len(m.kv))
        self.show(f"{n}.toMap == {text(m)}", lambda: True)

def make(seed, n=25):
    m = Make(seed)
    for _ in range(n): m.pick()
    return PRELUDE + "\n".join(m.src) + "\nnull\n", "\n".join(m.out) + "\n"

def check(seed):
    r = gen.compare(*make(seed))
    if r is True: return None
    src, want, got = r; w, g = want.split("\n"), got.split("\n"); lines = [l for l in src[len(PRELUDE):].split("\n") if l.startswith("p(")]
    for i, (a, b) in enumerate(zip(w, g)):
        if a != b: return seed, lines[i] if i < len(lines) else "", a, b
    return seed, "", "", got[-300:]

if __name__ == "__main__":
    if len(sys.argv) < 3: print(make(int(sys.argv[1]))[0], end=""); sys.exit()
    lo, hi = int(sys.argv[1]), int(sys.argv[2]); bad = 0
    with concurrent.futures.ProcessPoolExecutor() as ex:
        for r in ex.map(check, range(lo, hi), chunksize=8):
            if r:
                bad += 1
                if bad <= 25: print(f"seed {r[0]}: {r[1][:160]}\n    want {r[2][:160]}\n    got  {r[3][:160]}")
    print(hi - lo, "programs ran,", bad, "differ"); sys.exit(1 if bad else 0)
