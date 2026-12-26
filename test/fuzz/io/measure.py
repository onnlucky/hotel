"""measure.py TIMEOUT COMMAND...: run a command; what it took goes to stderr: seconds, cpu (user + system), MB of memory"""
import os, resource, subprocess, sys, time

limit = float(sys.argv[1])
start = time.time()
p = subprocess.Popen(sys.argv[2:], start_new_session=True)
try:
    code = p.wait(limit)
except subprocess.TimeoutExpired:
    os.killpg(p.pid, 9)
    p.wait()
    code = "TIMEOUT"
u = resource.getrusage(resource.RUSAGE_CHILDREN)
mb = u.ru_maxrss / (1 << 20 if sys.platform == "darwin" else 1 << 10)
print(f"[{code}] {time.time() - start:.2f}s cpu {u.ru_utime:.2f}+{u.ru_stime:.2f} {mb:.0f}MB", file=sys.stderr)
sys.exit(0 if code == 0 else 1)
