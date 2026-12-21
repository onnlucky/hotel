# reading a grid the AoC way: a list of strings and a map in immutable locals and arguments,
# passed to natives (size, index, slice, get) from inside a block
grid = ["#..#.#..##", ".##..#.#..", "..#.##...#", "#...#..##.", ".#.#..#..#"]
costs = ["#"=3, "."=1]
each = n, block ->
    var i = 0
    while i < n:
        block(i)
        i += 1
walk = grid, costs, steps ->
    var total = 0
    each(steps): i ->
        row = grid[i % grid.size + 1]
        cell = row[i % row.size + 1]
        total += costs[cell] + row.slice(2, 4).size
    total
out "grid: ", walk(grid, costs, 600_000), "\n"
