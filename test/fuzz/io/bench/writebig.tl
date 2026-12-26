f = io.File("out.txt").open(create=true, truncate=true)
1.to(200000): i -> f.write("line $i\n")
f.close
print io.Path("out.txt").size
