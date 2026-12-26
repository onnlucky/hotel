"""run.py [NAME...]: run the programs of checks/ in a temporary directory; each has to print its .out within LIMIT
seconds (15), using little cpu. TL is the tl to use, ./tl of this checkout by default"""
import os, subprocess, sys, tempfile, time
from pathlib import Path

here = Path(__file__).resolve().parent
tl = os.path.abspath(os.environ.get("TL", here.parents[2] / "tl"))
limit = float(os.environ.get("LIMIT", 15))
names = sys.argv[1:] or sorted(p.stem for p in (here / "checks").glob("*.out"))
failed = []
with tempfile.TemporaryDirectory() as tmp:
    for name in names:
        expect = (here / "checks" / f"{name}.out").read_text()
        start = time.time()
        p = subprocess.Popen([tl, here / "checks" / f"{name}.tl"], cwd=tmp, stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            out = p.communicate(timeout=limit)[0].decode(errors="replace")
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, 9)
            out = p.communicate()[0].decode(errors="replace") + "TIMEOUT"
        ok = out == expect
        print(f"{'ok  ' if ok else 'FAIL'} {name} {time.time() - start:.2f}s")
        if not ok:
            failed.append(name)
            print(f"  expected {expect[:300]!r}\n  got      {out[:300]!r}")
print(f"{len(names) - len(failed)} of {len(names)} ok")
sys.exit(1 if failed else 0)
