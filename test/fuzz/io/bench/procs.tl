Task.waitAll(List.fill(300): i -> !(assert io.shell("echo $i") == "$i\n"))
print "ok"
