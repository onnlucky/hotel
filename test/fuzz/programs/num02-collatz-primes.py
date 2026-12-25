import math
def sieve(n): return [i for i in range(2,n+1) if all(i%d for d in range(2,int(i**.5)+1))]
p=sieve(1000);print(len(p),sum(p),p[-5:])
def c(n):
    s=0
    while n!=1:
        n=n//2 if n%2==0 else 3*n+1;s+=1
    return s
print(max([c(n),n] for n in range(1,3001)))
print(pow(3,10**30,10**9+7),pow(2,1000,97))
print(math.factorial(60),len(str(math.factorial(200))))
print(sum(map(int,str(math.factorial(100)))))
f=[1,1]
for _ in range(100): f.append(f[-1]+f[-2])
print(f[-1],f[49:52])
