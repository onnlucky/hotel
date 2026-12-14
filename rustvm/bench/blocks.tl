# blocks and closures: a function taking a block, called with a closure that changes a var of its
# scope; while with a lazy condition; and, or
each = n, block ->
    var i = 0
    while i < n:
        block(i)
        i += 1
var total = 0
var count = 0
each(1_000_000): i ->
    if i % 3 == 0 or i % 5 == 0: total += i
    count += 1 if i > 10 and i < 20
out "blocks: ", total, " ", count, "\n"
