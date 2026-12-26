import asyncio,sys,time
n=int(sys.argv[1])
async def main():
    async def h(r,w):
        while b:=await r.readline(): w.write(b); await w.drain()
        w.close()
    s=await asyncio.start_server(h,"127.0.0.1",0,backlog=1000)
    port=s.sockets[0].getsockname()[1]
    t0=time.time()
    cs=[await asyncio.open_connection("127.0.0.1",port) for i in range(n)]
    t1=time.time()
    async def one(r,w):
        w.write(b"hello\n"); assert await r.readline()==b"hello\n"
    for i in range(5): await asyncio.gather(*[one(*c) for c in cs])
    t2=time.time()
    for r,w in cs: w.close()
    print("connect",t1-t0,"rounds",t2-t1)
asyncio.run(main())
