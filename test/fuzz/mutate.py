#!/usr/bin/env python3
"""Damages valid programs and looks for crashes and hangs: mutate.py FROM TO. Any error is fine, a panic, a
signal or no end is not. The sources are those of gen.py and the specs; they run in an empty directory with a
limit on the time, and only what gen.py makes is run, the specs are only parsed."""
import concurrent.futures, glob, os, random, subprocess, sys, tempfile
import gen

SPECS = sorted(glob.glob(gen.here + "/../spec/*.tl")) + sorted(glob.glob(gen.here + "/programs/*.tl"))
BITS = ["(", ")", "[", "]", "{", "}", "{ }", ":", "->", " ", "\n", "\n    ", "\"", "'", "\"\"\"", "$", "$(", "#", "(#", "#)", "###", ",", ";", ".", "=", "==", "+", "-", "*", "!",
        "&", "|", "[|", "|]", "if ", "else: ", "return ", "break", "continue", "catch: e -> ", "var ", "class ", "mutable ", "local ", "extend ", "super.", "this", "args", "goto ", "not ", "and ", "or ",
        "0", "1.5", "-1", "1f", "0x", "99999999999999999999", "null", "undefined", "\t", "é", "\\u{", "@", "?", "::", "**", "//", "%", ">>>", "while ", "loop: ", "assert ", "isa "]

def one(seed):
    r = random.Random(seed); parse = r.random() < .4
    src = open(r.choice(SPECS)).read() if parse else gen.make(seed, r.choice([6, 15, 30]))[0]
    if parse:
        ls = src.split("\n"); at = r.randrange(len(ls)); src = "\n".join(ls[at:at + 40])
    for _ in range(r.choice([1, 1, 2, 4])):
        a = r.randrange(len(src) + 1); b = min(len(src), a + r.choice([0, 1, 1, 3, 10])); k = r.random()
        if k < .35: src = src[:a] + src[b:]
        elif k < .8: src = src[:a] + r.choice(BITS) + src[b if k < .5 else a:]
        elif k < .9: c = r.randrange(len(src) + 1); src = src[:a] + src[c:c + 12] + src[a:]
        else: ls = src.split("\n"); i = r.randrange(len(ls)); ls[i] = " " * r.randrange(9) + ls[i].lstrip(); src = "\n".join(ls)
    if "while" in src or "loop" in src: src = src     # a damaged loop may be endless: see the quota below
    with tempfile.TemporaryDirectory() as d:
        f = d + "/prog%d.tl" % seed; open(f, "w").write(src)
        g = d + "/run%d.tl" % seed
        # hotel code under a quota, so what does not end is the parser, the compiler or a native
        open(g, "w").write('src = io.File("%s").readString\nt = Task.new(200_000)\nt.run: src.eval\ncatch: e -> print "failed"\nt.value\n' % f)
        cmd = [gen.TL, "--parse", f] if parse else [gen.TL, g]
        try: p = subprocess.run(cmd, capture_output=True, timeout=10, cwd=d, stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired: return seed, "HANG", src
        err = p.stderr.decode("utf8", "replace")
        if p.returncode < 0 or p.returncode > 1 or "panicked" in err: return seed, "CRASH %s %s" % (p.returncode, err[:300]), src
    return None

if __name__ == "__main__":
    lo, hi = int(sys.argv[1]), int(sys.argv[2]); n = 0
    with concurrent.futures.ProcessPoolExecutor() as ex:
        for r in ex.map(one, range(lo, hi), chunksize=16):
            if r:
                n += 1
                if n <= 12: print("====", r[0], r[1]); open("%s/mutant%d.tl" % (sys.argv[3] if len(sys.argv) > 3 else "/tmp", r[0]), "w").write(r[2])
    print(hi - lo, "damaged programs,", n, "crash or hang")
