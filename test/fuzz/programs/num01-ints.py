import math
xs=[0,1,-1,7,-7,5,-3,123456789012,-987654321987654321,2**64,-(2**65)+1,9223372036854775807,-9223372036854775807-1]
b2=lambda b:"true" if b else "false"
for a in xs:
    for b in xs:
        print(a+b,a-b,a*b,b2(a<b),b2(a==b),(a>b)-(a<b))
        if b!=0: print(a//b,a%b)
        if 0<=b<20: print(a**b)
    print(-a,abs(a),len(str(a)))
print(math.gcd(2**70,6**30),math.lcm(12,18,2**40))
print(0xff,0b1011,1000000,0xFFFFFFFFFFFFFFFFFF)
