import asyncio
async def one(i): await asyncio.sleep(0.001*(i%1000)); await asyncio.sleep(0.01); return 1
async def main(): print(sum(await asyncio.gather(*[one(i) for i in range(20000)])))
asyncio.run(main())
