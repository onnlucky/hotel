t = !Task.sleep(100)
Task.sleep(0.01)
t.abort
print "main done, should exit"
