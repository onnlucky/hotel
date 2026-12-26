import asyncio
async def main():
    got=asyncio.Future()
    async def h(r,w):
        n=0
        while b:=await r.read(65536): n+=len(b)
        got.set_result(n)
    s=await asyncio.start_server(h,"127.0.0.1",0)
    r,w=await asyncio.open_connection("127.0.0.1",s.sockets[0].getsockname()[1])
    c=b"x"*1000000
    for i in range(500): w.write(c); await w.drain()
    w.close(); print(await got)
asyncio.run(main())
