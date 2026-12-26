ts = List.fill(20000): i -> !(Task.sleep(0.001 * (i % 1000)); Task.sleep(0.01); 1)
print Task.waitAll(ts).sum
