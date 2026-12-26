500.times: io.run("true")
print io.shell("ps -o stat= -g $(io.pid) | grep -c Z", allowerror=true)
