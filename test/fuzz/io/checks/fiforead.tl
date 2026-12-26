name = "ff$(_unique())"
io.run("mkfifo", name)
t0 = time()
bg = !(Task.sleep(0.1); print "tick at $(time() - t0 < 0.3)"; io.shell("echo hi > $name"))
print io.File(name).readString
