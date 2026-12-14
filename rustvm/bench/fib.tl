# calls of hotel functions and recursion: fib with the native if and a block that returns
fib = n ->
    if n <= 2: return 1
    fib(n - 1) + fib(n - 2)
out "fib: ", fib(30), "\n"
