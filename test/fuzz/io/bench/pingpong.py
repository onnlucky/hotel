import asyncio
async def main():
    async def h(r,w):
        while b:=await r.readline(): w.write(b); await w.drain()
        w.close()
    s=await asyncio.start_server(h,"127.0.0.1",0)
    r,w=await asyncio.open_connection("127.0.0.1",s.sockets[0].getsockname()[1])
    for i in range(50000): w.write(b"ping\n"); await r.readline()
    w.close()
asyncio.run(main())
