t = !io.run("sleep", "20")
Task.sleep(0.05)
t.abort
print "main done, should exit"
