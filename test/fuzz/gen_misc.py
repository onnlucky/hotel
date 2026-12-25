#!/usr/bin/env python3
"""More random programs, checked against Python: json, regexes, bytes, floats, tasks sharing values.

gen_misc.py FROM TO, or SEED to print one. gen_misc.py --quota FROM TO runs the programs of gen.py with a
random limit on calls, depth or time: they have to end, with an error or without, and never crash."""
import concurrent.futures, json, math, os, random, re, subprocess, sys, tempfile
import gen
import gen_values
from gen_values import PRELUDE, D, M

def text(v):
    t = gen_values.text(v)
    return t.replace("\t", "\\t").replace("\r", "\\r").replace("\x01", "\\u0001").replace("\x7f", "\\u007f")

def lit(v):
    """a value of json as hotel code"""
    if isinstance(v, dict): return "{" + ", ".join(k + "=" + lit(x) for k, x in v.items()) + "}" if v else "{}"
    if isinstance(v, list): return "[" + ", ".join(map(lit, v)) + "]"
    return text(v)
class Make:
    def __init__(s, seed): s.r = random.Random(seed); s.src = []; s.out = []
    def show(s, code, v): s.src.append(f"p({code})"); s.out.append("[" + text(v) + "]" if v != "ERR" else "ERR")
    def chars(s): r = s.r; return "".join(r.choice('ab cé€😀"\\\n\t/\u0001\u007f{}[]:,0') for _ in range(r.choice([0, 1, 3, 8, 40])))
    def value(s, d=3):
        r = s.r; k = r.randrange(9 if d else 6)
        if k == 0: return r.choice([True, False, None])
        if k < 3: return r.choice([0, -1, r.randrange(-999, 999), r.randrange(-10 ** 25, 10 ** 25)])
        if k < 6: return s.chars()
        if k < 8: return [s.value(d - 1) for _ in range(r.randrange(5))]
        return {r.choice("abcdef") + r.choice(["", "x", "1"]): s.value(d - 1) for _ in range(r.randrange(5))}
    def json(s):
        r = s.r; v = [s.value(), s.value()]
        s.src.append("j = json.parse(" + text(json.dumps(v, ensure_ascii=r.random() < .5, indent=r.choice([None, 2]))).replace("$", "$$") + ")")
        s.src.append(f"k = {lit(v)}"); s.show("j == k", True)
        s.show("json.parse(json.toString(k)) == k", True); s.src.append("print json.toString(k)"); s.out.append("json " + json.dumps(v))
        t = json.dumps(v); t = t[:r.randrange(len(t))]      # cut short (what else is not json, hotel may take)
        s.src.append("p(json.parse(" + text(t) + "))"); s.out.append("ERR")
    def regex(s):
        r = s.r
        def one(d=2):
            k = r.randrange(9 if d else 5)
            if k < 2: return r.choice("abc")
            if k == 2: return r.choice(["[ab]", "[^a]", "[b-c]", "[0-9]", "[[:digit:]]"])
            if k == 3: return "."
            if k == 4: return r.choice(["1", "é", "\\."])
            if k < 7: return "(" + alt(d - 1) + ")"
            return one(0) + r.choice(["*", "+", "?", "{2}", "{1,2}"])
        def cat(d): return "".join(one(d) for _ in range(r.randrange(1, 4)))
        def alt(d): return "|".join(cat(d) for _ in range(r.choice([1, 1, 2, 3])))
        e = r.choice(["", "", "^"]) + ("(" + alt(2) + ")") + r.choice(["", "", "$"])
        c = re.compile(e.replace("[[:digit:]]", "[0-9]"), re.S)
        for _ in range(3):
            t = "".join(r.choice("aabbc1é. ") for _ in range(r.choice([0, 2, 5, 12]))); found = None
            for i in range(len(t) + 1):     # posix: the longest of the matches that start first
                ends = [j for j in range(i, len(t) + 1) if (i == 0 or e[0] != "^") and (j == len(t) or e[-1] != "$") and c.fullmatch(t[i:j])]
                if ends: found = (i, ends[-1]); break
            s.src.append(f"a, b = Regex({text(e)}).find({text(t)}); p([a, b])")
            s.out.append("[" + text([found[0] + 1, found[1]] if found else [None, None]) + "]")
    def bytes(s):
        r = s.r; b = [r.choice([0, 255, 97, 98, r.randrange(256)]) for _ in range(r.choice([0, 1, 4, 20]))]; c = b[:]; n = f"b{len(s.src)}"
        s.src.append(f"{n} = Bytes({text(b)}).mutable"); q = lambda x: f"Bytes({', '.join(map(str, x))})"
        for _ in range(5):
            k = r.randrange(8); v = r.randrange(256); i = r.randrange(1, len(c) + 4); u = s.chars()
            if k == 0: s.src.append(f"{n}.add({v}, {text(u)})"); c += [v, *u.encode()]
            elif k == 1: s.src.append(f"{n}[{i}] = {v}"); c += [0] * (i - len(c)); c[i - 1] = v
            elif k == 2 and i <= len(c) + 1: s.src.append(f"{n}.insert({i}, {v})"); c.insert(i - 1, v)
            elif k == 3 and i <= len(c): s.show(f"{n}.remove({i})", c.pop(i - 1))
            elif k == 4: s.src.append(f"{n}.reverseInPlace"); c.reverse()
            elif k == 5: s.show(f"{n}.find({v})", c.index(v) + 1 if v in c else None)
            elif k == 6: s.show(f"({n} + {text(u)}) == {q(c + list(u.encode()))}", True)
            else: j = r.randrange(1, len(c) + 3); s.show(f"{n}[{i}:{j}].toList", c[i - 1:max(j, i - 1)])
            s.show(f"{n}.toHex", bytes(c).hex())
        s.show(f"String({n}.toBytes)", bytes(c).decode("utf8", "replace")) if all(x < 128 and x not in (13,) and 32 <= x for x in c) else None
        t = s.chars(); s.show(f"String({text(t)}.toBytes)", t)
    def floats(s):
        r = s.r; f = lambda: r.choice([0.5, 0.1, 3.0, 1e-9, 1e22, r.uniform(-5, 5), r.uniform(-1e6, 1e6), float(r.randrange(-9, 9)), 2.0 ** r.randrange(-60, 90)]); F = lambda x: f'Float("{x!r}")'
        for _ in range(4):
            a, b = f(), f(); op = r.choice(["+", "-", "*", "/", "%", "//"])
            if op in "//%" and b == 0: continue
            v = {"+": lambda: a + b, "-": lambda: a - b, "*": lambda: a * b, "/": lambda: a / b, "%": lambda: a % b, "//": lambda: a // b}[op]()
            s.show(f"{F(a)} {op} {F(b)} == {F(float(v))}", True); s.show(f'Float("${F(a).replace("Float", "(Float").replace(chr(34), chr(39))})") == {F(a)}', True)
            s.show(f"[{F(a)} < {F(b)}, {F(a)} == {F(b)}]", [a < b, a == b]); n = r.randrange(-99, 99); s.show(f"{F(a)} * {n} == {F(a * n)}" if n >= 0 else f"{F(a)}.floor == {math.floor(a)}", True)
    def tasks(s):
        """tasks that change the same values, each change one message: what comes out does not depend on their order"""
        r = s.r; n = len(s.src); tot = dict(v=0, m={}, l=[], c=0, o=0); w = []
        for t in range(r.randrange(2, 9)):
            b = []
            for _ in range(r.randrange(1, 7)):
                k = r.randrange(9); d = r.randrange(1, 9); q = r.choice("abc")
                if k == 0: b.append(f"v{n} += {d}"); tot["v"] += d
                elif k == 1: b.append(f'm{n}["{q}"] += {d}'); tot["m"][q] = tot["m"].get(q, 0) + d
                elif k == 2: b.append(f"l{n}.add({d})"); tot["l"].append(d)
                elif k == 3: b.append(f"c{n}.slow({d})"); tot["c"] += d + 1
                elif k == 4: b.append(f"c{n}.n += {d}"); tot["c"] += d
                elif k == 5: b.append("Task.yield")
                elif k == 6: b.append(f"{d * 40}.times: v{n} += 1"); tot["v"] += d * 40
                elif k == 7: b.append(f"Task.waitAll(!(c{n}.slow({d})), !(l{n}.add({d})))"); tot["c"] += d + 1; tot["l"].append(d)
                else: b.append("Task.sleep(0.001)")
            fail = r.random() < .2
            w.append((b, t, fail))
        s.src += [f"var v{n} = 0", f"m{n} = Map.mutable(default=0)", f"l{n} = List.mutable", f"mutable class C{n}(var n(=0)):", "    slow = d ->", "        was = n", "        Task.yield", "        n = was + d" if False else "        this.n = was + d", "        Task.yield", "        n += 1", f"c{n} = C{n}()"]
        for b, t, fail in w: s.src += [f"t{n}_{t} = !("] + ["    " + x for x in b] + ["    throw 7" if fail else f"    {t}", ")"]
        for b, t, fail in r.sample(w, len(w)): s.show(f"t{n}_{t}.value", "ERR" if fail else t)
        s.show(f"[v{n}, c{n}.n, l{n}.toList.sort]", [tot["v"], tot["c"], sorted(tot["l"])]); s.show(f"m{n}.toMap == {text(M(tot['m'].items()))}", True)
def make(seed):
    m = Make(seed)
    for _ in range(12): m.r.choice([m.json, m.regex, m.bytes, m.floats, m.tasks])()
    return PRELUDE + "\n".join(m.src) + "\nnull\n", "\n".join(m.out) + "\n"
def check(seed):
    r = gen.compare(*make(seed))
    if r is True: return None
    if r is None: return seed, "", "", "deadlock"
    w, g = r[1].split("\n"), r[2].split("\n"); lines = [l for l in r[0][len(PRELUDE):].split("\n") if "p(" in l or l.startswith("print ")]
    for i, (a, b) in enumerate(zip(w, g)):
        if a.startswith("json "):
            try: a, b = json.loads(a[5:]), json.loads(b)
            except ValueError: pass
        if a != b and (a, b) != ("", "exit 0"): return seed, lines[i] if i < len(lines) else "", a, b
    return None if len(w) == len(g) or r[2].endswith("exit 0") and len(w) + 1 == len(g) else (seed, "", "", r[2][-300:])
def quota(seed):
    src, _ = gen.make(seed); r = random.Random(seed)
    how = r.choice([str(r.choice([1, 10, 100, 1000, r.randrange(1, 5000)])), f"depth={r.randrange(1, 40)}", f"time={r.choice([0.0001, 0.001, 0.01])}"])
    src = "t = Task.new(" + how + ")\nt.run:\n" + "\n".join("    " + l if l.strip() else l for l in src.split("\n")) + "\nprint(try((t.value; 1), 2))\nnull\n"
    with tempfile.NamedTemporaryFile("w", suffix=".tl", delete=False) as f: f.write(src)
    try: p = subprocess.run([gen.TL, f.name], capture_output=True, timeout=20); out = p.stdout.decode("utf8", "replace"); end = out.split("\n")[-2:-1]
    except subprocess.TimeoutExpired: return seed, how, "", "TIMEOUT"
    finally: os.unlink(f.name)
    return None if p.returncode == 0 and end and end[0] in "12" else (seed, how, p.returncode, out[-200:] + p.stderr.decode()[-300:])
def main():
    sys.setrecursionlimit(20000); a = sys.argv[1:]; f = check
    if a[0] == "--quota": f = quota; a = a[1:]
    if len(a) < 2: print(make(int(a[0]))[0], end=""); return 0
    lo, hi = int(a[0]), int(a[1]); bad = 0
    with concurrent.futures.ProcessPoolExecutor(initializer=sys.setrecursionlimit, initargs=(20000,)) as ex:
        for r in ex.map(f, range(lo, hi), chunksize=4):
            if r:
                bad += 1
                if bad <= 12: print(f"seed {r[0]}: {r[1][:200]}\n    want {str(r[2])[:200]}\n    got  {r[3][:300]}")
    print(hi - lo, "programs ran,", bad, "differ"); return 1 if bad else 0
if __name__ == "__main__": sys.exit(main())
