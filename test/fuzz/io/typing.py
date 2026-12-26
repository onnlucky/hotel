"""typing.py [TL]: type in the REPL through a pty, also while code runs, in pieces, and with a paste cut short"""
import os,pty,sys,time,select,signal,tempfile
tl=os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else './tl'); os.environ["HOME"]=tempfile.mkdtemp()
def go(name,steps,want):
    pid,fd=pty.fork()
    if pid==0: os.execv(tl,[tl])
    out=b""
    def drain(d):
        nonlocal out
        e=time.time()+d
        while time.time()<e:
            if select.select([fd],[],[],.02)[0]:
                try: out+=os.read(fd,65536)
                except OSError: return
    drain(.4)
    for b,d in steps:
        try: os.write(fd,b)
        except OSError: break
        drain(d)
    for _ in range(40):
        gone=os.waitpid(pid,os.WNOHANG)[0]
        if gone: break
        time.sleep(.1)
    if not gone: os.kill(pid,9); os.waitpid(pid,0)
    ok=all(w in out for w in want) and gone
    print("ok  " if ok else "FAIL",name,"" if ok else repr(out[-400:]))
sl=b"Task.sleep(0.6)\r"
go("typed while running",[(sl,.2),(b"40+2\r",.8),(b"\x04",.4)],[b"\r\n42\r\n"])
go("paste while running",[(sl,.2),(b"\x1b[200~40+2\r41+2\r\x1b[201~",.9),(b"\r",.2),(b"\x04",.4)],[b"\r\n42\r\n",b"\r\n43\r\n"])
go("lost end mark, ctrl-d",[(b"\x1b[200~abc",.2),(b"\x04",.4)],[])
go("lost end mark, ctrl-c",[(b"\x1b[200~abc",.2),(b"\x03",.4)],[])
go("lost end mark, typing",[(b"\x1b[200~",1.2),(b"7*7\r",.4),(b"\x04",.4)],[b"\r\n49\r\n"])
go("utf8",[("'€é😀'.size\r".encode(),.3),(b"\x04",.4)],[b"\r\n3\r\n"])
go("utf8 while running",[(sl,.2),("'€é'.size\r".encode(),.8),(b"\x04",.4)],[b"\r\n2\r\n"])
go("ctrl-c while running a loop",[(b"loop: 1\r",.3),(b"\x03",.5)],[])
