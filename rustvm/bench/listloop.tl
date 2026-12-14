# a benchmark that runs without booting (tl --init / tlr --init): a loop that keeps a window of
# numbers in an immutable list, adding at the end and dropping from the front, and sums them up
# with a function call per step; only uses natives the no-boot VM has

N = 1_000_000
WINDOW = 64

mix = a, b -> (a * 31 + b) % 1_000_003

var xs = []
var total = 0
var i = 0
loop:
    if i >= N: break
    xs = xs.add(mix(i, total) % 1000)
    if xs.size > WINDOW: xs = xs.slice(2)
    total = (total + xs[1] - xs[-1] + xs.size) % 1_000_003
    i += 1

out "total: ", total, " size: ", xs.size, "\n"
