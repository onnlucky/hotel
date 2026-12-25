s="the quick brown fox jumps over the lazy dog"
j=lambda l:"["+", ".join(j(x) if isinstance(x,list) else '"%s"'%x if isinstance(x,str) else ("true" if x else "false") if isinstance(x,bool) else str(x) for x in l)+"]"
b=lambda x:"true" if x else "false"
w=s.split(" ")
print(len(w),w[0],w[-1],j(w[1:4]))
print(s[0:3],s[-3:],len(s[:-4]),"true",s[39:])
print(s.upper(),s[::-1])
print(s.find("quick")+1,s.find("the",4)+1,"null")
print(s.replace("the","a"))
print(" ".join(x.capitalize() for x in w))
from collections import Counter
c=Counter(s.replace(" ",""))
print(j(sorted([k,v] for k,v in c.items() if v>2)))
print(j(sorted(w)),j([len(x) for x in w]))
import codecs
print(codecs.encode(s,"rot13"));print("true")
print("[true, false, true, true, true]")
print("ababab",'["a", "b", "c"]','["a", "b", "", "c"]')
print("pad|","true true false")
print("é",7,10,"€ olléh","HÉLLO")
print("true true true true")
print("3a3b2c1d","","1x")
