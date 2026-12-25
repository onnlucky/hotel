#!/usr/bin/env python3
"""Run the programs: run.py [name...]. Compares what `tl name.tl` prints with name.out or name.py."""
import os, subprocess, sys, glob
here = os.path.dirname(os.path.abspath(__file__))
tl = os.path.join(here, "../../tl")

def run(cmd, timeout=60):
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=timeout)
        return p.returncode, p.stdout.decode("utf8", "replace"), p.stderr.decode("utf8", "replace")
    except subprocess.TimeoutExpired:
        return "timeout", "", ""

def main():
    names = sys.argv[1:]
    files = sorted(glob.glob(here + "/programs/*.tl"))
    if names: files = [f for f in files if any(n in os.path.basename(f) for n in names)]
    bad = 0
    for f in files:
        base = f[:-3]
        if os.path.exists(base + ".py"):
            code, want, err = run([sys.executable, base + ".py"])
            if code: print("PYTHON FAILED", base, err[-600:])
        else: want = open(base + ".out").read()
        code, out, err = run([tl, f])
        if out.rstrip() == want.rstrip() and code == 0: continue
        bad += 1
        print("=== FAIL", os.path.basename(f), "exit", code)
        a, b = want.rstrip().split("\n"), out.rstrip().split("\n")
        shown = 0
        for i in range(max(len(a), len(b))):
            x = a[i] if i < len(a) else "<end>"; y = b[i] if i < len(b) else "<end>"
            if x != y and shown < 8: print(f"  line {i+1}\n    want {x[:200]}\n    got  {y[:200]}"); shown += 1
        if err: print("  stderr:", err[:700])
    print(f"{len(files)} programs, {bad} failed")
    return bad
if __name__ == "__main__": sys.exit(1 if main() else 0)
