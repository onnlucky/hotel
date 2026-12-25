# `if`, `and`, `or` and `while` are natives with lazy arguments (src/natives/core.rs), for speed. They
# used to be defined in modules/init.tl, in hotel itself. Those definitions are here, renamed, to
# show that they still work: lazy arguments, blocks and non-local return are all the language needs.

hif = cond, &t, &f -> bool(cond, args.get("block", t), args.get("else", f))()

hor = left, &right ->
    if not left: return right()
    return left

hand = left, &right ->
    if left: return right()
    return left

hwhile = &cond ->
    block = args["block"]; if not block: throw "while expects a block"
    loop:
        if not cond(): break
        block()

# the right hand side is lazy, it is only evaluated when needed
var evaluated = 0
touch = v -> evaluated += 1; v

assert hand(false, touch(1)) == false
assert hor(true, touch(1)) == true
assert hif(false, touch(1)) == null
assert evaluated == 0
assert hand(true, touch(1)) == 1
assert hor(false, touch(2)) == 2
assert hif(true, touch(3)) == 3
assert hif(false, touch(3), touch(4)) == 4
assert evaluated == 4

# the same for the natives
evaluated = 0
assert false == (false and touch(1))
assert true == (true or touch(1))
v = touch(1) if false
assert v == null
assert if(false, touch(1)) == null
assert evaluated == 0
assert 1 == (true and touch(1))
assert 2 == (false or touch(2))
assert if(true, touch(3)) == 3
assert if(false, touch(3), touch(4)) == 4
assert evaluated == 4

# hotel and native versions agree on every kind of value
values = [true, false, null, 0, 1, "", "a", [], [1], 'x'] # undefined cannot be in a List
values.each: l ->
    values.each: r ->
        assert repr(hand(l, r)) == repr(l and r)
        assert repr(hor(l, r)) == repr(l or r)
    assert hif(l, "t", "f") == if(l, "t", "f")
    assert hif(l, block=(-> "t"), else=(-> "f")) == if(l, block=(-> "t"), else=(-> "f"))

# blocks and else blocks
size = n ->
    hif(n > 10, else=(-> "small")): "big"
assert size(100) == "big"
assert size(1) == "small"

nsize = n ->
    if n > 10: "big"
    else: "small"
assert nsize(100) == "big"
assert nsize(1) == "small"

# a return in a block returns from the enclosing function
early = n ->
    hif n > 10: return "early"
    "late"
assert early(11) == "early"
assert early(1) == "late"

nearly = n ->
    if n > 10: return "early"
    "late"
assert nearly(11) == "early"
assert nearly(1) == "late"

# while, with break and continue
var i = 0
var sum = 0
hwhile i < 10:
    i += 1
    if i == 3: continue
    if i == 8: break
    sum += i
assert i == 8
assert sum == 1 + 2 + 4 + 5 + 6 + 7

i = 0
sum = 0
while i < 10:
    i += 1
    if i == 3: continue
    if i == 8: break
    sum += i
assert i == 8
assert sum == 1 + 2 + 4 + 5 + 6 + 7

# a while whose condition is false from the start never runs its block
hwhile false: throw "not reached"
while false: throw "not reached"

# a return from inside a while returns from the function
find = xs, x ->
    var at = 0
    while at < xs.size:
        at += 1
        if xs[at] == x: return at
    return -1
assert find([5, 6, 7], 7) == 3
assert find([5, 6, 7], 8) == -1

# tasks can yield and wait in the condition and body of a native while
total = ->
    var n = 0
    var t = 0
    more = -> Task.yield; n < 5
    while more():
        n += 1
        t += (!n * 2).value
    t
assert total() == 30
