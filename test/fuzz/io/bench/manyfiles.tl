1.to(5000): i -> io.File("d/$i").write("hello $i")
var n = 0
1.to(5000): i -> n += io.File("d/$i").readString.size
print n
