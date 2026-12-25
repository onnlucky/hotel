find2 = grid, want ->
    grid.each: row, y ->
        row.each: v, x ->
            if v == want: return x, y
    return -1, -1
g = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]
1.to(10): n ->
    x, y = find2(g, n)
    print n, x, y
classify = n ->
    { n % 15 == 0 }: return "fizzbuzz"
    { n % 5 == 0 }: return "buzz"
    { n % 3 == 0 }: return "fizz"
    n
1.to(20): n -> print classify(n)
deep = n ->
    loop:
        loop:
            while true:
                [n].each: x ->
                    if x > 5: return "big"
                    else: return "small"
print deep(3), deep(9)
post = n ->
    return "neg" if n < 0
    return "zero" unless n != 0
    "pos"
print post(-1), post(0), post(1)
