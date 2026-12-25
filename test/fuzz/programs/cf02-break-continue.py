log=[]
for i in range(1,6):
    for j in range(1,6):
        if j==i: continue
        if j>3: break
        log.append(i*10+j)
    if i==4: break
print(log)
n=s=0
while n<20:
    n+=1
    if n%2==0: continue
    if n%3==0: continue
    if n>15: break
    s+=n
print(n,s)
k=0
while 1:
    k+=1
    if k<3: continue
    if k==7: break
    print("even" if k%2==0 else "odd",k)
print("k",k)
for x in [1,2,3,4]:
    t=0
    while t<x:
        t+=1
        if t==2: continue
        if t==3: break
        print(x,t)
    print("done",x,t)
for i in range(1,11):
    if i<4: continue
    print("t",i)
    if i>6: break
