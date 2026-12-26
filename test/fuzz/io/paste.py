"""paste.py [TL] [br|no]: paste 300 lines in the REPL, through a pty, with (br) or without (no) the marks of bracketed
paste; every line has to run"""
import os, pty, select, signal, sys, tempfile, time
tl = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "./tl")
mode = sys.argv[2] if len(sys.argv) > 2 else "br"
os.environ["HOME"] = tempfile.mkdtemp()  # not the history of the user
N=300
pid,fd=pty.fork()
if pid==0: os.execv(tl,[tl])
os.set_blocking(fd,False)
data=b"".join(b"a%d = %d\r"%(i,i) for i in range(N))+b"io.stderr.write(\"n=$(a299 + 1)=\")\r"
if mode=="br": data=b"\x1b[200~"+data+b"\x1b[201~\r"
out=b"";t=time.time();time.sleep(.3)
while time.time()-t<12 and b"n=300=" not in out:
    r,w,_=select.select([fd],[fd] if data else [],[],.05)
    if r:
        try: out+=os.read(fd,65536)
        except OSError: break
    if w:
        try: data=data[os.write(fd,data[:256]):]
        except BlockingIOError: pass
ran=b"n=300=" in out
os.kill(pid,signal.SIGKILL)
print(os.path.basename(os.path.dirname(tl)),mode,"complete" if ran else "INCOMPLETE",round(time.time()-t,2),"unsent",len(data), repr(out[-80:]))
