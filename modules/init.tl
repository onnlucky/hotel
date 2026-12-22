# init.tl
# 1. initialize into full std lib (some of it is native, in src/natives/)
# 2. run the requests file(s) or start a repl
# 3. drop into the io runloop, exiting when no tasks are left

catch: e -> print "init exception: $(e.toString)"

# `if`, `and`, `or` and `while` are natives with lazy arguments (src/natives/core.rs), the hotel
# versions they replaced are in test/controlflow-hotel.tl, which shows they still work

# the compiler turns `x[k] op= v` into `_setindexop(x, k, <op>, v)`: x and k are evaluated once,
# a missing slot (undefined) counts as null like an unset var; null and a number throws, so a
# counter needs a default: `counts = Map.mutable(default=0)` then `counts[k] += 1`; it is one
# message to x: it holds the lock of x, so no other task's call on x comes between
_setindexop_locked = target, key, op, value ->
    _with_lock(target):
        old = target.get(key)
        new = op(bool(isUndefined(old), null, old), value)
        target.set(key, new)
        new
# a VM may have a native that does the same faster (the Rust VM, see natives/core.rs): it stays, and
# calls this one for what it does not do itself
_install_global("_setindexop_locked", _setindexop_locked)
_install_global("_setindexop", _setindexop_locked, keep=true)

# TODO otherwise syntax is useful in object?(else=42)test
#. try(expr, otherwise): evaluate #expr, if it throws, evaluate and return #otherwise (or null)
#. > try(Number("x").abs, 0) == 0
try = &test, &otherwise ->
    catch: return otherwise()
    if args.block: return args.block.call
    test()

asBool = v(=undefined) -> bool(v, true, false)
asBoolInv = v(=undefined) -> bool(v, false, true)
isSmaller = l, r -> return compare(l, r) == -1

min = l, r ->
    if l <= r: return l
    return r

max = l, r ->
    if l >= r: return l
    return r

#. List.random(): return a random element from the list
_get_random = -> this.get(1 + random(this.size))

#. List.each([fn]): apply a function to all elements, returns nothing
#. [block] the block to call, it is passed in the element and the position as `block(e, at)`
#. or #fn, called the same way; a native function (print, Number) is called as `fn(e)`
#. > [1,2,3].each(e -> print(e)) == null # will print 1, 2 and 3 each on their own line
_each = fn ->
    block = _blockOr(args.block, fn)
    if not (block or fn): throw "each expects a block or fn"

    size = this.size
    var at = 0
    while at < size:
        at += 1
        { block }: block(this[at], at)
        {       }: fn(this[at])

#. List.map([fn]): apply a function to all elements, return a list of the results
#. [block] the block to call, it is passed in the element and position as `block(e, at)`
#. or #fn, called the same way; a native function (print, Number) is called as `fn(e)`
#. > [1,2,3].map(e -> e * 3) == [3,6,9]
_map = fn ->
    block = _blockOr(args.block, fn)
    if not (block or fn): throw "map expects a block or fn"

    size = this.size
    var at = 0

    res = Array.new
    while at < size:
        at += 1
        e = { block }: block(this[at], at)
            {       }: fn(this[at])
        res.add(e)
    return res.toList

#. List.find(element): find #element, return its position and itself or #null if not found
#. [from] start searching from here instead
#. [block] if not given an element but a block, returns first element for which `block(e, at)` is true
#. > [1,2,3,4].find(4) == 4
#. > [1,2,3,4].find(e -> e > 2) == 3
#. > pos, e = [1,2,4,8].find(e -> e > 2); assert pos == 3 and e == 4
_find = element (#, [Number from=0] #) ->
    size = this.size
    if size == 0: return
    var $at = args["from"] or 1
    if $at < 0: $at = size + 1 + $at
    if $at < 1: $at = 1
    if args.size == 0 or isFunction(element):
        # passed in a block or a function: the predicate
        block = _blockOr(args.block, element)
        if not block: throw "find expects an element or a block"
        while $at <= this.size:
            e = this[$at]
            if block(e, $at): return $at, e
            $at += 1
        return
    # passed in an element
    while $at <= this.size:
        if this[$at] == element: return $at, element
        $at += 1
    return

# the elements of coll for which block(e, at), or else fn(e), is true, as a MutableList
# the block, or a function given as the argument: called like a block, `block(e, at)`; a native
# function given (print, Number) is not, it is called with the element only
_blockOr = block, fn(=undefined) ->
    if block: return block
    if isFunction(fn): return fn
    null

_kept = coll, block, fn ->
    arr = Array.new
    len = coll.size
    var at = 0
    while at < len:
        at += 1
        e = coll[at]
        c = { block }: block(e, at)
            {       }: fn(e)
        if c: arr.add(e)
    arr

#. List.filter(predicate): return a collection of the same kind with only the elements for which
#. the predicate returns true: a #List of a #List, a #Set of a #Set
#. [block] the predicate
#. if called without arguments and without a block, all falsy values are removed
#. > [1,2,3,4,5,6].filter(e -> e % 3 == 0) == [3,6]
#. > ["hello",null].filter == ["hello"]
_filter = predicate ->
    arr = _kept(this, _blockOr(args.block, predicate), predicate or asBool)
    { isSet(this) or isMutableSet(this) }: arr.toSet
    {                                   }: arr.toList

#. MutableList.filter(predicate): a new #List with only the elements for which the predicate is
#. true; this list does not change (see #filterInPlace)
#. > xs = List.mutable(1, 2, 3); xs.filter(e -> e > 1) == [2, 3] and xs.size == 3
#. MutableSet.filter(predicate): a new #Set with only the elements for which the predicate is
#. true; this set does not change (see #filterInPlace)

#. MutableList.filterInPlace(predicate): remove the elements for which the predicate is not true;
#. returns this list
#. [block] the predicate, called as `block(e, at)`
#. if called without arguments and without a block, all falsy values are removed
#. > xs = List.mutable(1, 2, 3); xs.filterInPlace(e -> e > 1); xs.toList == [2, 3]
_mutablelist_filter = predicate ->
    arr = _kept(this, _blockOr(args.block, predicate), predicate or asBool)
    if arr.size == this.size: return this
    this.clear
    this.addAll(arr)

#. MutableSet.filterInPlace(predicate): remove the elements for which the predicate is not true;
#. returns this set
#. [block] the predicate, called as `block(e, at)`
#. > s = Set.mutable(1, 2, 3); s.filterInPlace(e -> e > 1); s.toSet == [|2, 3|]
_mutableset_filter = predicate ->
    arr = _kept(this, _blockOr(args.block, predicate), predicate or asBool)
    if arr.size == this.size: return this
    this.intersectInPlace(arr)

#. List.reduce([fn]): reduce a list to a single value using a function
#. [block] either using the passed in block or #fn
#. [initial] the initial value, will be the first value if not given; with a block it can also
#. be passed as the first argument: `xs.reduce(0): acc, x -> acc + x`
#. the function is called with two arguments, an intermediate result, and the next element
#. the result of the call is the next intermediate result
#. reducing an empty list without an initial value returns undefined
#. reducing a list with a single element and no initial value returns that element
#. > [1,2,3].reduce(tmp, next -> tmp + next) == 6
#. > [1,2,3].reduce(10): tmp, next -> tmp + next
_reduce = fn ->
    block = args.block or fn
    if not block: throw "reduce expects a block or fn"
    if args.block and args.size > 0 and args.has("initial"):
        throw "reduce expects the initial value once: as initial= or before the block"

    var $i = 1
    var $res = null
    { args.has("initial")           }: $res = args["initial"]
    { args.block and args.size > 0  }: $res = fn
    {                               }: $res = this[1]; $i = 2

    while $i <= this.size:
        $res = block($res, this.get($i))
        $i += 1
    return $res

#. List.sum: return the addition of all elements using '+'
_sum = ->
    var $sum = 0
    this.each: e -> $sum += e
    return $sum

# the default a function was given (min, max, ... of an empty collection), else undefined: there
# is no value possible
_defaultOf = as ->
    if as.size > 0: return as[1]
    undefined

#. List.min: return the smallest element
_min = default ->
    if this.size == 0: return _defaultOf(args)
    if this.size == 1: return this[1]
    var $min = this[1]
    this.each: e -> if compare(e, $min) == -1: $min = e
    return $min

#. List.max: return the largest element
_max = default ->
    if this.size == 0: return _defaultOf(args)
    if this.size == 1: return this[1]
    var $max = this[1]
    this.each: e -> if compare(e, $max) == 1: $max = e
    return $max

#. List.mean: return the sum divided by size (the average)
_mean = default ->
    if this.size == 0: return _defaultOf(args)
    this.sum / this.size

#. List.median: return the middle element once sorted; of an even number, the mean of the middle two
_median = default ->
    if this.size == 0: return _defaultOf(args)
    sorted = this.sort
    mid = this.size // 2 + 1
    if this.size % 2 == 1: return sorted[mid]
    (sorted[mid - 1] + sorted[mid]) / 2

innerqsort = list, smallerfn, b, e ->
    if e - b < 1: return
    pivot = list[b]
    var $at = b + 1
    var $end = e
    while $at <= $end:
        check = list[$at]
        { smallerfn(check, pivot) }: list[$at - 1] = check; $at += 1
        {                         }: list[$at] = list[$end]; list[$end] = check; $end -= 1
    list[$end] = pivot
    innerqsort(list, smallerfn, b, $end - 1)
    innerqsort(list, smallerfn, $end + 1, e)

qsort = list, smallerfn ->
    if isArray(list):
        innerqsort(list, smallerfn, 1, list.size)
        return list
    list = Array.new(list)
    innerqsort(list, smallerfn, 1, list.size)
    return list.toList

#. List.sort: return a sorted list
#. [block] use passed in block as comparison function, otherwise sort small to large
_sort = fn -> qsort(this, args.block or fn or isSmaller)
#. MutableList.sort: a new sorted #List; this list does not change (see #sortInPlace)
#. [block] use passed in block as comparison function, otherwise sort small to large
_mutablelist_sort = fn -> qsort(this.toList, args.block or fn or isSmaller)
#. MutableList.sortInPlace: sort the elements in place; returns this list
#. [block] use passed in block as comparison function, otherwise sort small to large
#. > xs = List.mutable(3, 1, 2); xs.sortInPlace; xs.toList == [1, 2, 3]
_mutablelist_sortInPlace = fn -> qsort(this, args.block or fn or isSmaller)

randomize = arr ->
    size = arr.size
    var at = 1
    size.times: n ->
        rnd = n + random(size - n + 1)
        assert(rnd >= n and rnd <= size)
        tmp = arr[rnd]
        arr[rnd] = arr[n]
        arr[n] = tmp
    arr

#. List.randomize: return a randomized list (shuffle the list)
#. MutableList.randomize: a new #List of the elements shuffled; this list does not change (see
#. #randomizeInPlace)
_randomize = -> randomize(Array.new(this)).toList

#. Number: given a string, it parses it to a number or returns null
#. given a number it returns the number
#. returns null otherwise
Number = s ->
    if isNumber(s): return s
    # TODO regex for [0-9_-+]
    v = try(_json_parse(s.toString))
    if isNumber(v): return v
    return null

# TODO only flatten one level, unless asked?
_flatten2 = ls, arr ->
    ls.each(e ->
        if isList(e): _flatten2(e, arr); return
        if isArray(e): _flatten2(e, arr); return
        arr.add(e)
    )

#. List.flatten: return a single list where all elements that are lists themselves have been merged
#. at the moment, flatten will merge all such lists before merging their elements
#. > [[1,2],3,[4,5]].flatten == [1,2,3,4,5]
_flatten = ->
    arr = Array.new
    _flatten2(this, arr)
    return arr.toList

#. List.join(sep=""): return a #String separated by #sep
#. > ["hello", "world"].join(" ") == "hello world"
_join = sep ->
    if this.size == 0: return ""
    sep = sep or ""

    var $res = toString(this[1])
    var $i = 2
    while $i <= this.size:
        $res = $res.cat(sep).cat(toString(this[$i]))
        $i += 1
    return $res

#. Array.addAll(*lists): add all elements of each #List, #Array, #Set or other collection with each to
#. the end of this list; returns the list
#. > Array.new.addAll([1, 2], [3]).toList == [1, 2, 3]
_addAll = ->
    # all of them first: a list can be added to itself, and when one is no collection none is added
    all = Array.new
    args.each: ls ->
        if isList(ls) or isMutableList(ls): all.cat(ls.toList)
        else: ls.each(e -> all.add(e))
    this.cat(all)

#. String.split(on): return a #List with the #String broken up at every occurance of #on
#. splitting on "" returns the characters, as strings: "abc".split("") == ["a", "b", "c"]
#. [keepempty] option to keep empty results
#. [trim] trim the results
#. [limit] limit how many times to break up the string
#. > "hello world".split == ["hello","world"]
#. > "a, b, , d, e".split(",",trim=true) == ["a", "b", "d", "e"]
# TODO add from, add backward
# TODO optimize both find and process, the conditions are static
_split = on ->
    # TODO on should support a regex and default to breaking whitespace
    # not `on or " "`: "" is falsy, but splitting on "" means splitting into characters
    on = { isUndefined(on) or on == null }: " " # TODO Regex("\\s+")
         {                              }: on
    empty = bool(args.has("keepempty"),  args["keepempty"], true)
    trim = args["trim"]
    limit = args["limit"]

    res = Array.new

    find = start ->
        { isRegex(on) }: b, e = on.find(this, start)
                         if not b: return
                         return b, e - b + 1
        {             }: return this.find(on, start), on.size

    process = s ->
        s = { isString(trim) or isRegex(trim) }: s.trim(trim)
            { trim                            }: s.trim
            {                                 }: s
        if not empty and s.size == 0: return
        res.add(s)

    if on == "":
        var $at = 1
        while $at <= this.size:
            if limit and res.size >= limit - 1:
                process(this[$at:])
                return res.toList
            process(this[$at:$at])
            $at += 1
        return res.toList

    loop = start ->
        end, len = find(start)
        if not end:
            process(this[start:])
            return
        if end >= start:
            process(this[start:end - 1])
            if limit and res.size >= limit - 1:
                process(this[end + len:])
                return
            goto loop(end + len)
    loop(1)
    return res.toList

#. Number.times([fn]): call a block or #fn so many times
#. > 10.times: print "hello" #. will print hello ten times
_times = fn ->
    if this <= 0: return
    block = args.block or fn
    if not block: throw "times expects a block or fn"

    var $at = 0
    loop:
        if $at >= this: return
        $at += 1
        block($at)

#. Number.to(to, [fn]): call a block or #fn by counting upto #to; without either, a #List of
#. those numbers
#. > 10.to(15): print "hello" #. will print hello 6 times
#. > 1.to(4) == [1, 2, 3, 4]
#. > 1.to(10).map(i -> i * i).sum == 385
_to = to, fn ->
    if not isNumber(to): throw "to expects a number"
    block = args.block or fn

    from, to = { this <= to }: multi(this - 1, to)
               {            }: multi(to - 1, this)

    if not block:
        list = List.mutable
        var $n = from
        while $n < to: list.add($n += 1)
        return list.toList

    var $at = from
    loop:
        if $at >= to: return
        $at += 1
        block($at)

_install(Int._methods, "times", _times)
_install(Int._methods, "to", _to)

_str = o ->
    if isString(o): return o
    if isBytes(o) or isMutableBytes(o): return _bytes_text(o)
    if isBuffer(o): return o.readString
    if isNumber(o): return o.toChar
    if isList(o) or isArray(o): return o.flatten(true).map(_str).join
    return "$o"

#. toString(value): a #String representation of #value, using its toString method if it has one;
#. an object of a class shows its class and fields, with a * when the class has var fields:
#. `Point(x=3, y=4)`, `*Counter(count=2)`; a value object its fields by name: `{x=1, y=2}`
toString = o(=undefined) ->
    s = o?toString
    if s: return s
    if _is_user_object(o) or isObject(o): return _value_text(o, [])
    repr(o)

# a map key as written in a literal: a name as it is, other keys as values
_key_text = (k, seen ->
    if isString(k) and k.size > 0 and Regex("^[a-zA-Z_][a-zA-Z0-9_\$]*\$").match(k): return k
    _value_text(k, seen)
)

# a value as hotel code, inside the text of a collection; seen holds the collections around it
_value_text = (v, seen ->
    if isString(v) or isFloat(v): return repr(v)
    collection = isList(v) or isArray(v) or isSet(v) or isMutableSet(v) or isMap(v) or isHashMap(v)
    if collection or isObject(v):
        if seen.any(s -> _same(s, v)): return "<circular>"
        seen = seen.cat([v])
        text = x -> _value_text(x, seen)
        { isList(v) or isArray(v)   }: return "[" + v.map(text).join(", ") + "]"
        { isSet(v) or isMutableSet(v) }: return "[|" + v.map(text).join(", ") + "|]"
        { isMap(v) or isHashMap(v) }:
            if v.size == 0: return "[=]"
            return "[" + v.map(k, x -> _key_text(k, seen) + "=" + text(x)).join(", ") + "]"
        s = v?toString
        if isString(s): return s
        return "{" + Object.keys(v).filter(k -> k != "class").sort.map(k -> _key_text(k, seen) + "=" + text(Object.get(v, k))).join(", ") + "}"
    s = v?toString
    if isString(s): return s
    if _is_user_object(v) and not _names_of(v).has("toString"):
        if seen.any(s -> _same(s, v)): return "<circular>"
        seen = seen.cat([v])
        star = { isMutableObject(v) }: "*"
               {                    }: ""
        return star + _type_name(v) + "(" + _fields_of(v).map(kv -> kv[1] + "=" + _value_text(kv[2], seen)).join(", ") + ")"
    repr(v)
)

#. List.toString: the list as hotel code, `[1, "a", [2, 3]]`; elements with a toString of their
#. own show what it gives, a list inside itself shows as <circular>
#. > [1, "a", [2, 3]].toString == "[1, \"a\", [2, 3]]"
#. Set.toString: the set as hotel code, `[|1, 2|]`
#. > [|1, 2|].toString == "[|1, 2|]"
#. Map.toString: the map as hotel code, `[a=1, 2="b"]`, the empty map as `[=]`
#. > [a=1, 2="b"].toString == "[a=1, 2=\"b\"]"
#. MutableList.toString: the elements as hotel code, like List.toString: `[1, 2]`
#. MutableSet.toString: the elements as hotel code, like Set.toString: `[|1, 2|]`
#. MutableMap.toString: the entries as hotel code, like Map.toString: `[a=1]`
_collection_toString = -> _value_text(this, [])
_install_method(List, "toString", _collection_toString)
_install_method(Array, "toString", _collection_toString)
_install_method(Set, "toString", _collection_toString)
_install_method(MutableSet, "toString", _collection_toString)
_install_method(Map, "toString", _collection_toString)
_install_method(HashMap, "toString", _collection_toString)

# a value as "$v" and print write it: plain values (strings, numbers, booleans, null) as the
# VM writes them, anything else as toString gives it
_text_of = v(=undefined) ->
    { isString(v)                                                 }: v
    { isNumber(v) or isBool(v) or _same(v, null) or isUndefined(v) }: _String_cat(v)
    {                                                             }: toString(v)
# "$a $b" when a part is not plain (see _String_text)
_set_text_fallback(-> args.slice.map(_text_of).join(""))
# print when a value or option is not plain: the values as one string, the options as text, a
# missing option is its default, a null or false one writes nothing
_print_option = (v -> { v }: _text_of(v)
                      { }: "")
_set_print_fallback(->
    text = args.slice.map(_text_of).join(_print_option(args.get("sep", " ")))
    print(text, begin=_print_option(args.get("begin", "")), end=_print_option(args.get("end", "\n")))
)

#. String(*values): the text of all values together: a String as it is, Bytes, MutableBytes and
#. Buffers read as utf8 (each invalid part as U+FFFD), a number as the character of that code point,
#. lists flattened, anything else as toString writes it
#. > String(Bytes(104, 105)) == "hi"
_install_constructor(String, (String = (->
    if args.size == 0: return ""
    if args.size == 1: return _str(args[1])
    arr = Array.new
    args.each: a -> arr.add(_str(a))
    arr.join
)))

# TODO should have special boot places for string, list and such
#. String.each: for ever character run block or function given
_install_method(String, "times", (times = (n ->
    arr = Array.new
    n.times: arr.add(this)
    arr.join("")
)))
#. String.isEmpty: true for "", which is not falsy, so use this
#. > "".isEmpty and not "a".isEmpty
_install_method(String, "isEmpty", (isEmpty = -> this.size == 0))
_install_method(String, "each", _each)
_install_method(String, "map", _map)
_install_method(String, "random", _get_random)


#. String.split: split the string wherever args[1] occurs, returns a list of string fragments
_install_method(String, "split", _split)
#. String.replace: replace all occurances of args[1] with args[2], returns a new "String"
_install_method(String, "replace", (replace = (from, to ->
    if from.size == 0: return this
    if not this.find(from): return this
    return this.split(from).join(to)
)))

_install_method(Args, "each", _each)
_install_method(Args, "map", _map)
_install_method(Args, "find", _find)
_install_method(Args, "reduce", _reduce)
_install_method(Args, "filter", _filter)
_install_method(Args, "flatten", _flatten)
_install_method(Args, "join", _join)

#. Set.sort: return a sorted #List of the elements
#. [block] use passed in block as comparison function, otherwise sort small to large
_set_sort = fn -> qsort(this.toList, args.block or fn or isSmaller)
#. MutableSet.sort: a sorted #List of the elements, like #Set.sort; this set does not change (see
#. #sortInPlace)
#. MutableSet.sortInPlace: put the elements in sorted order, in place; returns this set
#. [block] use passed in block as comparison function, otherwise sort small to large
#. > s = Set.mutable(3, 1, 2); s.sortInPlace; s.toList == [1, 2, 3]
_mutableset_sort = fn ->
    sorted = qsort(this.toList, args.block or fn or isSmaller)
    if sorted == this.toList: return this
    this.clear.addAll(sorted)
#. Set.first: the first element added, undefined if empty
_first = -> this.get(1)
#. Set.last: the last element added, undefined if empty
_last = -> this.get(-1)

#. List.addAll(*lists): a new #List with all elements of each added at the end; it can be any
#. collection with each
_list_addAll = ->
    res = this.mutable
    args.each: ls -> res.addAll(ls)
    res.toList
#. Set.addAll(*lists): a new #Set with all elements of each added, those not in it yet
_set_addAll = ->
    res = this.mutable
    args.each: ls -> res.addAll(ls)
    res.toSet


#. List.isEmpty: true if there are no elements; an empty collection is not falsy, so use this
#. > [].isEmpty and not [1].isEmpty
_isEmpty = -> this.size == 0

#. List.indexOf(element): the position of the first element == element, or null if not there
#. > [5, 6, 7].indexOf(6) == 2
_indexOf = element ->
    size = this.size
    var $at = 0
    while $at < size:
        $at += 1
        if this[$at] == element: return $at
    null

# if e (at position at) passes the predicate of any, all or count: a block called as
# block(e, at), a native fn as fn(e), or e itself when neither is given
_passes = block, fn, e, at ->
    { block }: block(e, at)
    { fn    }: fn(e)
    {       }: e

#. List.any(predicate): true if the predicate is true for at least one element
#. [block] the predicate, called as `block(e, at)`
#. without a predicate, true if at least one element is truthy
#. > [1, 2, 3].any(x -> x > 2)
_any = fn(=null) ->
    block = _blockOr(args.block, fn)
    size = this.size
    var $at = 0
    while $at < size:
        $at += 1
        if _passes(block, fn, this[$at], $at): return true
    false

#. List.all(predicate): true if the predicate is true for every element, also when there are none
#. [block] the predicate, called as `block(e, at)`
#. without a predicate, true if every element is truthy
#. > [1, 2, 3].all(x -> x > 0)
_all = fn(=null) ->
    block = _blockOr(args.block, fn)
    size = this.size
    var $at = 0
    while $at < size:
        $at += 1
        if not _passes(block, fn, this[$at], $at): return false
    true

#. List.count(predicate): the number of elements for which the predicate is true
#. [block] the predicate, called as `block(e, at)`
#. without a predicate, the number of truthy elements
#. > [1, 2, 3, 4].count(x -> x % 2 == 0) == 2
_count = fn(=null) ->
    block = _blockOr(args.block, fn)
    size = this.size
    var $n = 0
    var $at = 0
    while $at < size:
        $at += 1
        if _passes(block, fn, this[$at], $at): $n += 1
    $n

# other as something with has: a Set or MutableSet as is, else other.toSet
_asSet = other ->
    if isSet(other) or isMutableSet(other): return other
    other.toSet

#. Set.subsetOf(other): true if every element of this set is also in other, a #Set,
#. #MutableSet or #List
#. > [|1, 2|].subsetOf([|1, 2, 3|])
_subsetOf = other ->
    set = _asSet(other)
    this.all(e -> set.has(e))

#. Set.disjoint(other): true if no element of this set is in other, a #Set, #MutableSet or #List
#. > [|1, 2|].disjoint([|3|])
_disjoint = other ->
    set = _asSet(other)
    not this.any(e -> set.has(e))

# if the entry k, v (at position at) of a map passes the predicate of any, all, count and find:
# block(k, v, at), or v itself when there is no block
_map_passes = block, k, v, at ->
    { block }: block(k, v, at)
    {       }: v

#. Map.any(predicate): true if `predicate(key, value, at)` is true for at least one entry
#. without a predicate, true if at least one value is truthy
#. > [a=1, b=2].any(k, v -> v > 1)
_map_any = fn(=null) ->
    block = args.block or fn
    keys = this.keys
    var $at = 0
    while $at < keys.size:
        $at += 1
        k = keys[$at]
        if _map_passes(block, k, this[k], $at): return true
    false

#. Map.all(predicate): true if `predicate(key, value, at)` is true for every entry, also when
#. there are none; without a predicate, true if every value is truthy
#. > [a=1, b=2].all(k, v -> v > 0)
_map_all = fn(=null) ->
    block = args.block or fn
    keys = this.keys
    var $at = 0
    while $at < keys.size:
        $at += 1
        k = keys[$at]
        if not _map_passes(block, k, this[k], $at): return false
    true

#. Map.count(predicate): the number of entries for which `predicate(key, value, at)` is true
#. without a predicate, the number of truthy values
#. > [a=1, b=2, c=3].count(k, v -> v > 1) == 2
_map_count = fn(=null) ->
    block = args.block or fn
    keys = this.keys
    var $n = 0
    var $at = 0
    while $at < keys.size:
        $at += 1
        k = keys[$at]
        if _map_passes(block, k, this[k], $at): $n += 1
    $n

#. Map.find(value): the key and value of the first entry with that value, or nothing
#. [block] if not given a value but a block, the first entry for which `block(key, value, at)` is
#. true
#. > [a=1, b=2].find(2) == "b"
#. > k, v = [a=1, b=2].find(k, v -> v > 1); assert k == "b" and v == 2
_map_find = value ->
    block = _blockOr(args.block, value)
    if not block and args.size == 0: throw "find expects a value or a block"
    keys = this.keys
    var $at = 0
    while $at < keys.size:
        $at += 1
        k = keys[$at]
        v = this[k]
        found = { block }: block(k, v, $at)
                {       }: v == value
        if found: return k, v
    return

#. Map.reduce([fn]): reduce the entries to a single value: `block(acc, key, value)` gives the
#. next acc
#. [initial] the first acc, else the first value, and the first entry is skipped; with a block it
#. can also be passed as the first argument
#. > [a=1, b=2].reduce(0): acc, k, v -> acc + v
_map_reduce = fn ->
    block = args.block or fn
    if not block: throw "reduce expects a block or fn"
    if args.block and args.size > 0 and args.has("initial"):
        throw "reduce expects the initial value once: as initial= or before the block"

    keys = this.keys
    var $i = 1
    var $res = null
    { args.has("initial")          }: $res = args["initial"]
    { args.block and args.size > 0 }: $res = fn
    { keys.size > 0                }: $res = this[keys[1]]; $i = 2
    {                              }: $res = undefined

    while $i <= keys.size:
        k = keys[$i]
        $res = block($res, k, this[k])
        $i += 1
    $res

#. Map.first: the key and value of the first entry, undefined if empty
#. > k, v = [a=1, b=2].first; assert k == "a" and v == 1
_map_first = ->
    k = this.keys.first
    if isUndefined(k): return k
    return k, this[k]

#. Map.last: the key and value of the last entry, undefined if empty
_map_last = ->
    k = this.keys.last
    if isUndefined(k): return k
    return k, this[k]

#. Map.min(default): the key and value of the entry with the smallest value, the first of equal
#. ones; default (or undefined) if the map is empty
#. > [a=3, b=1, c=2].min == "b"
_map_min = default ->
    keys = this.keys
    if keys.size == 0: return _defaultOf(args)
    var $k = keys[1]
    var $v = this[$k]
    var $at = 1
    while $at < keys.size:
        $at += 1
        k = keys[$at]
        v = this[k]
        if compare(v, $v) == -1: $k = k; $v = v
    return $k, $v

#. Map.max(default): the key and value of the entry with the largest value, the first of equal
#. ones; default (or undefined) if the map is empty
#. > counts = [a=1, b=3, c=2]; k, v = counts.max; assert k == "b" and v == 3
_map_max = default ->
    keys = this.keys
    if keys.size == 0: return _defaultOf(args)
    var $k = keys[1]
    var $v = this[$k]
    var $at = 1
    while $at < keys.size:
        $at += 1
        k = keys[$at]
        v = this[k]
        if compare(v, $v) == 1: $k = k; $v = v
    return $k, $v

# entry a before entry b: by value, equal values by key
_entrySmaller = a, b ->
    c = compare(a[2], b[2])
    c == -1 or (c == 0 and compare(a[1], b[1]) == -1)

#. Map.sort: a #Map of the entries sorted by value, small to large, equal values by key
#. [block] use passed in block as comparison function, on two [key, value] entries
#. > [a=3, b=1, c=2].sort == [b=1, c=2, a=3]
#. > [b=1, a=2].sort(x, y -> x[1] < y[1]) == [a=2, b=1]
_map_sort = fn -> _map_from_pairs(qsort(this.toList, args.block or fn or _entrySmaller))

#. Map.toList: a #List of the entries as [key, value] lists, in order
#. > [a=1, b=2].toList == [["a", 1], ["b", 2]]
_map_toList = -> this.map(k, v -> [k, v])

_install_method(Set, "random", _get_random)
_install_method(Set, "each", _each)
_install_method(Set, "map", _map)
_install_method(Set, "reduce", _reduce)
_install_method(Set, "filter", _filter)
_install_method(Set, "sort", _set_sort)
_install_method(Set, "min", _min)
_install_method(Set, "max", _max)
_install_method(Set, "sum", _sum)
_install_method(Set, "mean", _mean)
_install_method(Set, "median", _median)
_install_method(Set, "join", _join)
_install_method(Set, "first", _first)
_install_method(Set, "last", _last)
_install_method(Set, "addAll", _set_addAll)
_install_method(Set, "any", _any)
_install_method(Set, "all", _all)
_install_method(Set, "count", _count)
_install_method(Set, "isEmpty", _isEmpty)
_install_method(Set, "subsetOf", _subsetOf)
_install_method(Set, "disjoint", _disjoint)
_install_method(List, "addAll", _list_addAll)
_install_method(List, "random", _get_random)
_install_method(List, "each", _each)
_install_method(List, "map", _map)
_install_method(List, "find", _find)
_install_method(List, "filter", _filter)
_install_method(List, "reduce", _reduce)
_install_method(List, "min", _min)
_install_method(List, "max", _max)
_install_method(List, "sum", _sum)
_install_method(List, "mean", _mean)
_install_method(List, "median", _median)
_install_method(List, "sort", _sort)
_install_method(List, "randomize", _randomize)
_install_method(List, "flatten", _flatten)
_install_method(List, "join", _join)
_install_method(List, "any", _any)
_install_method(List, "all", _all)
_install_method(List, "count", _count)
_install_method(List, "isEmpty", _isEmpty)
_install_method(List, "indexOf", _indexOf)

#. List.fill(n, [value or fn]): a new #List of #n elements: what a block or #fn gives for each
#. index, 1 to #n, or #value for each; a mutable #value throws, as all elements would share it
#. > List.fill(3, 0) == [0, 0, 0]
#. > List.fill(3): i -> i * i #. [1, 4, 9]
#. > readers = List.fill(10): !countWords() #. ten tasks
_list_fill = n, value(=undefined) ->
    if not isInt(n) or n < 0: throw "List.fill expects a count of 0 or more, not $(repr(n))"
    var $block = args.block
    if isDefined(value):
        if $block: throw "List.fill expects a value or a block, not both"
        { isFunction(value) }: $block = value
        {                   }:
            make = { isMutableList(value) }: "List.mutable"
                   { isMutableSet(value) }: "Set.mutable"
                   { isMutableMap(value) }: "Map.mutable"
                   { isMutableBytes(value) }: "Bytes.mutable"
                   { isBuffer(value) }: "Buffer.new"
                   { isMutableObject(value) }: _type_name(value) + "(...)"
            if make:
                throw "List.fill cannot fill with one $(_type_name(value)), all elements would share it; use a block: List.fill(n): $make"
            $block = (-> value)
    if not $block: throw "List.fill expects a value or a block"
    list = List.mutable
    var $at = 0
    while $at < n:
        $at += 1
        list.add($block($at))
    list.toList
_install_static(List, "fill", _list_fill)

#. Task.waitAll(tasks): wait for each of #tasks (a list, or the tasks as arguments) and give a
#. #List of their values in that order; when one failed, throw its error, after waiting for the
#. tasks before it
#. > Task.waitAll(List.fill(3): i -> !(i * 2)) == [2, 4, 6]
#. > Task.waitAll(!f(), !g()) #. f and g run at the same time
_task_waitAll = ->
    one = args.size == 1 and args[1]
    tasks = { isList(one) or isMutableList(one) or isSet(one) or isMutableSet(one) }: one
            {                                                                     }: args
    values = List.mutable
    tasks.each: t -> values.add(t.value)
    values.toList
_install(Task, "waitAll", _task_waitAll)

#. Map.each([fn]): for every key,value pair in the map call the passed in block or #fn
#. [block] block to call using `block(key, value, at)`
_install_method(Map, "each", (each = (fn ->
    block = args.block or fn
    if not block: throw "each expects a block or fn"
    this.keys.each: k, n -> block(k, this[k], n)
)))
#. Map.map([fn]): return a list with the results of calling the passed in block or #fn
#. [block] block to call using `block(key, value, at)`
_install_method(Map, "map", (map = (fn ->
    block = args.block or fn
    if not block: throw "map expects a block or fn"
    this.keys.map: k, n -> block(k, this[k], n)
)))
_object_each = (m, fn ->
    block = args.block or fn
    if not block: throw "each expects a block or fn"
    keys = Object.keys(m)
    keys.each: k, n -> block(k, Object.get(m, k), n)
)
_object_map = (m, fn ->
    block = args.block or fn
    if not block: throw "map expects a block or fn"
    keys = Object.keys(m)
    keys.map: k, n -> block(k, Object.get(m, k), n)
)
_object_filter = (m, fn ->
    block = args.block or fn
    if not block: throw "filter expects a block or fn"
    HashMap.new(m).filterInPlace(block).toObject
)
#. Map.filter(predicate|block): a new #Map with only the entries for which
#. `block(key, value, at)` is true
#. > [a=1, b=2].filter(k, v -> v > 1) == [b=2]
_map_filter = (fn ->
    block = args.block or fn
    if not block: throw "filter expects a block or fn"
    pairs = Array.new
    this.each(k, v, n -> if block(k, v, n): pairs.add([k, v]))
    _map_from_pairs(pairs)
)
#. Map.setAll(*maps): a new #Map with the entries of all maps set in it: #Maps, #Objects,
#. #MutableMaps or [key, value] #Lists
_map_setAll = (->
    var $res = this
    var $i = 1
    while $i <= args.size:
        $res = Map($res, args[$i])
        $i += 1
    $res
)
_install_method(Map, "filter", _map_filter)
_install_method(Map, "setAll", _map_setAll)
_install_method(Map, "any", _map_any)
_install_method(Map, "all", _map_all)
_install_method(Map, "count", _map_count)
_install_method(Map, "isEmpty", _isEmpty)
_install_method(Map, "find", _map_find)
_install_method(Map, "reduce", _map_reduce)
_install_method(Map, "min", _map_min)
_install_method(Map, "max", _map_max)
_install_method(Map, "sort", _map_sort)
_install_method(Map, "toList", _map_toList)
_install_method(Map, "first", _map_first)
_install_method(Map, "last", _map_last)

_install(Object, "each", _object_each)
_install(Object, "map", _object_map)
_install(Object, "filter", _object_filter)

#. HashMap.map(transform|block): return a list of all elements, with transform applied to them
_hashmap_map = (fn ->
    block = args.block or fn
    if not block: throw "map expects a block or fn"
    res = Array.new
    this.each(k, v, n -> res.add(block(k, v, n)))
    res.toList
)

#. MutableMap.filter(predicate|block): a new #Map of the entries for which `block(key, value, at)`
#. is true; this map does not change (see #filterInPlace)
#. MutableMap.filterInPlace(predicate|block): remove the entries for which `block(key, value, at)`
#. is not true; returns this map
#. > m = Map.mutable(a=1, b=2); m.filterInPlace(k, v -> v > 1); m.toMap == [b=2]
_hashmap_filter = (fn ->
    block = args.block or fn
    if not block: throw "filter expects a block or fn"
    drop = Array.new
    this.each(k, v, n -> if not block(k, v, n): drop.add(k))
    drop.each(k -> this.del(k))
    this
)

_install_method(HashMap, "map", _hashmap_map)
_install_method(HashMap, "filter", _map_filter)
_install_method(HashMap, "filterInPlace", _hashmap_filter)
_install_method(HashMap, "any", _map_any)
_install_method(HashMap, "all", _map_all)
_install_method(HashMap, "count", _map_count)
_install_method(HashMap, "isEmpty", _isEmpty)
_install_method(HashMap, "find", _map_find)
_install_method(HashMap, "reduce", _map_reduce)
_install_method(HashMap, "min", _map_min)
_install_method(HashMap, "max", _map_max)
_install_method(HashMap, "sort", _map_sort)
_install_method(HashMap, "toList", _map_toList)

# TODO perhaps these methods must lock the array?
_install_method(Array, "addAll", _addAll)
_install_method(Array, "random", _get_random)
_install_method(Array, "each", _each)
_install_method(Array, "map", _map)
_install_method(Array, "find", _find)
_install_method(Array, "filter", _filter)
_install_method(Array, "filterInPlace", _mutablelist_filter)
_install_method(Array, "reduce", _reduce)
_install_method(Array, "min", _min)
_install_method(Array, "max", _max)
_install_method(Array, "sum", _sum)
_install_method(Array, "mean", _mean)
_install_method(Array, "median", _median)
_install_method(Array, "sort", _mutablelist_sort)
_install_method(Array, "sortInPlace", _mutablelist_sortInPlace)
_install_method(Array, "randomize", _randomize)
#. MutableList.randomizeInPlace: shuffle the elements in place; returns this list
_install_method(Array, "randomizeInPlace", (-> randomize(this)))
_install_method(Array, "flatten", _flatten)
_install_method(Array, "join", _join)
_install_method(Array, "any", _any)
_install_method(Array, "all", _all)
_install_method(Array, "count", _count)
_install_method(Array, "isEmpty", _isEmpty)
_install_method(Array, "indexOf", _indexOf)

# Bytes and MutableBytes: the bytes as numbers from 0 to 255
[Bytes, MutableBytes].each: cls ->
    _install_method(cls, "each", _each)
    _install_method(cls, "map", _map)
    _install_method(cls, "reduce", _reduce)
    _install_method(cls, "random", _get_random)
    _install_method(cls, "any", _any)
    _install_method(cls, "all", _all)
    _install_method(cls, "count", _count)
    _install_method(cls, "isEmpty", _isEmpty)
    _install_method(cls, "indexOf", _indexOf)

_install_method(MutableSet, "random", _get_random)
_install_method(MutableSet, "each", _each)
_install_method(MutableSet, "map", _map)
_install_method(MutableSet, "reduce", _reduce)
_install_method(MutableSet, "filter", _filter)
_install_method(MutableSet, "filterInPlace", _mutableset_filter)
_install_method(MutableSet, "sort", _set_sort)
_install_method(MutableSet, "sortInPlace", _mutableset_sort)
_install_method(MutableSet, "min", _min)
_install_method(MutableSet, "max", _max)
_install_method(MutableSet, "sum", _sum)
_install_method(MutableSet, "mean", _mean)
_install_method(MutableSet, "median", _median)
_install_method(MutableSet, "join", _join)
_install_method(MutableSet, "first", _first)
_install_method(MutableSet, "last", _last)
_install_method(MutableSet, "any", _any)
_install_method(MutableSet, "all", _all)
_install_method(MutableSet, "count", _count)
_install_method(MutableSet, "isEmpty", _isEmpty)
_install_method(MutableSet, "subsetOf", _subsetOf)
_install_method(MutableSet, "disjoint", _disjoint)

_install_method(IdentitySet, "each", _each)
_install_method(IdentitySet, "map", _map)
_install_method(IdentitySet, "reduce", _reduce)

_errorConstructor = msg(=null) ->
    stack = Task.stacktrace(1)
    args.namesmap.set("stack", stack).set("msg", msg).set("class", this.class).toObject

_install(Error, "call", _errorConstructor)
_install(ArgumentError, "call", _errorConstructor)
_install(UndefinedError, "call", _errorConstructor)
# the lines of a StackTrace, as Error.toString shows them
_stackText = stack ->
    ls = Array.new
    ls.add("stack: ", stack.task, "\n")
    var $x = 1
    loop:
        file, fn, line = stack.get($x)
        if not file: break
        ls.add("  at ", file, ":", line, " ", fn, "\n")
        $x += 1
    ls.join

_install(Error, "class", {
    throw = -> throw this
    toString = ->
        text = "Error: $(this.msg)\n" + _stackText(this.stack)
        # an undefined caused it: where it came from
        origin = this?origin
        if origin: return text + "undefined from:\n" + _stackText(origin)
        text
})
# what a DeadlockError says first: how many tasks wait for each other (each in its cycle)
_deadlockSummary = e ->
    n = e.cycle.size
    { n == 1 }: "deadlock: a task waits for its own result"
    {        }: "deadlock: $n tasks wait for each other"

# a line of a task in a deadlock: what it waits for, held by whom, and whether it got the error
_deadlockLine = c ->
    { c.threw }: "$(c.text) (it got this error)"
    {         }: c.text

_install(DeadlockError, "class", {
    throw = -> throw this
    toString = ->
        ls = Array.new
        ls.add("Error: ", _deadlockSummary(this), "\n")
        this.cycle.each: c ->
            ls.add(_deadlockLine(c), "\n")
            var $x = 1
            loop:
                file, fn, line = c.stack.get($x)
                if not file: break
                ls.add("  at ", file, ":", line, " ", fn, "\n")
                $x += 1
        return ls.join
})

isa = o, class ->
    if isUserClass(class): return _isa(class, o)
    var $cls = o.class
    while $cls:
        if $cls == class: return true
        $cls = $cls?super
    return false

assert [1,[2,[]],"hello",[]].flatten == [1,2,"hello"]

dirname = file ->
    at = file.find("/", backward=true)
    if not at: return "."
    if at == 1: return "/"
    var $slash = at - 1
    while file[$slash] == '/': $slash -= 1
    return file[:$slash]

assert dirname("hello.html") == "."
assert dirname("/hello.html") == "/"
assert dirname("./hello.html") == "."
assert dirname("../hello.html") == ".."
assert dirname("../foo/test/hello.html") == "../foo/test"
assert dirname("//foo/..//../test///hello.html") == "//foo/..//../test"

filename = file ->
    at = file.find("/", backward=true)
    if not at: return file
    return file[at + 1:]

assert filename("hello.html") == "hello.html"
assert filename("/hello.html") == "hello.html"
assert filename("./hello.html") == "hello.html"
assert filename("../foo/test/hello.html") == "hello.html"

sleep = s -> io.wait(s)
wait  = s -> io.wait(s)

test = ->
    catch: e -> print "TEST FAILED:", args.slice.join(" "); print toString(e)
    args.block.call

#. object Mock: a very bare bones mock object
#. A mock object will record any method called on it, or setter that ran, or when invoked as function.
#. After a certain method should have been called, use #expect(method_name) to verify. Example:
#. > m = Mock.new
#. > objectToTest.setChangeHandler(m.observe)
#. > objectToTest.doSomething
#. > m.expect("onchanged")
Mock = {
#. new: create a new Mock object
    new = ->
        seen = Array.new
        observer = { # must be here, Mock.new.observer will invoke .call
            call = -> seen.add("call"); null
            _get = -> seen.add(args.msg); null
            _set = msg, value -> seen.add(msg); value
        }
        {
#. observer: the object that will record what happens
            observer = -> observer
#. expect(method_name): will throw an exception, if #method_name was never invoked. Returns #true otherwise.
#. Note: use expect("call") to verify the observer was invoked as function.
            expect = name ->
                loop:
                    if seen.size == 0: Error("Expect failed, no '$(name)' observed").throw
                    if seen.remove(1) == name: return true
        }
}

#. module

test "split":
    sp = "hello world".split
    assert sp.size == 2, sp[1] == "hello", sp[2] == "world"

test "Mock object works":
    m = Mock.new
    assert m.observer
    assert m.observer == m.observer # identity
    m.observer.foobar
    m.expect("foobar")
    fn = m.observer
    fn("hello")
    m.expect("call")
    assert try(m.expect("call"), "no-way") == "no-way"
    assert try(m.expect("hmm"), "no-way") == "no-way"


# TODO should be immutable
_module_paths = Array.new

# default module path: TL_MODULE_PATH if set; else a tl in a source checkout (with modules/
# next to it, like ./tl in the repo) uses that checkout's modules; else the installed modules
_default_module_path = ->
    dir = system.exe and dirname(system.exe)
    if dir and _Path_stat("$dir/modules/init.tl").ino != 0: return "$dir/modules"
    return "$(system.prefix)/lib/tl"
(_io_getenv("TL_MODULE_PATH") or _default_module_path()).split(":").each(p -> _module_paths.add(p))

# TODO should be keyed on start env?
_modules = HashMap.new

# resolve the first file from a certain module path
fileFromModulePath = name, path ->
    if path:
        file = "$path/$name"
        stat = _Path_stat(file); if stat.ino != 0: return file, stat
    _module_paths.each: p ->
        file = "$p/$name"
        stat = _Path_stat(file); if stat.ino != 0: return file, stat
    return null

assert [3000, 19, 10, 99].sort[1] == 10

compiler = (
    _env = _env_current()
    assert _env["Array"]
    assert _env["Arra" + "y"]
    bcode = _vm_get_compiler()
    # TODO somehow this name leaks into the global env below ... that must not be!
    _mod = _Module_new(bcode, "<compiler>")
    links = _module_links(_mod)
    linked = links.map(name -> _env[name])
    compiler = _module_run(_module_link(_mod, linked))
)

# TODO Env.current
_env = _env_current()
_env = _env_current()

# TODO when this works, move capturing the env up
#_env["fileFromModulePath"] = fileFromModulePath;
#_env["compiler"] = compiler

_x = (
    catch: e -> "got it"
    null - 1
    assert false
)
assert _x == "got it"

resolve2 = name, path ->
    res = _modules[name]
    if isDefined res: return res
    #print("RESOLVING 2: $name ($path)")
    catch: e -> return null, "Unable to read module '$name': $(e.msg)"
    file, stat = fileFromModulePath("$name.tlb", path)
    if file and _Path_stat(file[:-2]).mtime <= stat.mtime: # only load binary if not older then source
        #print("loading binary module", file)
        catch: e -> return null, "Unable to load module '$name': $(e.toString)"
        path = dirname(file)
        mod = compiler.load(_bufferFromFile(file), name=file[:-2], _env, (name -> resolve(name, path)))
        catch: e -> return null, "Unable to run module '$name': $(e.msg)"
        res = mod.run()
        return _modules.set(name, res)
    file = fileFromModulePath("$name.tl", path)
    if file:
        #print("loading module", file)
        catch: e -> return null, "Unable to compile module '$name': $(e.toString)"
        path = dirname(file)
        mod = compiler.load(_stringFromFile(file), name=file, _env, (name -> resolve(name, path)))
        catch: e -> return null, "Unable to run module '$name': $(e.msg)"
        res = mod.run()
        return _modules.set(name, res)
    return null
    return null, "Unable to read module '$name': no module found"

resolve = name, path(=null) ->
    res, fail = resolve2(name, path)
    if res: return res
    if fail: throw Error(fail)
    return undefined


io = resolve("io")

#. Graphics.toHTML: a web page that draws the graphics, as a String (see #Graphics.writeHTML)
_graphics_toHTML = ->
    file = fileFromModulePath("live/graphics.js")
    if not file: throw Error("cannot find live/graphics.js on the module path")
    # json may hold "</script>" in a text, a json string can say "<\/" instead
    drawing = this.toJSON.replace("</", "<\\/")
    [
        "<!DOCTYPE html>",
        "<meta charset=\"utf-8\"><title>hotel graphics</title>",
        "<style>body { margin: 16px; background: #fbfaf7; } canvas { display: block; }</style>",
        "<canvas id=\"drawing\"></canvas>",
        "<script>$(_stringFromFile(file))</script>",
        "<script>hotelGraphics.draw(document.getElementById(\"drawing\"), $drawing)</script>",
        ""
    ].join("\n")
_install_method(Graphics, "toHTML", _graphics_toHTML)

#. Graphics.writeHTML(file): write a web page to file that draws the graphics; open it in a browser
_graphics_writeHTML = file ->
    io.File(file).write(this.toHTML)
    this
_install_method(Graphics, "writeHTML", _graphics_writeHTML)

# TODO allow safe eval by not resolving modules and limited default env ...
_eval = env (#env#) ->
    { args["frame"] and env }: compiler.load(this, name="<eval>", link=args["frame"], env, _env, (name -> resolve(name))).frame(link=args["frame"])
    { args["frame"]         }: compiler.load(this, name="<eval>", link=args["frame"], _env, (name -> resolve(name))).frame(link=args["frame"])
    { env                   }: compiler.load(this, name="<eval>", env, _env, (name -> resolve(name))).run()
    {                       }: compiler.load(this, name="<eval>", _env, (name -> resolve(name))).run()

#. String.eval(Env env): evalute the string as a script to run in the passed in scope, or a default scope
_install_method(String, "eval", _eval)

test "eval":
    "x = 42\nreturn x".eval == 42

# an error a script did not catch, as `tl script.tl` shows it: its message, then each function of the
# script it passed through (not hotel's own) with its line of code, innermost first:
#     error: [1, 2, 3] has no 'sizee'; did you mean 'size'?
#       script.tl:2: print xs.sizee
_uncaughtText = e, stack ->
    cycle = isObject(e) and isList(e?cycle) and e.cycle
    msg = { isString(e)                         }: e
          { cycle                               }: _deadlockSummary(e)
          { isObject(e) and isDefined(e?msg)    }: toString(e.msg)
          {                                     }: toString(e)
    ls = Array.new
    ls.add("error: ", msg)
    # a deadlock: each task in it, what it waits for and where (the stack is that of the one that
    # threw, as in its cycle)
    if cycle:
        cycle.each: c -> ls.add("\n", _deadlockLine(c), _framesText(c.stack))
        return ls.join
    if not stack: return ls.join
    ls.add(_framesText(stack))
    # an undefined caused it: where it came from, the place to handle it
    origin = isObject(e) and e?origin
    if origin: ls.add("\nundefined from:", _framesText(origin))
    ls.join

# the frames of a stack as _uncaughtText shows them: those of the script, each with its line of code
_framesText = stack ->
    ls = Array.new
    sources = HashMap.new
    lineOf = file, line ->
        if not sources.has(file):
            sources[file] = try(_stringFromFile(file).split("\n", trim=false, keepempty=true), [])
        (sources[file][line] or "").trim
    frames = Array.new
    var $x = 1
    loop:
        file, fn, line = stack.get($x)
        if not file: break
        $x += 1
        # a deep stack keeps its first and last frames
        if file == "...":
            frames.add(List.mutable("...", 1, ""))
            continue
        if file == "" or file.startsWith("<") or not line or line < 1: continue
        at = { fn and fn != "" and not fn.startsWith("<") and not fn.startsWith("_") }: "$file:$line in $fn"
             {                                            }: "$file:$line"
        # a recursion shows each line once, with how many times it repeats
        if frames.size > 0 and frames[-1][1] == at: frames[-1][2] += 1
        else: frames.add(List.mutable(at, 1, lineOf(file, line)))
    shown = { frames.size <= 12 }: frames.toList
            {                   }: frames.toList[:8] + [["... $(frames.size - 11) more", 1, ""]] + frames.toList[-3:]
    shown.each: f ->
        times = { f[2] > 1 }: " (x$(f[2]))"
                {          }: ""
        code = { f[3] != "" }: ": $(f[3])"
               {            }: ""
        ls.add("\n  ", f[1], times, code)
    ls.join

# a parse or compile error in a script, as `tl script.tl` shows it: where it is, with its line of code
# (a parse error marks the place, and a missing `:`, `->`, `,` or bracket that fixes it), or null
_loadErrorText = file, text, e ->
    msg = { isString(e)                     }: e
          { isObject(e) and isString(e?msg) }: e.msg
          {                                 }: return null
    lines = text.split("\n", trim=false, keepempty=true)
    hints = resolve("parsehint")
    at = hints.parseErrorAt(msg)
    if not at:
        m = Regex("on line ([0-9]+)").match(msg)
        if not m: return null
        n = Number(m[1])
        return "error: $msg\n  $file:$n: $((lines[n] or "").trim)"
    # the statement that does not parse, as the live editor shows it
    found = hints.explain(text)
    place = found or at[2]
    label = { found }: found.label
            {       }: at[1]
    line = (lines[place.line] or "").replace("\t", " ")
    prefix = "  $file:$(place.line): "
    "error: $(label)\n$(prefix)$(line)\n" + " ".times(prefix.size + place.col - 1) + "^"

# run a repl, or every argument as a file; `tl --debug script.tl` shows an uncaught error with all
# frames, hotel's own too
runmain = all ->
    debug = all.size > 0 and all[1] == "--debug"
    as = { debug }: all[2:]
         {       }: all
    # the script being loaded (parsed and compiled): its errors show where in it they are
    var $loading = null
    # a value thrown that is not an Error (`throw "boom"`) still shows where it was thrown
    catch: e ->
        stack = Task.current.errorStack
        loadError = $loading and not debug and try(_loadErrorText($loading[1], $loading[2], e), null)
        { loadError }: print loadError
        { debug and (isObject(e) and isDefined(e?stack) or not stack) }: print "uncaught error:", toString(e)
        { debug }: print "uncaught error:", toString(e) + "\n" + _stackText(stack)
        {}: print _uncaughtText(e, (isObject(e) and e?stack) or stack)
        _set_exitcode(1)

    if as.size == 0: return resolve("commandline")()
    #if as[1] == "snippets": return snippets.run

    # tl --editor [file] [port]: the live editor, served in the browser
    if as[1] == "--editor":
        editor, stat = fileFromModulePath("live/server.tl")
        if not editor: throw Error("tl --editor: live/server.tl not found in the module path")
        # compiled (server.tlb next to it) when that is not older, as resolve2 loads a module
        bin = editor + "b"
        binStat = _Path_stat(bin)
        code = { binStat.ino != 0 and stat.mtime <= binStat.mtime }: _bufferFromFile(bin)
               {                                                }: _stringFromFile(editor)
        return compiler.load(code, name=editor, _env, (name -> resolve(name, dirname(editor)))).run(as[2:])

    file = as[1]
    if not io.Path(file).exists: throw "cannot find $file"
    path = dirname(io.readlink(file, file))
    text = _stringFromFile(file)
    $loading = [file, text]
    m = compiler.load(text, name=file, _env, (name -> resolve(name, path)))
    $loading = null
    return m.run(as[2:])

main = !runmain(args)

# this will only return when there are no more tasks to run
io.ioloop

# we are done, print the results, if any, error has already been printed
if main.value: print toString(main.value)
null
