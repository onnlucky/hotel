"""bench.py [NAME...]: the programs of bench/ in hotel and in Python: seconds, cpu seconds and MB of memory of each.
TL is the tl to use, ./tl of this checkout by default. Not all at once: a system has few ports for the sockets"""
import os, random, resource, subprocess, sys, tempfile, time
from pathlib import Path

here = Path(__file__).resolve().parent
tl = os.path.abspath(os.environ.get("TL", here.parents[2] / "tl"))
ARGS = {"c10k": ["5000"]}
names = sys.argv[1:] or sorted(p.stem for p in (here / "bench").glob("*.tl"))


def measure(cmd, cwd):
    pid_start = time.time()
    p = subprocess.Popen(cmd, cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    timer = __import__("threading").Timer(60, p.kill)
    timer.start()
    out = p.stdout.read().decode(errors="replace")
    _, status, u = os.wait4(p.pid, 0)
    timer.cancel()
    p.returncode = status
    mb = u.ru_maxrss / (1 << 20 if sys.platform == "darwin" else 1 << 10)
    text = f"{time.time() - pid_start:6.2f}s cpu {u.ru_utime + u.ru_stime:6.2f}s {mb:5.0f}MB"
    return text + ("" if status == 0 else f" FAILED: {out[:200]!r}")


with tempfile.TemporaryDirectory() as tmp:
    random.seed(1)
    with open(f"{tmp}/lines.txt", "w") as f:
        for i in range(1_000_000):
            f.write(f"{i} {random.randrange(10**9)} some text here\n")
    with open(f"{tmp}/big.bin", "wb") as f:
        f.write(random.randbytes(1 << 20) * 500)
    with open(f"{tmp}/oneline.txt", "w") as f:
        f.write("x" * 50_000_000)
    os.mkdir(f"{tmp}/d")
    for name in names:
        args = ARGS.get(name, [])
        print(f"{name:12} tl {measure([tl, here / 'bench' / f'{name}.tl', *args], tmp)}", flush=True)
        print(f"{'':12} py {measure([sys.executable, here / 'bench' / f'{name}.py', *args], tmp)}", flush=True)
