#!/usr/bin/env python3
"""Random hotel programs, checked against an interpreter of the same program in Python.

gen.py SEED            print the program of a seed (and with --out what it should print)
gen.py FROM TO [--keep DIR] [--size N]   run the seeds, keep the programs that differ
gen.py --reduce SEED...                  make the programs of the seeds as small as they go

A program is a tree: `emit` writes it as hotel, `run` does what it should do. The names say what kind
of value they hold: i ints, b booleans, s strings, l lists of ints, v vars, m mutable lists, f functions."""
import os, random, subprocess, sys, tempfile, concurrent.futures

here = os.path.dirname(os.path.abspath(__file__))
TL = os.environ.get("TL", os.path.join(here, "../../tl"))

RUNNER = [os.path.join(here, "traced.tl")] if os.environ.get("TRACED") else []     # TRACED=1: as the live editor runs it

PRELUDE = '''show = e -> if(isString(e) or isNumber(e) or isList(e), "$e", if("$e".find("deadlock: "), "DEADLOCK", "ERR"))
tr = n, v -> print("  t$n"); v
rep = n ->
    b = args["block"]
    var i = 0
    while i < n:
        i += 1
        b(i)
    n * 10
guarded = ->
    catch: e -> print "guarded", show(e); -7
    args.block(3)
apply = f, x -> f(x)
'''

class Undef: pass
UNDEF = Undef()
class HErr(Exception):
    def __init__(self, v): self.v = v
class Err: pass            # an Error of the VM itself
class Ret(Exception):
    def __init__(self, to, v): self.to = to; self.v = v
class Brk(Exception):
    def __init__(self, to): self.to = to
class Cont(Exception):
    def __init__(self, to): self.to = to
class Steps(Exception): pass

def truthy(v): return not (v is None or v is False or v is UNDEF)
def text(v, inner=False):
    if v is None: return "null"
    if v is UNDEF: return "undefined"
    if v is True: return "true"
    if v is False: return "false"
    if isinstance(v, str): return '"' + v + '"' if inner else v
    if isinstance(v, (list, tuple)): return "[" + ", ".join(text(x, True) for x in v) + "]"
    if isinstance(v, ML): return "*" + text(v.xs) if inner else text(v.xs)
    if isinstance(v, Obj):
        c = v.cls
        return ("*" if c.mutable else "") + c.name + "(" + ", ".join(f"{n}={text(v.f[n], True)}" for n in c.order) + ")"
    return str(v)
def show(v):
    return text(v) if isinstance(v, (str, int, list)) and not isinstance(v, bool) else "ERR"
class ML:
    def __init__(self, xs): self.xs = xs
class Obj:
    def __init__(self, cls): self.cls = cls; self.f = {}
def eq(a, b):
    if isinstance(a, bool) or isinstance(b, bool) or a is None or b is None: return a is b
    if isinstance(a, Obj) and isinstance(b, Obj):
        if a is b: return True
        return not a.cls.mutable and a.cls is b.cls and all(eq(a.f[n], b.f[n]) for n in a.cls.order)
    if type(a) != type(b): return False
    if isinstance(a, list): return len(a) == len(b) and all(eq(x, y) for x, y in zip(a, b))
    return a == b

class Env:
    __slots__ = ("vars", "up", "ret", "loop", "this")
    def __init__(self, up=None):
        self.vars = {}; self.up = up
        if up: self.ret = up.ret; self.loop = up.loop; self.this = up.this
        else: self.ret = None; self.loop = None; self.this = None
    def get(self, n):
        e = self
        while e:
            if n in e.vars: return e.vars[n]
            e = e.up
        raise KeyError(n)
    def set(self, n, v):
        e = self
        while e:
            if n in e.vars: e.vars[n] = v; return
            e = e.up
        raise KeyError(n)

class Fn:
    def __init__(self, params, body, env, name="", block=False, this=None):
        self.params = params; self.body = body; self.env = env; self.name = name; self.block = block; self.this = this

PREC = {"or": 1, "xor": 2, "and": 3, "not": 4, "==": 5, "!=": 5, "<": 5, "<=": 5, ">": 5, ">=": 5,
        "+": 9, "-": 9, "*": 10, "//": 10, "%": 10}

# ---- running ----
class Machine:
    def __init__(self, limit=60000):
        self.out = []; self.steps = 0; self.limit = limit; self.depth = 0; self.making = 0
    def tick(self):
        self.steps += 1
        if self.steps > self.limit: raise Steps()
    def print(self, *vs): self.out.append(" ".join(text(v) for v in vs))
    def call(self, f, args, names=None, block=None):
        self.tick()
        self.depth += 1
        if self.depth > 150: raise Steps()
        try:
            env = Env(f.env)
            if f.this is not None: env.this = f.this
            if not f.block: env.ret = env; env.loop = None
            names = names or [None] * len(args)
            pos = [a for a, n in zip(args, names) if n is None]
            named = {n: a for a, n in zip(args, names) if n}
            for p, d in f.params:
                if p in named: v = named[p]
                elif pos: v = pos.pop(0)
                elif d is not None: v = self.ev(d, env)
                else: v = UNDEF
                env.vars[p] = v
            if f.block: return self.body(f.body, env)
            try: return self.body(f.body, env)
            except Ret as r:
                if r.to is env: return r.v
                raise
        finally: self.depth -= 1
    def round(self, f, args):
        """a round of a loop whose block is f"""
        try: self.call(f, args)
        except Cont as c:
            if c.to is not f: raise
    def body(self, stmts, env, i=0):
        v = None
        while i < len(stmts):
            s = stmts[i]; i += 1
            if s[0] == "catch":
                try: return self.body(stmts, env, i)
                except HErr as e:
                    h = Env(env); h.vars[s[1]] = e.v
                    return self.body(s[2], h)
            v = self.st(s, env)
        return v
    def blockfn(self, params, body, env):
        f = Fn(params, body, None, block=True)
        e = Env(env); e.loop = f
        f.env = e
        return f
    def loop(self, f, rounds):
        try:
            for args in rounds: self.round(f, args)
        except Brk as b:
            if b.to is not f: raise
        return None
    def st(self, s, env):
        self.tick()
        k = s[0]
        if k == "expr": return self.ev(s[1], env)
        if k in ("let", "var"): v = self.ev(s[2], env); env.vars[s[1]] = v; return v
        if k == "set": v = self.ev(s[2], env); env.set(s[1], v); return v
        if k == "opset":
            v = self.ev(s[3], env); n = self.arith(s[2], env.get(s[1]), v); env.set(s[1], n); return n
        if k == "multi":
            vs = self.ev(s[2], env)
            vs = list(vs) if isinstance(vs, tuple) else [vs]
            for j, n in enumerate(s[1]): env.vars[n] = vs[j] if j < len(vs) else None
            return None
        if k == "print": self.print(*[first(self.ev(e, env)) for e in s[1]]); return None
        if k == "return":
            vs = [self.ev(e, env) for e in s[1]]
            raise Ret(env.ret, None if not vs else vs[0] if len(vs) == 1 else tuple(first(v) for v in vs))
        if k == "goto": raise Ret(env.ret, self.ev(s[1], env))
        if k == "break": raise Brk(env.loop)
        if k == "continue": raise Cont(env.loop)
        if k == "throw": raise HErr(first(self.ev(s[1], env)))
        if k == "postif":
            c = truthy(self.ev(s[2], env))
            return self.st(s[1], Env(env)) if c == (s[3] == "if") else None
        if k == "if":
            for c, b in s[1]:
                if c is None or truthy(self.ev(c, env)): return self.body(b, Env(env))
            return None
        if k == "def": env.vars[s[1]] = Fn(s[2], s[3], env, s[1]); return None
        if k == "times": n = self.ev(s[1], env); return self.loop(self.blockfn(s[2], s[3], env), ([i] for i in range(1, n + 1)))
        if k == "to":
            a = self.ev(s[1], env); b = self.ev(s[2], env)
            return self.loop(self.blockfn(s[3], s[4], env), ([i] for i in (range(a, b + 1) if a <= b else range(b, a + 1))))
        if k == "each":
            xs = self.ev(s[1], env); xs = xs.xs if isinstance(xs, ML) else xs
            return self.loop(self.blockfn(s[2], s[3], env), ([x, i + 1][:len(s[2])] for i, x in enumerate(xs)))
        if k == "while":     # var counter, limit: while c < n and cond: c += 1; body
            f = self.blockfn([], s[2], env)
            def rounds():
                while truthy(self.ev(s[1], env)): yield []
            return self.loop(f, rounds())
        if k == "loop":
            f = self.blockfn([], s[1], env)
            def rounds():
                while True: yield []
            return self.loop(f, rounds())
        if k == "blockcall":  # rep n: i -> body / guarded: x -> body
            args = [self.ev(a, env) for a in s[2]]
            f = self.blockfn(s[3], s[4], env)
            if s[1] == "guarded": f.env.loop = env.loop
            try:
                if s[1] == "rep":
                    for i in range(1, args[0] + 1): self.round(f, [i])
                    return args[0] * 10
                try: return self.callblock(f, [3])
                except HErr as e: self.print("guarded", show(e.v)); return -7
            except Brk as b:
                if b.to is not f: raise
                return args[0] * 10
        if k == "seti":
            m = env.get(s[1]); i = self.ev(s[2], env); v = first(self.ev(s[4], env))
            if s[3]: v = self.arith(s[3], m.xs[i - 1], v)
            m.xs[i - 1] = v; return v
        if k == "class": env.vars[s[1].name] = self.mkclass(s[1], env); return None
        if k == "setfield":
            o = env.this if s[1] is None else self.ev(s[1], env)
            v = self.ev(s[4], env)
            o.f[s[2]] = self.arith(s[3], o.f[s[2]], v) if s[3] else v
            return o.f[s[2]]
        raise Exception(k)
    def callblock(self, f, args):
        try: return self.call(f, args)
        except Cont as c:
            if c.to is not f: raise
            return None
    def mkclass(self, c, env):
        r = Cls(); r.d = c; r.name = c.name; r.mutable = c.mutable; r.env = env
        r.base = env.get(c.base) if c.base else None
        r.order = (list(r.base.order) if r.base else []) + [f for f in c.args if f not in (r.base.order if r.base else [])] + [n for n, _ in c.fields]
        return r
    def construct(self, cls, args, o):
        env = Env(cls.env); env.this = o; env.ret = env; env.loop = None
        d = cls.d
        for n, a in zip(d.cargs, args): env.vars[n] = a
        if cls.base:
            self.making += 1
            try: base = [first(self.ev(e, env)) for e in d.baseargs]
            finally: self.making -= 1
            self.construct(cls.base, base, o)
        for n in d.args: o.f[n] = env.vars[n]
        self.making += 1
        try:
            for n, e in d.fields: o.f[n] = first(self.ev(e, env))
        finally: self.making -= 1
    def method(self, o, cls, name, args):
        while cls:
            for n, ps, body in cls.d.methods:
                if n == name:
                    f = Fn(ps, body, cls.env, name, this=(o, cls)); f.this = o
                    e = Env(cls.env); e.this = o; e.vars["$cls"] = cls; f.env = e
                    return self.call(f, args)
            cls = cls.base
        raise Exception("no method " + name)
    def arith(self, op, a, b):
        a = first(a); b = first(b)
        if op == "+" and (isinstance(a, str) or isinstance(b, str)): return text(a) + text(b)
        if a is UNDEF or b is UNDEF: return a if a is UNDEF else b
        if op == "+" and isinstance(a, list) and isinstance(b, list): return a + b
        if type(a) != int or type(b) != int: raise HErr(Err())
        if op == "+": return a + b
        if op == "-": return a - b
        if op == "*":
            r = a * b
            if abs(r) > 10 ** 60: raise Steps()
            return r
        if b == 0: raise HErr(Err())
        return a // b if op == "//" else a % b
    def ev(self, e, env):
        self.tick()
        k = e[0]
        if k == "lit": return e[1]
        if k == "ref": return env.get(e[1])
        if k == "list": return [first(self.ev(x, env)) for x in e[1]]
        if k == "tr": self.out.append(f"  t{e[1]}"); return self.ev(e[2], env) if False else self.late(e, env)
        if k == "bin": a = self.ev(e[2], env); b = self.ev(e[3], env); return self.arith(e[1], a, b)
        if k == "cmp":
            a = first(self.ev(e[2], env)); b = first(self.ev(e[3], env)); op = e[1]
            if op == "==": return eq(a, b)
            if op == "!=": return not eq(a, b)
            if type(a) != type(b) or type(a) not in (int, str): raise HErr(Err())
            return {"<": a < b, "<=": a <= b, ">": a > b, ">=": a >= b}[op]
        if k == "and": a = self.ev(e[1], env); return self.ev(e[2], env) if truthy(a) else a
        if k == "or": a = self.ev(e[1], env); return a if truthy(a) else self.ev(e[2], env)
        if k == "xor": a = truthy(self.ev(e[1], env)); return a != truthy(self.ev(e[2], env))
        if k == "not": return not truthy(self.ev(e[1], env))
        if k == "neg":
            a = first(self.ev(e[1], env))
            if type(a) is not int: raise HErr(Err())
            return -a
        if k == "iff": return self.ev(e[2], env) if truthy(self.ev(e[1], env)) else self.ev(e[3], env)
        if k == "guards":     # written in ( ): a return in it gives its value
            n = Env(env); n.ret = n
            try:
                for c, x in e[1]:
                    if c is None or truthy(self.ev(c, n)): return self.body(x, Env(n))
            except Ret as r:
                if r.to is n: return r.v
                raise
            return None
        if k == "scope":
            n = Env(env); n.ret = n
            try: return self.body(e[1], n)
            except Ret as r:
                if r.to is n: return r.v
                raise
        if k == "call":
            f = env.get(e[1])
            return self.call(f, [first(self.ev(a, env)) for a in e[2]], e[3])
        if k == "fn": return Fn(e[1], e[2], env)
        if k == "apply": f = self.ev(e[1], env); return self.call(f, [first(self.ev(e[2], env))])
        if k == "task":
            if self.making: raise Steps()        # it waits for the object being made if it uses it: a deadlock
            return self.ev(e[1], env)
        if k == "str": return "".join(p if isinstance(p, str) else text(first(self.ev(p, env))) for p in e[1])
        if k == "size": v = self.ev(e[1], env); return len(v.xs if isinstance(v, ML) else v)
        if k == "index":
            v = self.ev(e[1], env); i = self.ev(e[2], env); v = v.xs if isinstance(v, ML) else v
            if type(i) != int: raise HErr(Err())
            if i > 0 and i <= len(v): return v[i - 1]
            if i < 0 and -i <= len(v): return v[i]
            return UNDEF
        if k == "slice":
            v = self.ev(e[1], env); return v[e[2] - 1:] if e[3] is None else v[e[2] - 1:e[3]]
        if k in ("map", "filter", "sortby"):
            xs = self.ev(e[1], env); f = self.blockfn(e[2], e[3], env) if e[4] else Fn(e[2], e[3], env)
            xs = list(xs.xs) if isinstance(xs, ML) else xs
            r = []
            try:
                for i, x in enumerate(xs):
                    try: v = first(self.call(f, [x, i + 1][:len(e[2])]))
                    except Cont as c:
                        if c.to is not f: raise
                        continue
                    if k == "map": r.append(v)
                    elif truthy(v): r.append(x)
            except Brk as b:
                if b.to is not f: raise
                raise Steps()       # not sure what it gives
            return r
        if k == "reduce":
            xs = self.ev(e[1], env); a = self.ev(e[2], env); f = Fn(e[3], e[4], env)
            for x in xs: a = first(self.call(f, [a, x]))
            return a
        if k == "lm":
            xs = self.ev(e[2], env); xs = xs.xs if isinstance(xs, ML) else xs; m = e[1]
            if m == "sort": return sorted(xs)
            if m == "reverse": return xs[::-1]
            if m == "sum":
                if any(type(x) is not int for x in xs): raise HErr(Err())
                return sum(xs)
            if m == "toList": return list(xs)
            if m == "max": return max(xs) if xs else UNDEF
        if k == "mut": return ML(list(self.ev(e[1], env)))
        if k == "madd": m = env.get(e[1]); m.xs.append(first(self.ev(e[2], env))); return None
        if k == "new":
            c = env.get(e[1]); args = [first(self.ev(a, env)) for a in e[2]]
            o = Obj(c); self.construct(c, args, o); return o
        if k == "meth":
            o = self.ev(e[1], env); return self.method(o, o.cls, e[2], [first(self.ev(a, env)) for a in e[3]])
        if k == "self": return self.method(env.this, env.this.cls, e[1], [first(self.ev(a, env)) for a in e[2]])
        if k == "super":
            args = [first(self.ev(a, env)) for a in e[2]]
            return self.method(env.this, env.get("$cls").base, e[1], args)
        if k == "field": return self.ev(e[1], env).f[e[2]]
        if k == "myfield": return env.this.f[e[1]]
        raise Exception(k)
    def late(self, e, env):
        self.out.pop(); v = first(self.ev(e[2], env)); self.out.append(f"  t{e[1]}"); return v
class Cls: pass
class ClsDecl: pass
def first(v): return v[0] if isinstance(v, tuple) else v

# ---- writing ----
def ind(n): return "    " * n
class Writer:
    def __init__(self, rnd): self.r = rnd
    def params(self, ps, lvl): return ", ".join(p if d is None else f"{p}(={self.ex(d, lvl)})" for p, d in ps)
    def block(self, body, lvl):
        """a body after a `:` or `->`"""
        assert body and body[-1]
        if len(body) == 1 and self.simple(body[0]) and self.r.random() < 0.6:
            return " " + self.st(body[0], lvl)
        return "\n" + self.lines(body, lvl + 1)
    def simple(self, s):
        return s[0] in ("expr", "print", "return", "break", "continue", "throw", "opset", "set", "goto", "setfield")
    def lines(self, body, lvl):
        out = []
        for s in body:
            t = self.st(s, lvl)
            if t.startswith("-"): t = "(" + t + ")"     # else it may go on from the line above
            if self.r.random() < 0.05: out.append(ind(self.r.randrange(0, 5)) + "# a comment: x -> { ( \"")
            if self.r.random() < 0.05: out.append("")
            if self.r.random() < 0.04: t += "   (# more #)" if "\n" not in t and s[0] != "return" else ""
            out.append(ind(lvl) + t)
        return "\n".join(out)
    def st(self, s, lvl):
        k = s[0]; x = lambda e: self.ex(e, lvl)
        if k == "expr": return x(s[1])
        if k == "let": return f"{s[1]} = {self.val(s[2], lvl)}"
        if k == "var": return f"var {s[1]} = {self.val(s[2], lvl)}"
        if k == "set": return f"{s[1]} = {self.val(s[2], lvl)}"
        if k == "opset": return f"{s[1]} {s[2]}= {x(s[3])}"
        if k == "multi": return f"{', '.join(s[1])} = {x(s[2])}"
        if k == "print":
            a = ", ".join(x(e) for e in s[1])
            return f"print {a}" if s[1][0][0] in ("str", "ref") and "\n" not in a and self.r.random() < .6 else f"print({a})"
        if k == "return" and len(s[1]) > 1 and self.ex(s[1][0], lvl).startswith("("):
            return "return(" + ", ".join(x(e) for e in s[1]) + ")"
        if k == "return": return "return" + (" " + ", ".join(self.ex(e, lvl, 0 if len(s[1]) > 1 else 11) for e in s[1]) if s[1] else "")
        if k == "goto": return "goto(" + x(s[1]) + ")"
        if k in ("break", "continue"): return k
        if k == "throw":
            t = self.ex(s[1], lvl, 11); return "throw(" + t + ")" if t.startswith("(") else "throw " + t
        if k == "postif": return f"{self.st(s[1], lvl)} {s[3]} {x(s[2])}"
        if k == "if":
            out = ""
            for i, (c, b) in enumerate(s[1]):
                head = ("\n" + ind(lvl) + "else" if i else "") + ((" if " if i else "if ") + self.cond(c, lvl) if c is not None else "")
                out += head + ":" + self.block(b, lvl)
            return out
        if k == "def": return f"{s[1]} = {self.params(s[2], lvl)}{' ' if s[2] else ''}->" + self.block(s[3], lvl)
        if k == "times": return f"{self.atom(s[1], lvl)}.times:" + self.blk(s[2], s[3], lvl)
        if k == "to": return f"{self.atom(s[1], lvl)}.to({x(s[2])}):" + self.blk(s[3], s[4], lvl)
        if k == "each": return f"{self.atom(s[1], lvl)}.each:" + self.blk(s[2], s[3], lvl)
        if k == "while": return f"while {self.cond(s[1], lvl)}:" + self.block(s[2], lvl)
        if k == "loop": return "loop:" + self.block(s[1], lvl)
        if k == "blockcall":
            a = ", ".join(x(e) for e in s[2])
            return s[1] + (f"({a})" if a else "") + ":" + self.blk(s[3], s[4], lvl)
        if k == "catch": return f"catch: {s[1]} ->" + self.block(s[2], lvl)
        if k == "seti": return f"{s[1]}[{x(s[2])}] {s[3] or ''}= {x(s[4])}"
        if k == "setfield":
            t = s[2] if s[1] is None else self.atom(s[1], lvl) + "." + s[2]
            return f"{t} {s[3] or ''}= {x(s[4])}"
        if k == "class": return self.cls(s[1], lvl)
        raise Exception(k)
    def cls(self, c, lvl):
        out = ("mutable " if c.mutable else "") + f"class {c.name}(" + ", ".join(("" if a in c.args else "local ") + ("var " if a in c.vars else "") + a for a in c.cargs) + ")" + (":" if c.base or c.fields or c.methods else "")
        b = []
        if c.base: b.append(f"extend {c.base}({', '.join(self.ex(e, lvl + 1) for e in c.baseargs)})")
        parts = [("var " if n in c.vars else "") + f"{n} = {self.ex(e, lvl + 1)}" for n, e in c.fields]
        parts += [f"{n} = {self.params(ps, lvl + 1)}{' ' if ps else ''}->" + self.block(body, lvl + 1) for n, ps, body in c.methods]
        return out + "".join("\n" + ind(lvl + 1) + p for p in b + parts)
    def blk(self, params, body, lvl):
        return (" " + ", ".join(p for p, _ in params) + " ->" if params else "") + self.block(body, lvl)
    def val(self, e, lvl):
        """the right side of an assignment: guards and if may be there without parentheses"""
        if e[0] == "iff" and self.r.random() < .3: return f"if({self.ex(e[1], lvl)}, {self.ex(e[2], lvl)}, {self.ex(e[3], lvl)})"
        return self.ex(e, lvl)
    def cond(self, e, lvl):
        """`if (` starts the arguments of a call, where statements may not be"""
        t = self.ex(e, lvl)
        return "true and " + self.ex(e, lvl, 3, True) if t.startswith("if(") or t.startswith("(") and "\n" in t else t
    def atom(self, e, lvl):
        if e[0] == "lit" and type(e[1]) == int and e[1] >= 0 or e[0] in ("ref", "list", "call", "lm", "mut", "map", "filter"): return self.ex(e, lvl)
        if e[0] == "scope": return self.ex(e, lvl)
        return "(" + self.ex(e, lvl) + ")"
    def ex(self, e, lvl, above=0, right=False):
        """e, in parentheses when it binds less than what is around it (above)"""
        k = e[0]
        t = self.ex_(e, lvl)
        p = PREC.get(e[1] if k in ("bin", "cmp") else k, 12)
        if k == "neg" or k == "lit" and type(e[1]) == int and e[1] < 0: p = 8 if right or above > 9 else 12
        if k == "task": p = 0.5
        if p < above or p == above and (right or p == 5): return "(" + t + ")"
        if above and p < 12 and self.r.random() < .15: return "(" + t + ")"
        return t
    def ex_(self, e, lvl):
        k = e[0]; x = lambda q: self.ex(q, lvl); a = lambda q: self.atom(q, lvl)
        if k == "lit":
            v = e[1]
            return text(v, True)
        if k == "ref": return e[1]
        if k == "list": return "[" + ", ".join(x(q) for q in e[1]) + "]"
        if k == "tr": return f"tr({e[1]}, {x(e[2])})"
        if k in ("bin", "cmp"):
            p = PREC[e[1]]; return f"{self.ex(e[2], lvl, p)} {e[1]} {self.ex(e[3], lvl, p, True)}"
        if k in ("and", "or", "xor"): p = PREC[k]; return f"{self.ex(e[1], lvl, p)} {k} {self.ex(e[2], lvl, p, True)}"
        if k == "not": return "not " + self.ex(e[1], lvl, 4)
        if k == "neg": return "-(" + x(e[1]) + ")"
        if k == "iff": return f"if({x(e[1])}, {x(e[2])}, {x(e[3])})"
        if k == "guards":
            return "(" + ("\n" + ind(lvl) + " ").join("{ " + ("" if c is None else x(c)) + " }:" + self.block(b, lvl + 1) for c, b in e[1]) + ")"
        assert k != "scope" or e[1]
        if k == "scope": return "(\n" + self.lines(e[1], lvl + 1) + "\n" + ind(lvl) + ")"
        if k == "call":
            names = e[3] or [None] * len(e[2])
            return e[1] + "(" + ", ".join((n + "=" if n else "") + x(q) for q, n in zip(e[2], names)) + ")"
        if k == "fn": return "(" + ", ".join(p for p, _ in e[1]) + " ->" + self.block(e[2], lvl) + ")"
        if k == "apply": return f"apply({self.ex(e[1], lvl)}, {x(e[2])})"
        if k == "task": return f"(!{self.atom(e[1], lvl)}).value"
        if k == "str":
            out = ""
            for p in e[1]:
                if isinstance(p, str): out += p
                elif p[0] == "ref" and self.r.random() < .5: out += "$" + p[1] + ("$" if False else "")
                else: out += "$(" + x(p) + ")"
            return '"' + out + '"'
        if k == "size": return a(e[1]) + ".size"
        if k == "index": return f"{a(e[1])}[{x(e[2])}]"
        if k == "slice": return f"{a(e[1])}[{e[2]}:{'' if e[3] is None else e[3]}]"
        if k in ("map", "filter"):
            ps = ", ".join(p for p, _ in e[2])
            if e[4]: return f"({a(e[1])}.{k}: {ps} ->" + self.block(e[3], lvl) + ")"
            return f"{a(e[1])}.{k}({ps} ->" + self.block(e[3], lvl) + ")"
        if k == "reduce": return f"({a(e[1])}.reduce({x(e[2])}): {', '.join(p for p, _ in e[3])} ->" + self.block(e[4], lvl) + ")"
        if k == "lm": return a(e[2]) + "." + e[1]
        if k == "mut": return a(e[1]) + ".mutable"
        if k == "madd": return f"{e[1]}.add({x(e[2])})"
        if k == "new": return e[1] + "(" + ", ".join(x(q) for q in e[2]) + ")"
        if k == "meth": return a(e[1]) + "." + e[2] + ("(" + ", ".join(x(q) for q in e[3]) + ")" if e[3] or self.r.random() < .3 else "")
        if k == "self": return e[1] + ("(" + ", ".join(x(q) for q in e[2]) + ")" if e[2] or self.r.random() < .3 else "")
        if k == "super": return "super." + e[1] + ("(" + ", ".join(x(q) for q in e[2]) + ")" if e[2] or self.r.random() < .3 else "")
        if k == "field": return a(e[1]) + "." + e[2]
        if k == "myfield": return e[1] if self.r.random() < .7 else "this." + e[1]
        raise Exception(k)

# ---- making them up ----
class Scope:
    """what is there to use: names by kind, and where we are"""
    def __init__(self, up=None, **kw):
        self.up = up; self.names = []
        for a in ("infn", "inloop", "cls", "inclsfn", "nocatch"): setattr(self, a, kw.get(a, getattr(up, a, None)))
    def all(self, kind):
        s = self; r = []
        while s: r += [n for n, k in s.names if k == kind]; s = s.up
        return r
class Gen:
    def __init__(self, seed, size=30):
        self.r = random.Random(seed); self.n = 0; self.t = 0; self.fns = {}; self.classes = {}; self.budget = size
        self.size = size
    def name(self, p): self.n += 1; return f"{p}{self.n}"
    def chance(self, p): return self.r.random() < p
    def pick(self, *w): return self.r.choices([a for a, _ in w], [b for _, b in w])[0]
    # expressions
    def int(self, sc, d=3):
        r = self.r
        if d <= 0 or self.chance(.25):
            names = sc.all("i") + sc.all("v") * 2
            if names and self.chance(.7): return ("ref", r.choice(names))
            return ("lit", r.choice([0, 1, 2, 3, 4, 5, 7, 10, -1, -3, 100]))
        k = self.pick(("bin", 30), ("tr", 6), ("iff", 5), ("guards", 6), ("scope", 7), ("call", 16), ("apply", 5), ("task", 3), ("size", 4),
                      ("index", 5), ("reduce", 3), ("sum", 3), ("or", 3), ("meth", 9), ("neg", 2), ("field", 5), ("callv", 3))
        i = lambda: self.int(sc, d - 1)
        if k == "bin":
            op = self.pick(("+", 5), ("-", 4), ("*", 3), ("//", 1), ("%", 2))
            b = i() if op not in ("//", "%") or self.chance(.15) else ("lit", r.choice([2, 3, 7, -5]))
            return ("bin", op, i(), b)
        if k == "tr": self.t += 1; return ("tr", self.t, i())
        if k == "iff": return ("iff", self.bool(sc, d - 1), i(), i())
        if k == "neg": return ("neg", ("tr", 0, i())) if self.chance(.1) else ("neg", i())
        if k == "guards":
            g = [(self.bool(sc, d - 1), [("expr", self.int(Scope(sc), d - 2))]) for _ in range(r.randrange(1, 4))]
            return ("guards", g + [(None, [("expr", self.int(Scope(sc), d - 2))])])
        if k == "scope" and self.budget > 0: return self.scope(sc, "i")
        if k == "call": return self.callf(sc, d) or i()
        if k == "callv":
            f = sc.all("fv")
            if f: return ("call", r.choice(f), [i()], None)
        if k == "apply":
            p = self.name("i"); s = Scope(sc, infn=True, inloop=False); s.names.append((p, "i"))
            return ("apply", ("fn", [(p, None)], self.fbody(s, r.choice([1, 1, 2]))), i())
        if k == "task": return ("task", self.callf(sc, d) or ("scope", [("expr", i())]))
        if k == "size": return ("size", self.list(sc, d - 1) if self.chance(.6) else self.str(sc, d - 1))
        if k == "index":
            n = r.randrange(1, 4); return ("index", ("list", [i() for _ in range(n)]), ("lit", r.choice([1, n, -1, -n])))
        if k == "reduce":
            a, b = self.name("i"), self.name("i"); s = Scope(sc, infn=True, inloop=False); s.names += [(a, "i"), (b, "i")]
            return ("reduce", self.list(sc, d - 1), i(), [(a, None), (b, None)], [("expr", self.int(s, d - 1))])
        if k == "sum": return ("lm", "sum", self.list(sc, d - 1))
        if k == "or": return ("or", ("index", self.list(sc, d - 1), ("lit", r.choice([1, 2, 9, -4]))), i())
        if k == "meth":
            if sc.cls and self.chance(.6):
                ms = [m for m in sc.cls.callable]
                if ms: m = r.choice(ms); return ("self", m[0], [i() for _ in range(m[1])])
                if sc.cls.supers and sc.inclsfn: m = r.choice(sc.cls.supers); return ("super", m[0], [i() for _ in range(m[1])])
            if sc.cls and sc.cls.supers and sc.inclsfn: m = r.choice(sc.cls.supers); return ("super", m[0], [i() for _ in range(m[1])])
            o = self.obj(sc, d)
            if o: c = o[1]; m = r.choice(c.allm) if c.allm else None; return ("meth", o[0], m[0], [i() for _ in range(m[1])]) if m else i()
        if k == "field":
            if sc.cls and sc.inclsfn and self.chance(.7) and sc.cls.allf: return ("myfield", r.choice(sc.cls.allf))
            o = self.obj(sc, d)
            if o and o[1].allf: return ("field", o[0], r.choice(o[1].allf))
        return i()
    def obj(self, sc, d):
        os = sc.all("o")
        if os and self.chance(.7): n = self.r.choice(os); return ("ref", n), self.classes[self.objs[n]]
        cs = sc.all("c")
        if not cs: return None
        c = self.classes[self.r.choice(cs)]
        return ("new", c.name, [self.int(sc, d - 2) for _ in c.cargs]), c
    def callf(self, sc, d):
        fs = sc.all("f")
        if not fs: return None
        f = self.r.choice(fs); ps = self.fns[f]
        n = len(ps)
        while n and ps[n - 1][1] is not None and self.chance(.4): n -= 1
        args = [self.int(sc, d - 1) for _ in range(n)]; names = [None] * n
        if n and self.chance(.25):
            order = list(range(n)); self.r.shuffle(order)
            args = [args[i] for i in order]; names = [ps[i][0] for i in order]
        return ("call", f, args, names)
    def bool(self, sc, d=2):
        r = self.r
        k = self.pick(("cmp", 50), ("and", 8), ("or", 8), ("xor", 3), ("not", 6), ("lit", 3), ("eql", 3), ("scmp", 3)) if d > 0 else "cmp"
        if k == "cmp": return ("cmp", r.choice(["<", ">", "<=", ">=", "==", "!="]), self.int(sc, d - 1), self.int(sc, d - 1))
        if k in ("and", "or", "xor"): return (k, self.bool(sc, d - 1), self.bool(sc, d - 1))
        if k == "not": return ("not", self.bool(sc, d - 1))
        if k == "eql": return ("cmp", r.choice(["==", "!="]), self.list(sc, 1), self.list(sc, 1))
        if k == "scmp": return ("cmp", r.choice(["==", "!=", "<", ">"]), self.str(sc, 1), self.str(sc, 1))
        return ("lit", r.choice([True, False, None]))
    def str(self, sc, d=2):
        r = self.r; ss = sc.all("s")
        if ss and self.chance(.4): return ("ref", r.choice(ss))
        if d <= 0: return ("lit", r.choice(["", "a", "xyz", "hello", "é€"]))
        k = self.pick(("lit", 2), ("str", 5), ("cat", 2), ("slice", 1))
        if k == "lit": return ("lit", r.choice(["", "a", "xyz", "hello", "é€"]))
        if k == "cat": return ("bin", "+", self.str(sc, d - 1), self.any(sc, d - 1))
        if k == "slice": a = r.randrange(1, 4); return ("slice", self.str(sc, 0), a, r.choice([None, a, a + 2]))
        ps = []
        for _ in range(r.randrange(1, 4)): ps += [r.choice(["<", " ", "a=", "|", ""]), self.any(sc, d - 1), r.choice([".", " ", ")"])]
        return ("str", ps)
    def list(self, sc, d=2):
        r = self.r; ls = sc.all("l") + sc.all("m")
        if ls and self.chance(.45):
            n = r.choice(ls); return ("lm", "toList", ("ref", n)) if n[0] == "m" else ("ref", n)
        if d <= 0: return ("list", [self.int(sc, 0) for _ in range(r.randrange(0, 4))])
        k = self.pick(("list", 6), ("map", 4), ("filter", 2), ("lm", 2), ("slice", 1), ("cat", 1))
        if k == "list": return ("list", [self.int(sc, d - 1) for _ in range(r.randrange(0, 5))])
        if k == "lm": return ("lm", r.choice(["sort", "reverse"]), self.list(sc, d - 1))
        if k == "slice": a = r.randrange(1, 4); return ("slice", self.list(sc, d - 1), a, r.choice([None, a, a + 2]))
        if k == "cat": return ("bin", "+", self.list(sc, d - 1), self.list(sc, d - 1))
        p = [(self.name("i"), None)] + ([(self.name("i"), None)] if self.chance(.3) else [])
        block = self.chance(.35)
        s = Scope(sc, infn=False, inloop="map" if k == "map" else False, nocatch=False) if block else Scope(sc, infn=True, inloop=False)
        s.names += [(n, "i") for n, _ in p]
        if k == "filter": body = [("expr", self.bool(s, d - 1))]
        elif block: body = self.body(s, r.choice([0, 1, 2]), "i")
        else: body = self.fbody(s, r.choice([0, 0, 1, 2]))
        return (k, self.list(sc, d - 1), p, body, block)
    def any(self, sc, d=2):
        k = self.pick(("i", 6), ("b", 2), ("s", 2), ("l", 2), ("n", 1))
        return {"i": self.int, "b": self.bool, "s": self.str, "l": self.list}[k](sc, d) if k != "n" else ("lit", None)
    # bodies
    def scope(self, sc, kind):
        s = Scope(sc, infn="scope", nocatch=False)
        return ("scope", self.body(s, self.r.randrange(1, 4), kind))
    def fbody(self, s, n): return self.body(s, n, "i")
    def body(self, sc, n, kind=None):
        """n statements and, for a kind, a value of that"""
        out = []; caught = False
        for _ in range(n):
            if not caught and self.chance(.13) and not sc.nocatch:
                caught = True; e = self.name("e"); s = Scope(sc)
                b = [("print", [("lit", self.name("caught ")), ("call", "show", [("ref", e)], None)])] if self.chance(.7) else []
                b += self.jump(s) if self.chance(.35) else []
                if not b or b[-1][0] in ("print", "postif"): b += [("expr", self.int(s, 1))] if kind else [("print", [self.int(s, 1)])]
                if self.chance(.1): b.insert(len(b) - 1, ("throw", self.str(s, 1)) if self.chance(.5) else ("postif", ("throw", self.str(s, 1)), self.bool(s, 1), "if"))
                out.append(("catch", e, b))
            out += self.stmt(sc)
        if kind:
            k = self.pick(("e", 12), ("ret", 2), ("if", 3), ("guards", 2), ("goto", 1)) if self.budget > 0 else "e"
            if k == "ret" and sc.infn: out.append(("return", [self.int(sc, 2)]))
            elif k == "goto" and sc.infn is True and not sc.inloop: out.append(("goto", self.callf(sc, 2) or ("call", "tr", [("lit", 0), self.int(sc, 1)], None)))
            elif k == "if":
                self.budget -= 2
                bs = [(self.bool(sc), self.body(Scope(sc), self.r.randrange(0, 2), "i")) for _ in range(self.r.randrange(1, 3))]
                out.append(("if", bs + [(None, self.body(Scope(sc), self.r.randrange(0, 2), "i"))]))
            else: out.append(("expr", self.int(sc, 2)))
        return out
    def jump(self, sc):
        w = [("throw", 3)]
        if sc.infn: w.append(("return", 5))
        if sc.inloop: w += [("continue", 3)] + ([("break", 3)] if sc.inloop != "map" else [])
        k = self.pick(*w)
        s = (k,)
        if k == "throw": s = ("throw", self.pick((self.str(sc, 1), 2), (self.int(sc, 1), 2), (self.list(sc, 0), 1)))
        if k == "return": s = ("return", [self.int(sc, 2)])
        c = self.chance(.75)
        if not c: return [s]
        if self.chance(.5): return [("postif", s, self.bool(sc), self.r.choice(["if", "if", "unless"]))]
        return [("if", [(self.bool(sc), ([("print", [("lit", "jump"), self.int(sc, 1)])] if self.chance(.3) else []) + [s])])]
    def inner(self, sc, params=(), loop=True, n=None):
        s = Scope(sc, inloop=loop, nocatch=False); s.names += [(p, "i") for p in params]
        self.budget -= 2
        return self.body(s, n or self.r.randrange(1, 5 if self.budget > 0 else 2))
    def stmt(self, sc):
        r = self.r; self.budget -= 1
        big = 1 if self.budget > 0 else 0
        k = self.pick(("print", 18), ("let", 10), ("var", 6), ("set", 5), ("opset", 9), ("if", 9 * big), ("jump", 6 if sc.infn or sc.inloop else 1), ("times", 3 * big),
                      ("to", 3 * big), ("each", 4 * big), ("while", 4 * big), ("loop", 3 * big), ("rep", 3 * big), ("guarded", 3 * big), ("def", 5 * big), ("lets", 3), ("letl", 4),
                      ("mut", 3), ("madd", 4), ("seti", 3), ("multi", 2 * big), ("guards", 3 * big), ("class", (4 if not sc.cls else 0) * big), ("obj", 5), ("setf", 5),
                      ("fv", 2 * big), ("call", 2), ("probe", 3 * big))
        if k == "let": e = self.int(sc); n = self.name("i"); sc.names.append((n, "i")); return [("let", n, e)]
        if k == "lets": e = self.str(sc); n = self.name("s"); sc.names.append((n, "s")); return [("let", n, e)]
        if k == "letl": e = self.list(sc); n = self.name("l"); sc.names.append((n, "l")); return [("let", n, e)]
        if k == "var": e = self.int(sc); n = self.name("v"); sc.names.append((n, "v")); return [("var", n, e)]
        if k == "mut": e = self.list(sc); n = self.name("m"); sc.names.append((n, "m")); return [("let", n, ("mut", e))]
        vs = sc.all("v"); ms = sc.all("m")
        if k == "set" and vs: return [("set", r.choice(vs), self.int(sc))]
        if k == "opset" and vs: return [("opset", r.choice(vs), self.pick(("+", 5), ("-", 3), ("*", 1)), self.int(sc))]
        if k == "madd" and ms: return [("expr", ("madd", r.choice(ms), self.int(sc, 2)))]
        if k == "seti" and ms:
            m = r.choice(ms); e = ("iff", ("cmp", ">", ("size", ("ref", m)), ("lit", 0)), ("lit", 1), ("lit", 1))
            return [("if", [(("cmp", ">", ("size", ("ref", m)), ("lit", 0)), [("seti", m, ("bin", "+", ("bin", "%", self.int(sc, 1), ("size", ("ref", m))), ("lit", 1)), r.choice([None, "+", "-"]), ("lit", r.randrange(9)) if self.chance(.5) else self.safeint(sc))])])]
        if k == "if":
            bs = [(self.bool(sc), self.inner(sc, loop=sc.inloop)) for _ in range(r.choice([1, 1, 1, 2, 3]))]
            if self.chance(.5): bs.append((None, self.inner(sc, loop=sc.inloop)))
            return [("if", bs)]
        if k == "guards":
            n = self.name("i"); e = ("guards", [(self.bool(sc), self.body(Scope(sc), r.randrange(0, 3), "i")) for _ in range(r.randrange(1, 4))] + [(None, [("expr", self.int(sc, 1))])])
            sc.names.append((n, "i")); return [("let", n, e)]
        if k == "jump": return self.jump(sc)
        if k == "times": p = self.name("i"); return [("times", ("lit", r.randrange(0, 5)), [(p, None)], self.inner(sc, [p]))]
        if k == "to": p = self.name("i"); return [("to", ("lit", r.randrange(0, 3)), ("lit", r.randrange(0, 6)), [(p, None)], self.inner(sc, [p]))]
        if k == "each":
            ps = [self.name("i") for _ in range(r.choice([1, 1, 2]))]; return [("each", self.list(sc), [(p, None) for p in ps], self.inner(sc, ps))]
        if k in ("while", "loop"):
            c = self.name("i"); lim = r.randrange(1, 6)
            step = ("opset", c, "+", ("lit", 1))
            if k == "while":
                cond = ("cmp", "<", ("ref", c), ("lit", lim))
                if self.chance(.3): cond = ("and", cond, self.bool(sc, 1))
                return [("var", c, ("lit", 0)), ("while", cond, [step] + self.inner(sc, [c]))]
            return [("var", c, ("lit", 0)), ("loop", [step, ("postif", ("break",), ("cmp", ">", ("ref", c), ("lit", lim)), "if")] + self.inner(sc, [c]))]
        if k == "rep": p = self.name("i"); return [("blockcall", "rep", [("lit", r.randrange(1, 4))], [(p, None)], self.inner(sc, [p]))]
        if k == "guarded": p = self.name("i"); return [("blockcall", "guarded", [], [(p, None)], self.inner(sc, [p], sc.inloop))]
        if k == "probe":     # a scope or call that may throw, on its own
            n = self.name("i"); e = self.name("e")
            s = Scope(sc, infn="scope", nocatch=True)
            b = [("catch", e, self.pick(([("return", [("lit", -9)])], 2), ([("print", [("lit", "probe"), ("call", "show", [("ref", e)], None)]), ("expr", ("lit", -8))], 3)))]
            v = ("scope", b + self.body(s, r.randrange(1, 4), "i")); sc.names.append((n, "i")); return [("let", n, v)]
        if k == "def":
            f = self.name("f"); ps = [self.name("p") for _ in range(r.randrange(0, 4))]
            s = Scope(sc, infn=True, inloop=False, nocatch=False); params = []
            for i, p in enumerate(ps):
                d = None
                if i and (self.chance(.3) or params[-1][1] is not None): d = self.int(s, 1) if self.chance(.5) else ("lit", r.randrange(5))
                params.append((p, d)); s.names.append((p, "i"))
            self.budget -= 3
            b = self.fbody(s, r.randrange(1, 6 if self.budget > 0 else 2)); self.fns[f] = params; sc.names.append((f, "f"))
            return [("def", f, params, b)]
        if k == "fv" and vs:   # a closure that changes a var
            f = self.name("f"); p = self.name("p"); v = r.choice(vs); s = Scope(sc, infn=True, inloop=False); s.names.append((p, "i"))
            sc.names.append((f, "fv")); return [("def", f, [(p, None)], [("opset", v, "+", ("ref", p)), ("expr", ("bin", "+", ("ref", v), ("lit", 1)))])]
        if k == "multi":
            f = self.name("g"); p = self.name("p"); s = Scope(sc, infn=True, inloop=False); s.names.append((p, "i"))
            b = self.body(s, r.randrange(0, 3)) + ([("if", [(self.bool(s, 1), [("return", [self.safeint(s), self.safeint(s)])])])] if self.chance(.5) else []) + [("return", [self.int(s, 1), self.int(s, 1), self.int(s, 1)])]
            a, c = self.name("i"), self.name("i"); call = ("call", f, [self.int(sc, 1)], None)
            sc.names += [(a, "i")]
            # an early `return x` gives one value: the others are null
            return [("def", f, [(p, None)], b), ("multi", [a, c], call), ("print", [("lit", "multi"), ("ref", a), ("ref", c)])]
        if k == "class": return self.classdef(sc)
        if k == "obj":
            cs = sc.all("c")
            if cs:
                c = r.choice(cs); n = self.name("o"); self.objs = getattr(self, "objs", {}); self.objs[n] = c
                e = ("new", c, [self.int(sc, 1) for _ in self.classes[c].cargs]); sc.names.append((n, "o"))
                return [("let", n, e), ("print", [("lit", n), ("ref", n)])]
        if k == "setf":
            if sc.cls and sc.inclsfn and sc.cls.allv: return [("setfield", None, r.choice(sc.cls.allv), r.choice([None, "+", "-"]), self.safeint(sc))]
            os = [o for o in sc.all("o") if self.classes[self.objs[o]].allv]
            if os: o = r.choice(os); return [("setfield", ("ref", o), r.choice(self.classes[self.objs[o]].allv), r.choice([None, "+", "*"]), self.safeint(sc))]
        if k == "call": e = self.callf(sc, 2); return [("expr", e)] if e else self.stmt(sc)
        return [("print", [("lit", self.name("p"))] + [self.any(sc) for _ in range(r.randrange(1, 3))])]
    def safeint(self, sc):
        ns = sc.all("i") + sc.all("v"); return ("ref", self.r.choice(ns)) if ns and self.chance(.6) else ("lit", self.r.randrange(20))
    def classdef(self, sc):
        r = self.r; c = ClsDecl(); c.name = self.name("C"); c.mutable = self.chance(.5); c.base = None; c.baseargs = []
        self.budget -= 4
        cargs = [self.name("a") for _ in range(r.randrange(0, 4))]
        c.cargs = cargs; c.args = [a for a in cargs if self.chance(.7)]
        s = Scope(sc, infn=False, inloop=False, cls=None, nocatch=True); s.names += [(a, "i") for a in cargs]
        b = None
        bs = [n for n in sc.all("c") if self.classes[n].mutable == c.mutable]
        if bs and self.chance(.65):
            b = self.classes[r.choice(bs)]; c.base = b.name; c.baseargs = [self.int(s, 1) for _ in b.cargs]
        c.fields = []; c.vars = set()
        for _ in range(r.randrange(0, 3)):
            n = self.name("x"); c.fields.append((n, self.int(s, 2)))
        own = c.args + [n for n, _ in c.fields]
        if c.mutable: c.vars = {n for n in own if self.chance(.6)}
        c.allf = (b.allf if b else []) + own; c.allv = (b.allv if b else []) + sorted(c.vars)
        c.supers = b.allm if b else []; c.callable = []; c.methods = []
        for _ in range(r.randrange(1, 4)):
            over = [m for m in c.supers if m[0] not in [x[0] for x in c.methods]]
            if over and self.chance(.6): n, k = r.choice(over)
            else: n, k = self.name("k"), r.randrange(0, 3)
            ps = [self.name("p") for _ in range(k)]
            ms = Scope(sc, infn=True, inloop=False, cls=c, inclsfn=True, nocatch=False); ms.names += [(p, "i") for p in ps]
            c.methods.append((n, [(p, None) for p in ps], self.fbody(ms, r.randrange(0, 4))))
            if n not in [m[0] for m in c.supers]: c.callable = c.callable + [(n, k)]
        c.allm = c.supers + [(n, len(ps)) for n, ps, _ in c.methods if n not in [m[0] for m in c.supers]]
        self.classes[c.name] = c; self.objs = getattr(self, "objs", {})
        sc.names.append((c.name, "c")); return [("class", c)]
    def program(self):
        sc = Scope(None, infn=False, inloop=False, nocatch=True); out = []
        self.objs = {}
        while self.budget > 0: out += self.stmt(sc)
        return out

def make(seed, size=None):
    """a program and what it prints, or None when it takes too long"""
    size = size or random.Random(seed).choice([8, 15, 30, 60, 120])
    return write(Gen(seed, size).program(), seed)

def write(prog, seed):
    src = PRELUDE + Writer(random.Random(seed + 1)).lines(prog, 0) + "\nprint \"end\"\n"
    m = Machine(); env = Env()
    env.vars["show"] = Native(show); env.vars["tr"] = None
    try: m.top(prog, env)
    except (Steps, RecursionError): return src, None
    return src, "\n".join(m.out) + "\n"

class Native:
    def __init__(self, fn): self.fn = fn
_call = Machine.call
def call(self, f, args, names=None, block=None):
    if isinstance(f, Native): return f.fn(*args)
    if f is None: self.out.append(f"  t{args[0]}"); return args[1]
    return _call(self, f, args, names, block)
Machine.call = call
def top(self, prog, env):
    """the top level: an uncaught error ends it"""
    try:
        for s in prog: self.st(s, env)
        self.out.append("end")
    except HErr as e: self.out.append("error: " + (text(e.v) if not isinstance(e.v, Err) else ""))
Machine.top = top

def check(seed, size=None, tl=TL):
    src, want = make(seed, size)
    return None if want is None else compare(src, want, tl)

def compare(src, want, tl=TL):
    """True, or the program, what it should print and what it did"""
    with tempfile.NamedTemporaryFile("w", suffix=".tl", delete=False) as f: f.write(src)
    try:
        try: p = subprocess.run([tl, *RUNNER, f.name], capture_output=True, timeout=30)
        except subprocess.TimeoutExpired: return src, want, "TIMEOUT"
        got = p.stdout.decode("utf8", "replace"); lines = got.split("\n"); w = want.split("\n")
        if w[-2].startswith("error: "):  # only the first line of what an uncaught error prints
            n = len(w) - 2
            ok = lines[:n] == w[:n] and len(lines) > n and lines[n].startswith(w[n]) and p.returncode == 1
        else: ok = got == want and p.returncode == 0
        if "\nerror: deadlock: " in "\n" + got or "DEADLOCK" in got: return None     # a task that needs the object its maker still holds
        return True if ok else (src, want, got + p.stderr.decode("utf8", "replace") + f"exit {p.returncode}")
    finally: os.unlink(f.name)

def kind(r):
    """what goes wrong, to keep the same mistake while making a program smaller"""
    if r is True or r is None: return None
    got = r[2]
    if got == "TIMEOUT" or "panicked" in got or "exit -" in got: return "crash"
    errs = [l for l in got.split("\n") if l.startswith("error: ")]
    if errs and errs[-1] not in r[1]: return errs[-1]
    return "differs"

def smaller(node):
    """the trees with one piece of node left out or replaced by a piece of itself"""
    if isinstance(node, list):
        if len(node) > 3:
            h = len(node) // 2
            yield node[:h]; yield node[h:]
        for i in range(len(node)): yield node[:i] + node[i + 1:]
        for i, x in enumerate(node):
            if isinstance(x, list) and x and isinstance(x[0], tuple): yield node[:i] + x + node[i + 1:]
            if isinstance(x, tuple):     # the statements in a statement
                for y in x:
                    if isinstance(y, list) and y and isinstance(y[0], tuple) and y[0] and isinstance(y[0][0], str): yield node[:i] + y + node[i + 1:]
            for y in smaller(x): yield node[:i] + [y] + node[i + 1:]
    elif isinstance(node, ClsDecl):
        for a in ("base", "fields", "methods"):
            v = getattr(node, a)
            for w in ([None] if a == "base" and v else smaller(v) if a != "base" else []):
                c = ClsDecl(); c.__dict__.update(node.__dict__); setattr(c, a, w); yield c
    elif isinstance(node, tuple) and node:
        if node[0] in ("bin", "cmp", "and", "or", "xor", "not", "iff", "guards", "scope", "call", "apply", "task", "size", "index", "reduce", "lm", "meth", "tr", "str", "map", "filter", "slice", "neg", "new", "field", "self", "super"):
            yield ("lit", 1); yield ("lit", True)
            for x in node[1:]:
                for y in (x if isinstance(x, list) else [x]):
                    if isinstance(y, tuple) and y and isinstance(y[0], str): yield y
        for i, x in enumerate(node):
            if isinstance(x, (tuple, list, ClsDecl)):
                for y in smaller(x): yield node[:i] + (y,) + node[i + 1:]

def reduce(seed, size=None, tries=4000):
    size = size or random.Random(seed).choice([8, 15, 30, 60, 120])
    prog = Gen(seed, size).program()
    best = compare(*write(prog, seed)); want = kind(best)
    if want is None: return None
    go = True
    while go and tries > 0:
        go = False
        for p in smaller(prog):
            try: src, out = write(p, seed)
            except Exception: continue
            if out is None or len(src) >= len(best[0]): continue
            tries -= 1
            r = compare(src, out)
            if kind(r) == want: prog, best, go = p, r, True; break
            if tries <= 0: break
    return best

def main():
    sys.setrecursionlimit(20000)
    a = [x for x in sys.argv[1:]]; keep = None; size = None
    if "--keep" in a: i = a.index("--keep"); keep = a[i + 1]; del a[i:i + 2]
    if "--size" in a: i = a.index("--size"); size = int(a[i + 1]); del a[i:i + 2]
    if a[0] == "--reduce":
        with concurrent.futures.ProcessPoolExecutor(initializer=sys.setrecursionlimit, initargs=(20000,)) as ex:
            seeds = [int(x) for x in a[1:]]
            for seed, r in zip(seeds, ex.map(reduce, seeds, [size] * len(seeds))):
                if not r: print("==== seed", seed, "is fine"); continue
                src = r[0][len(PRELUDE):]; print("==== seed", seed); print(src + "---- want\n" + r[1][-200:] + "---- got\n" + r[2][:300])
        return 0
    if len(a) < 2 or a[1] == "--out":
        src, want = make(int(a[0]), size); print(want if len(a) > 1 else src, end=""); return 0
    lo, hi = int(a[0]), int(a[1]); n = skipped = 0; bad = []
    with concurrent.futures.ProcessPoolExecutor(initializer=sys.setrecursionlimit, initargs=(20000,)) as ex:
        for seed, r in zip(range(lo, hi), ex.map(check, range(lo, hi), [size] * (hi - lo), chunksize=8)):
            if r is None: skipped += 1; continue
            n += 1
            if r is True: continue
            bad.append(seed)
            if keep:
                os.makedirs(keep, exist_ok=True)
                for ext, t in zip(("tl", "want", "got"), r): open(f"{keep}/{seed}.{ext}", "w").write(t)
    print(f"{n} programs ran, {skipped} skipped, {len(bad)} differ: {bad[:40]}")
    return 1 if bad else 0
if __name__ == "__main__": sys.exit(main())
