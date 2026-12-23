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
#. try(expression, otherwise=null): the result of the expression, or `otherwise` if it throws an error
#. > try(Number("x").abs, 0) == 0
try = &test, &otherwise ->
    catch: return otherwise()
    if args.block: return args.block.call
    test()

asBool = v(=undefined) -> bool(v, true, false)
asBoolInv = v(=undefined) -> bool(v, false, true)
isSmaller = l, r -> return compare(l, r) == -1

#. min(*values): the smallest of two or more values; for a list use `List.min`
#. > min(3, 1, 2) == 1
min = l, r ->
    if args.size > 2: return args[2:].reduce(initial=l, (a, b -> min(a, b)))
    if l <= r: return l
    return r

#. max(*values): the largest of two or more values; for a list use `List.max`
#. > max(3, 1, 2) == 3
max = l, r ->
    if args.size > 2: return args[2:].reduce(initial=l, (a, b -> max(a, b)))
    if l >= r: return l
    return r

#. List.random: one of the elements, picked at random; undefined if there are none
_get_random = -> this.get(1 + random(this.size))

#. List.each(fn): call function or block `fn(element, index)` for each element, in order
#. > ["a", "b"].each: x, i -> print i, x
_each = fn ->
    block = _blockOr(args.block, fn)
    if not (block or fn): throw "each expects a block or fn"

    size = this.size
    var at = 0
    while at < size:
        at += 1
        { block }: block(this[at], at)
        {       }: fn(this[at])

#. List.map(fn): a new list with every element replaced by the result of function or block `fn(element, index)`
#. [fn] `index` counts from 1, and can be left out
#. > [1, 2, 3].map(x -> x * 2) == [2, 4, 6]
#. > ["a", "b"].map(x, i -> "$i: $x") == ["1: a", "2: b"]
_map = fn ->
    block = _blockOr(args.block, fn)
    if not (block or fn): throw "map expects a block or fn"

    size = this.size
    var at = 0

    res = List.mutable
    while at < size:
        at += 1
        e = { block }: block(this[at], at)
            {       }: fn(this[at])
        res.add(e)
    return res.toList

#. List.find(element, from=1): the index of an element, and the element itself as a second result, or null
#. [element] what to look for, or a function or block `fn(element, index)` that gives true for it
#. [from] the index to start looking at
#. > [5, 6, 7].find(6) == 2
#. > index, x = [1, 2, 4, 8].find(x -> x > 2); index == 3 and x == 4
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

#. Set.find(element): the index of an element, in the order they were added, and the element itself, or null
#. [element] what to look for, or a function or block `fn(element, index)` that gives true for it
#. > index, x = [|5, 6, 7|].find(x -> x > 5); index == 2 and x == 6
_set_find = element ->
    if args.size == 0 or isFunction(element):
        block = _blockOr(args.block, element)
        if not block: throw "find expects an element or a block"
        at, e = this.toList.find(block)
        if at: return at, e
        return null
    at = this.indexOf(element)
    if at: return at, element
    null

# the elements of coll for which block(e, at), or else fn(e), is true, as a MutableList
# the block, or a function given as the argument: called like a block, `block(e, at)`; a native
# function given (print, Number) is not, it is called with the element only
_blockOr = block, fn(=undefined) ->
    if block: return block
    if isFunction(fn): return fn
    null

_kept = coll, block, fn ->
    arr = List.mutable
    len = coll.size
    var at = 0
    while at < len:
        at += 1
        e = coll[at]
        c = { block }: block(e, at)
            {       }: fn(e)
        if c: arr.add(e)
    arr

#. List.filter(fn): a new list of only the elements for which function or block `fn(element, index)` gives true
#. without `fn` it leaves out the elements that are null or false
#. > [1, 2, 3, 4].filter(x -> x % 2 == 0) == [2, 4]
_filter = predicate ->
    arr = _kept(this, _blockOr(args.block, predicate), predicate or asBool)
    { isSet(this) or isMutableSet(this) }: arr.toSet
    {                                   }: arr.toList

#. Set.filter(fn): a new set of only the elements for which function or block `fn(element, index)` gives true

#. MutableList.filterInPlace(fn): keep only the elements for which `fn` gives true, see `List.filter`; returns the list
#. > xs = List.mutable(1, 2, 3); xs.filterInPlace(x -> x > 1); xs.toList == [2, 3]
_mutablelist_filter = predicate ->
    arr = _kept(this, _blockOr(args.block, predicate), predicate or asBool)
    if arr.size == this.size: return this
    this.clear
    this.addAll(arr)

#. MutableSet.filterInPlace(fn): keep only the elements for which `fn` gives true, see `Set.filter`; returns the set
_mutableset_filter = predicate ->
    arr = _kept(this, _blockOr(args.block, predicate), predicate or asBool)
    if arr.size == this.size: return this
    this.intersectInPlace(arr)

#. List.reduce(fn, initial): combine all elements into one value, by calling `fn(result, element)` for each
#. [fn] a function or block; what it returns is the `result` for the next call, and at the end the result of `reduce`
#. [initial] the first `result`, given by name or before a block; default the first element
#. an empty list gives `initial`, or undefined without it
#. > [1, 2, 3].reduce(a, b -> a + b) == 6
#. > ([1, 2, 3].reduce(10): result, x -> result + x) == 16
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

#. List.sum: all elements added together, strings joined; 0 for an empty list
#. > [1, 2, 3].sum == 6
_sum = ->
    if this.size == 0: return 0
    first = this[1]
    # what to add the first to, so that it stays what it is: a String or Bytes joins with a 0
    var $sum = { isString(first)                      }: ""
               { isBytes(first) or isMutableBytes(first) }: Bytes()
               {                                      }: 0
    this.each: e -> $sum += e
    return $sum

# the default a function was given (min, max, ... of an empty collection), else undefined: there
# is no value possible
_defaultOf = as ->
    if as.size > 0: return as[1]
    undefined

#. List.min(default=undefined): the smallest element, or `default` if the list is empty
_min = default ->
    if this.size == 0: return _defaultOf(args)
    if this.size == 1: return this[1]
    var $min = this[1]
    this.each: e -> if compare(e, $min) == -1: $min = e
    return $min

#. List.max(default=undefined): the largest element, or `default` if the list is empty
_max = default ->
    if this.size == 0: return _defaultOf(args)
    if this.size == 1: return this[1]
    var $max = this[1]
    this.each: e -> if compare(e, $max) == 1: $max = e
    return $max

#. List.mean(default=undefined): the average: the sum divided by how many there are, or `default` if the list is empty
_mean = default ->
    if this.size == 0: return _defaultOf(args)
    this.sum / this.size

#. List.median(default=undefined): the middle element when sorted, or the average of the middle two
#. [default] what to give when the list is empty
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
    if isMutableList(list):
        innerqsort(list, smallerfn, 1, list.size)
        return list
    list = list.mutable
    innerqsort(list, smallerfn, 1, list.size)
    return list.toList

#. List.sort(fn): a new list with the elements in order, from small to large
#. [fn] a function or block `fn(a, b)` that gives true if `a` must come before `b`
#. > [3, 1, 2].sort == [1, 2, 3]
#. > ["ccc", "a", "bb"].sort(a, b -> a.size > b.size) == ["ccc", "bb", "a"]
_sort = fn -> qsort(this, args.block or fn or isSmaller)
_mutablelist_sort = fn -> qsort(this.toList, args.block or fn or isSmaller)
#. MutableList.sortInPlace(fn): put the elements in order, see `List.sort`; returns the list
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

#. List.randomize: a new list with the elements in random order (shuffled)
_randomize = -> randomize(this.mutable).toList

#. Number(text): `Number(text)` reads the number in a string, or gives null if it holds something else
#. > Number("42") == 42 and Number("x") == null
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
        if isMutableList(e): _flatten2(e, arr); return
        arr.add(e)
    )

#. List.flatten: a new list where every list inside it, however deep, is replaced by its elements
#. > [[1, 2], 3, [4, [5]]].flatten == [1, 2, 3, 4, 5]
_flatten = ->
    arr = List.mutable
    _flatten2(this, arr)
    return arr.toList

#. List.join(separator=""): all elements as text in one string, with `separator` between them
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

#. MutableList.addAll(*others): add all elements of lists or sets at the end; returns the list
#. > List.mutable(1).addAll([2, 3], [4]).toList == [1, 2, 3, 4]
_addAll = ->
    # all of them first: a list can be added to itself, and when one is no collection none is added
    all = List.mutable
    args.each: ls ->
        if isList(ls) or isMutableList(ls): all.cat(ls.toList)
        else: ls.each(e -> all.add(e))
    this.cat(all)

#. String.split(on=" ", trim=false, keepempty=true, limit): a list of the parts between each `on`
#. [on] a string or `Regex`; "" gives all characters
#. [trim] true to remove the spaces around each part, or a string of the characters to remove
#. [keepempty] false to leave out empty parts
#. [limit] make at most this many parts; the last one has the rest of the string
#. > "a, b,, c".split(",", trim=true, keepempty=false) == ["a", "b", "c"]
#. > "a=b=c".split("=", limit=2) == ["a", "b=c"]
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

    res = List.mutable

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

#. Number.times(fn): call function or block `fn(index)` this many times, with `index` from 1
#. > 3.times: i -> print i
_times = fn ->
    if this <= 0: return
    block = args.block or fn
    if not block: throw "times expects a block or fn"

    var $at = 0
    loop:
        if $at >= this: return
        $at += 1
        block($at)

#. Number.to(last, fn): a list of the whole numbers from this one up to and including `last`
#. [fn] a function or block `fn(number)` to call for each number instead of making a list
#. counting is always upwards: `3.to(1)` gives the same as `1.to(3)`
#. > 1.to(4) == [1, 2, 3, 4]
#. > 1.to(3): i -> print i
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
    if isList(o) or isMutableList(o): return o.flatten(true).map(_str).join
    return "$o"

#. toString(value): the value as text, as `print` and `"$value"` write it; uses its `toString` method if it has one
#. > toString([1, "a"]) == "[1, \"a\"]"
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
    collection = isList(v) or isMutableList(v) or isSet(v) or isMutableSet(v) or isMap(v) or isMutableMap(v)
    if collection or isObject(v):
        if seen.any(s -> _same(s, v)): return "<circular>"
        seen = seen.cat([v])
        text = x -> _value_text(x, seen)
        { isList(v) or isMutableList(v) }: return "[" + v.map(text).join(", ") + "]"
        { isSet(v) or isMutableSet(v) }: return "[|" + v.map(text).join(", ") + "|]"
        { isMap(v) or isMutableMap(v) }:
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

#. List.toString: the list as it is written in code
#. > [1, "a"].toString == "[1, \"a\"]"
#. Set.toString: the set as it is written in code, like `[|1, 2|]`
#. Map.toString: the map as it is written in code, like `[a=1, 2="b"]`
_collection_toString = -> _value_text(this, [])
_install_method(List, "toString", _collection_toString)
_install_method(MutableList, "toString", _collection_toString)
_install_method(Set, "toString", _collection_toString)
_install_method(MutableSet, "toString", _collection_toString)
_install_method(Map, "toString", _collection_toString)
_install_method(MutableMap, "toString", _collection_toString)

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

#. String(*values): `String(...)` makes one string of the values
#. [values] strings, bytes (read as utf8), numbers (unicode code points), or lists of those
#. > String(Bytes(104, 105)) == "hi" and String(65, "b") == "Ab"
_install_constructor(String, (String = (->
    if args.size == 0: return ""
    if args.size == 1: return _str(args[1])
    arr = List.mutable
    args.each: a -> arr.add(_str(a))
    arr.join
)))

# TODO should have special boot places for string, list and such
#. String.times(n): a string that repeats this one `n` times
#. > "ab".times(3) == "ababab"
_install_method(String, "times", (times = (n ->
    arr = List.mutable
    n.times: arr.add(this)
    arr.join("")
)))
#. String.isEmpty: true for the string `""`; note that `""` itself counts as true in an `if`
_install_method(String, "isEmpty", (isEmpty = -> this.size == 0))
#. String.each(fn): call function or block `fn(character, index)` for each character
#. String.map(fn): a list of the results of function or block `fn(character, index)` for each character
#. String.reverse: a string with the characters in the opposite order
#. String.random: one of the characters, picked at random
_install_method(String, "each", _each)
_install_method(String, "map", _map)
_install_method(String, "random", _get_random)


_install_method(String, "split", _split)
# replace every match of a Regex; an empty match, like that of `x*` where there is no x, inserts `to`
_replace_regex = text, regex, to ->
    size = text.size
    parts = List.mutable
    var $copied = 0 # up to where text is in parts
    var $at = 1
    while $at <= size + 1:
        first, last = regex.find(text, $at)
        if not first: break
        if first > $copied + 1: parts.add(text[$copied + 1:first - 1])
        parts.add(to)
        $copied = last
        $at = max(first, last) + 1
    if $copied < size: parts.add(text[$copied + 1:])
    parts.join

#. String.replace(from, to): a new string with every `from` replaced by the string `to`
#. [from] a string or `Regex`
#. > "a-b-c".replace("-", "+") == "a+b+c"
#. > "a1b22".replace(Regex("[0-9]+"), "#") == "a#b#"
_install_method(String, "replace", (replace = (from, to ->
    if isRegex(from): return _replace_regex(this, from, to)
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

#. Set.sort(fn): a list of the elements in order, from small to large, see `List.sort`
_set_sort = fn -> qsort(this.toList, args.block or fn or isSmaller)
#. MutableSet.sortInPlace(fn): put the elements in order, see `List.sort`; returns the set
_mutableset_sort = fn ->
    sorted = qsort(this.toList, args.block or fn or isSmaller)
    if sorted == this.toList: return this
    this.clear.addAll(sorted)
#. Set.first: the element that was added first, or undefined if the set is empty
_first = -> this.get(1)
#. Set.last: the element that was added last, or undefined if the set is empty
_last = -> this.get(-1)

#. List.addAll(*others): a new list with all elements of lists or sets added at the end
_list_addAll = ->
    res = this.mutable
    args.each: ls -> res.addAll(ls)
    res.toList
#. Set.addAll(*others): a new set with all elements of lists or sets added
_set_addAll = ->
    res = this.mutable
    args.each: ls -> res.addAll(ls)
    res.toSet


#. List.isEmpty: true if there are no elements; note that an empty list itself counts as true in an `if`
_isEmpty = -> this.size == 0

#. List.indexOf(element): the index of the first element that equals `element`, or null if there is none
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

#. List.any(fn): true if function or block `fn(element, index)` gives true for at least one element
#. without `fn`, true if at least one element is not null or false
#. > [1, 2, 3].any(x -> x > 2)
_any = fn(=null) ->
    block = _blockOr(args.block, fn)
    size = this.size
    var $at = 0
    while $at < size:
        $at += 1
        if _passes(block, fn, this[$at], $at): return true
    false

#. List.all(fn): true if function or block `fn(element, index)` gives true for every element, or there are none
#. without `fn`, true if no element is null or false
#. > [1, 2, 3].all(x -> x > 0)
_all = fn(=null) ->
    block = _blockOr(args.block, fn)
    size = this.size
    var $at = 0
    while $at < size:
        $at += 1
        if not _passes(block, fn, this[$at], $at): return false
    true

#. List.count(fn): for how many elements function or block `fn(element, index)` gives true
#. without `fn`, how many elements are not null or false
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

#. Set.subsetOf(other): true if every element is also in `other`, a set or list
#. > [|1, 2|].subsetOf([|1, 2, 3|])
_subsetOf = other ->
    set = _asSet(other)
    this.all(e -> set.has(e))

#. Set.disjoint(other): true if no element is also in `other`, a set or list
#. > [|1, 2|].disjoint([|3|])
_disjoint = other ->
    set = _asSet(other)
    not this.any(e -> set.has(e))

# if the entry k, v (at position at) of a map passes the predicate of any, all, count and find:
# block(k, v, at), or v itself when there is no block
_map_passes = block, k, v, at ->
    { block }: block(k, v, at)
    {       }: v

#. Map.any(fn): true if function or block `fn(key, value, index)` gives true for at least one key
#. without `fn`, true if at least one value is not null or false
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

#. Map.all(fn): true if function or block `fn(key, value, index)` gives true for every key, or there are none
#. without `fn`, true if no value is null or false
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

#. Map.count(fn): for how many keys function or block `fn(key, value, index)` gives true
#. without `fn`, how many values are not null or false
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

#. Map.find(value): the first key with this value, and the value as a second result, or null
#. [value] what to look for, or a function or block `fn(key, value, index)` that gives true for it
#. > [a=1, b=2].find(2) == "b"
#. > key, value = [a=1, b=2].find(k, v -> v > 1); key == "b" and value == 2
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

#. Map.reduce(fn, initial): combine all entries into one value, by calling `fn(result, key, value)` for each
#. [fn] a function or block; what it returns is the `result` for the next call, and at the end the result of `reduce`
#. [initial] the first `result`, given by name or before a block; default the first value
#. > ([a=1, b=2].reduce(0): result, k, v -> result + v) == 3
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

#. Map.first: the key that was added first and its value, as two results; undefined if the map is empty
#. > key, value = [a=1, b=2].first; key == "a" and value == 1
_map_first = ->
    k = this.keys.first
    if isUndefined(k): return k
    return k, this[k]

#. Map.last: the key that was added last and its value, as two results; undefined if the map is empty
_map_last = ->
    k = this.keys.last
    if isUndefined(k): return k
    return k, this[k]

#. Map.min(default=undefined): the key with the smallest value, and that value, as two results
#. [default] what to give when the map is empty
#. > key, value = [a=3, b=1, c=2].min; key == "b" and value == 1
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

#. Map.max(default=undefined): the key with the largest value, and that value, as two results
#. [default] what to give when the map is empty
#. > key, value = [a=1, b=3, c=2].max; key == "b" and value == 3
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

#. Map.sort(fn): a new map in the order of the values, from small to large
#. [fn] a function or block `fn(a, b)` that gives true if `a` must come before `b`; both are [key, value] lists
#. > [a=3, b=1, c=2].sort == [b=1, c=2, a=3]
#. > [b=1, a=2].sort(x, y -> x[1] < y[1]) == [a=2, b=1]
_map_sort = fn -> _map_from_pairs(qsort(this.toList, args.block or fn or _entrySmaller))

#. Map.toList: a list of [key, value] lists
#. > [a=1, b=2].toList == [["a", 1], ["b", 2]]
_map_toList = -> this.map(k, v -> [k, v])

_install_method(Set, "random", _get_random)
_install_method(Set, "each", _each)
_install_method(Set, "map", _map)
_install_method(Set, "reduce", _reduce)
_install_method(Set, "filter", _filter)
_install_method(Set, "sort", _set_sort)
_install_method(Set, "find", _set_find)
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

#. List.fill(n, value): a new list of `n` elements, all the same value
#. [value] or a function or block `fn(index)` that makes each element, with `index` from 1
#. a mutable value throws, as all elements would share it; make a new one for each with a block
#. > List.fill(3, 0) == [0, 0, 0]
#. > List.fill(3, (i -> i * i)) == [1, 4, 9]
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

#. Task.waitAll(*tasks): wait for all tasks to end; returns a list of their results, in the order given
#. [tasks] tasks, or one list of tasks; if one threw an error, that is thrown here
#. > Task.waitAll(!(1 + 1), !(2 + 2)) == [2, 4]
_task_waitAll = ->
    one = args.size == 1 and args[1]
    tasks = { isList(one) or isMutableList(one) or isSet(one) or isMutableSet(one) }: one
            {                                                                     }: args
    values = List.mutable
    tasks.each: t -> values.add(t.value)
    values.toList
_install(Task, "waitAll", _task_waitAll)

#. Map.each(fn): call function or block `fn(key, value, index)` for each key, in order
#. > [a=1, b=2].each: k, v -> print k, v
_install_method(Map, "each", (each = (fn ->
    block = args.block or fn
    if not block: throw "each expects a block or fn"
    this.keys.each: k, n -> block(k, this[k], n)
)))
#. Map.map(fn): a list of the results of function or block `fn(key, value, index)` for each key
#. > [a=1, b=2].map(k, v -> "$k$v") == ["a1", "b2"]
_install_method(Map, "map", (map = (fn ->
    block = args.block or fn
    if not block: throw "map expects a block or fn"
    this.keys.map: k, n -> block(k, this[k], n)
)))
#. Object.each(object, fn): call function or block `fn(name, value, index)` for each field
_object_each = (m, fn ->
    block = args.block or fn
    if not block: throw "each expects a block or fn"
    keys = Object.keys(m)
    keys.each: k, n -> block(k, Object.get(m, k), n)
)
#. Object.map(object, fn): a list of the results of function or block `fn(name, value, index)` for each field
_object_map = (m, fn ->
    block = args.block or fn
    if not block: throw "map expects a block or fn"
    keys = Object.keys(m)
    keys.map: k, n -> block(k, Object.get(m, k), n)
)
#. Object.filter(object, fn): a new object of only the fields for which function or block `fn(name, value)` gives true
_object_filter = (m, fn ->
    block = args.block or fn
    if not block: throw "filter expects a block or fn"
    Map.mutable(m).filterInPlace(block).toObject
)
#. Map.filter(fn): a new map of only the keys for which function or block `fn(key, value, index)` gives true
#. > [a=1, b=2].filter(k, v -> v > 1) == [b=2]
_map_filter = (fn ->
    block = args.block or fn
    if not block: throw "filter expects a block or fn"
    pairs = List.mutable
    this.each(k, v, n -> if block(k, v, n): pairs.add([k, v]))
    _map_from_pairs(pairs)
)
#. Map.setAll(*maps): a new map with the entries of others added, replacing those with the same key
#. [maps] maps, objects or [key, value] lists
#. > [a=1, b=2].setAll([b=3, c=4]) == [a=1, b=3, c=4]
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
#. Map.isEmpty: true if there are no keys; note that an empty map itself counts as true in an `if`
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

_hashmap_map = (fn ->
    block = args.block or fn
    if not block: throw "map expects a block or fn"
    res = List.mutable
    this.each(k, v, n -> res.add(block(k, v, n)))
    res.toList
)

#. MutableMap.filterInPlace(fn): keep only the keys for which `fn` gives true, see `Map.filter`; returns the map
#. > m = Map.mutable(a=1, b=2); m.filterInPlace(k, v -> v > 1); m.toMap == [b=2]
_hashmap_filter = (fn ->
    block = args.block or fn
    if not block: throw "filter expects a block or fn"
    drop = List.mutable
    this.each(k, v, n -> if not block(k, v, n): drop.add(k))
    drop.each(k -> this.del(k))
    this
)

_install_method(MutableMap, "map", _hashmap_map)
_install_method(MutableMap, "filter", _map_filter)
_install_method(MutableMap, "filterInPlace", _hashmap_filter)
_install_method(MutableMap, "any", _map_any)
_install_method(MutableMap, "all", _map_all)
_install_method(MutableMap, "count", _map_count)
_install_method(MutableMap, "isEmpty", _isEmpty)
_install_method(MutableMap, "find", _map_find)
_install_method(MutableMap, "reduce", _map_reduce)
_install_method(MutableMap, "min", _map_min)
_install_method(MutableMap, "max", _map_max)
_install_method(MutableMap, "sort", _map_sort)
_install_method(MutableMap, "toList", _map_toList)

# TODO perhaps these methods must lock the array?
_install_method(MutableList, "addAll", _addAll)
_install_method(MutableList, "random", _get_random)
_install_method(MutableList, "each", _each)
_install_method(MutableList, "map", _map)
_install_method(MutableList, "find", _find)
_install_method(MutableList, "filter", _filter)
_install_method(MutableList, "filterInPlace", _mutablelist_filter)
_install_method(MutableList, "reduce", _reduce)
_install_method(MutableList, "min", _min)
_install_method(MutableList, "max", _max)
_install_method(MutableList, "sum", _sum)
_install_method(MutableList, "mean", _mean)
_install_method(MutableList, "median", _median)
_install_method(MutableList, "sort", _mutablelist_sort)
_install_method(MutableList, "sortInPlace", _mutablelist_sortInPlace)
_install_method(MutableList, "randomize", _randomize)
#. MutableList.randomizeInPlace: put the elements in random order (shuffle them); returns the list
_install_method(MutableList, "randomizeInPlace", (-> randomize(this)))
_install_method(MutableList, "flatten", _flatten)
_install_method(MutableList, "join", _join)
_install_method(MutableList, "any", _any)
_install_method(MutableList, "all", _all)
_install_method(MutableList, "count", _count)
_install_method(MutableList, "isEmpty", _isEmpty)
_install_method(MutableList, "indexOf", _indexOf)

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
_install_method(MutableSet, "find", _set_find)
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

#. Error(message, **fields): an error to throw; it remembers where it was made: `Error("no such file").throw`
#. [fields] more values to keep in it, `Error("bad line", line=3)` has a `line`
#. > try(Error("oops").throw, "caught") == "caught"
#. Error.throw: throw the error, to the nearest `catch`
#. Error.msg: the message
#. Error.stack: the function calls it was made in, as a `StackTrace`
#. ArgumentError(message, **fields): an `Error` for a wrong argument
#. UndefinedError(message, **fields): the `Error` thrown when a value is used that is not there; see `isUndefined`
#. [fields] `origin` is a `StackTrace` of where that value was missing
#
#. DeadlockError: the `Error` thrown when tasks wait for each other, so none can go on; `cycle` lists them
_errorConstructor = msg(=null) ->
    stack = Task.stacktrace(1)
    # an Error has the methods of Error as its class, the others are of the class itself, for isa
    class = { _same(this, Error) }: this.class
            {                    }: this
    args.namesmap.set("stack", stack).set("msg", msg).set("class", class).toObject

_install(Error, "call", _errorConstructor)
_install(ArgumentError, "call", _errorConstructor)
_install(UndefinedError, "call", _errorConstructor)
# the lines of a StackTrace, as Error.toString shows them
_stackText = stack ->
    ls = List.mutable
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
    class = Error # so it isa Error
    throw = -> throw this
    toString = ->
        ls = List.mutable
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

#. isa: `value isa class` is true if the value is an object of this class, or of one that extends it
#. > 1 isa Number and "a" isa String and not "a" isa Number
isa = o, class ->
    if isUserClass(class): return _isa(class, o)
    # these have no class to compare
    { _same(class, Number)  }: return isNumber(o)
    { _same(class, Int)     }: return isInt(o)
    { _same(class, Num)     }: return isBignum(o)
    { _same(class, Decimal) }: return isDecimal(o)
    { _same(class, Float)   }: return isFloat(o)
    { _same(class, Object)  }: return isObject(o)
    if _same(class, _kindClasses[_type_name(o)]): return true
    # an object made by hotel code has its class in a field, which may have one itself; get does not
    # call it, `.class` would (a class has a call)
    if not isObject(o): return _same(class, type(o))
    var $cls = Object.get(o, "class")
    methods = { _same(class, Error) }: Object.get(Error, "class") # what Error("..") has as its class
    while $cls:
        if _same($cls, class) or _same($cls, methods): return true
        if not isObject($cls): return false
        $cls = Object.get($cls, "super") or Object.get($cls, "class")
    return false
# the kinds of value whose global is an object with a `new`
_kindClasses = [Buffer=Buffer, Task=Task, Regex=Regex, Queue=Queue, MsgQueue=MsgQueue, Var=Var]

assert [1,[2,[]],"hello",[]].flatten == [1,2,"hello"]

#. dirname(path): the directory part of a path
#. > dirname("/tmp/a.txt") == "/tmp"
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

#. filename(path): the last part of a path, the name of the file
#. > filename("/tmp/a.txt") == "a.txt"
filename = file ->
    at = file.find("/", backward=true)
    if not at: return file
    return file[at + 1:]

assert filename("hello.html") == "hello.html"
assert filename("/hello.html") == "hello.html"
assert filename("./hello.html") == "hello.html"
assert filename("../foo/test/hello.html") == "hello.html"

#. sleep(seconds): pause this task while others go on
#. > sleep(0.5)
sleep = s -> io.wait(s)
#. wait(seconds): the same as `sleep`
wait  = s -> io.wait(s)

#. test(name, block): run a block as a test: if it throws an error, print that the test failed, and go on
#. > test "adding": assert 1 + 1 == 2
test = ->
    catch: e -> print "TEST FAILED:", args.slice.join(" "); print toString(e)
    args.block.call

#. object Mock: a fake object for tests, which remembers what was called on it
#. > m = Mock.new; m.observer.save; m.expect("save")
Mock = {
#. Mock.new: a new fake
    new = ->
        seen = List.mutable
        observer = { # must be here, Mock.new.observer will invoke .call
            call = -> seen.add("call"); null
            _get = -> seen.add(args.msg); null
            _set = msg, value -> seen.add(msg); value
        }
        {
#. Mock.observer: the object to give to the code you test
            observer = -> observer
#. Mock.expect(name): throw an error if the method `name` was not called on `observer`; the name is "call" when `observer` itself was called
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
_module_paths = List.mutable

# default module path: TL_MODULE_PATH if set; else a tl in a source checkout (with modules/
# next to it, like ./tl in the repo) uses that checkout's modules; else the installed modules
_default_module_path = ->
    dir = system.exe and dirname(system.exe)
    if dir and _Path_stat("$dir/modules/init.tl").ino != 0: return "$dir/modules"
    return "$(system.prefix)/lib/tl"
(_io_getenv("TL_MODULE_PATH") or _default_module_path()).split(":").each(p -> _module_paths.add(p))

# TODO should be keyed on start env?
_modules = Map.mutable

# resolve the first file from a certain module path
#. fileFromModulePath(name): the path of a file in the directories hotel loads modules from, or null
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
    assert _env["MutableList"]
    bcode = _vm_get_compiler()
    # TODO somehow this name leaks into the global env below ... that must not be!
    _mod = _Module_new(bcode, "<compiler>")
    links = _module_links(_mod)
    linked = links.map(name -> _env[name])
    compiler = _module_run(_module_link(_mod, linked))
)

# what this file exports, as the last line of any other module does; in the middle, as the rest of the
# file runs code that needs it. All other names here are only for this file. The second line is for
# completion and the live editor
_exports = {{ Number, try, min, max, toString, isa, sleep, wait, test, dirname, filename, Mock,
    compiler, fileFromModulePath, _module_paths }}

# the global names of all scripts and modules: the natives of the VM and the exports
_env = _globals()
Object.each(_exports): name, value -> _env[name] = value
_env["_env"] = _env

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

# Graphics.toHTML: the drawing as a web page, in a string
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

# Graphics.writeHTML(file): write the drawing as a web page to a file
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

#. String.eval(env, frame=false): run the string as code, and return its result
#. [env] the `Env` to run it in, default a new one
#. [frame] true to return it as a `Frame`, to run later
#. > "1 + 1".eval == 2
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
    ls = List.mutable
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
    ls = List.mutable
    sources = Map.mutable
    lineOf = file, line ->
        if not sources.has(file):
            sources[file] = try(_stringFromFile(file).split("\n", trim=false, keepempty=true), [])
        (sources[file][line] or "").trim
    frames = List.mutable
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
