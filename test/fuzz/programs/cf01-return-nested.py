def find2(g,w):
    for y,row in enumerate(g):
        for x,v in enumerate(row):
            if v==w: return x+1,y+1
    return -1,-1
g=[[1,2,3],[4,5,6],[7,8,9]]
for n in range(1,11): print(n,*find2(g,n))
for n in range(1,21): print("fizzbuzz" if n%15==0 else "buzz" if n%5==0 else "fizz" if n%3==0 else n)
print("small big"); print("neg zero pos")
