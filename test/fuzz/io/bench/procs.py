import asyncio
async def one(i):
    p=await asyncio.create_subprocess_shell(f"echo {i}",stdout=-1); o,_=await p.communicate(); assert o==b"%d\n"%i
async def main(): await asyncio.gather(*[one(i) for i in range(300)]); print("ok")
asyncio.run(main())
