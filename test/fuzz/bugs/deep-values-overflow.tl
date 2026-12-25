# ==, compare, hashing (a Set element or Map key) and the like of values nested very deep recurse on the
# host stack (value_eq and value_cmp in src/ops.rs, value_hash): somewhere past 100,000 levels tl dies with
# "has overflowed its stack" instead of a hotel error. `toString` of such a value does not end in 30 s.
# Freeing them is fine. Not fixed: they need a stack of their own, or a limit that can throw.
mk = ->
    var n = []
    200000.times: n = [n]
    n
print mk() == mk()
