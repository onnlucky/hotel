import os
f=os.open("out.txt",os.O_CREAT|os.O_TRUNC|os.O_RDWR)
for i in range(1,200001): os.write(f,b"line %d\n"%i)
print(os.path.getsize("out.txt"))
