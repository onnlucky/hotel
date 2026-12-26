for i in range(1,5001): open(f"d/{i}","w").write(f"hello {i}")
print(sum(len(open(f"d/{i}").read()) for i in range(1,5001)))
