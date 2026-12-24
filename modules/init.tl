# init.tl
# 1. initialize into full std lib (some of it is native, in src/natives/)
# 2. run the requests file(s) or start a repl
# 3. drop into the io runloop, exiting when no tasks are left

catch: e ->
    print "init exception: $(e.toString)"
    _set_exitcode(1)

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

#. MutableList.filterInPlace(fn): keep only the elements for which `fn` gives true, see `List.filter`; returns the list
#. > xs = List.mutable(1, 2, 3); xs.filterInPlace(x -> x > 1); xs.toList == [2, 3]
_mutablelist_filter = predicate ->
    kept = this.filter(args.block or predicate or null)
    if kept.size == this.size: return this
    this.clear
    this.addAll(kept)

#. MutableSet.filterInPlace(fn): keep only the elements for which `fn` gives true, see `Set.filter`; returns the set
_mutableset_filter = predicate ->
    kept = this.filter(args.block or predicate or null)
    if kept.size == this.size: return this
    this.intersectInPlace(kept)

#. List.sum: all elements added together, strings joined; 0 for an empty list
#. > [1, 2, 3].sum == 6
_sum = ->
    if this.size == 0: return 0
    sum = _sum_plain(this)
    if sum != null: return sum
    first = this[1]
    # what to add the first to, so that it stays what it is: a String or Bytes joins with a 0
    var $sum = { isString(first)                      }: ""
               { isBytes(first) or isMutableBytes(first) }: Bytes()
               {                                      }: 0
    this.each: e -> $sum += e
    return $sum

# the default a function was given (mean and median of an empty collection), else undefined: there
# is no value possible
_defaultOf = as ->
    if as.size > 0: return as[1]
    undefined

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
    res = _flatten_plain(this)
    if res != null: return res
    arr = List.mutable
    _flatten2(this, arr)
    return arr.toList

# join when the native does not know the text of an element or of the separator
_join_any = sep ->
    if this.size == 0: return ""
    texts = List.mutable
    1.to(this.size): i -> texts.add(toString(this[i]))
    _join_text(texts, "$(sep or "")")

#. MutableList.addAll(*others): add all elements of lists or sets at the end; returns the list
#. > List.mutable(1).addAll([2, 3], [4]).toList == [1, 2, 3, 4]
_addAll = ->
    # all of them first: a list can be added to itself, and when one is no collection none is added
    all = List.mutable
    args.each: ls ->
        if isList(ls) or isMutableList(ls): all.cat(ls.toList)
        else: ls.each(e -> all.add(e))
    this.cat(all)

# split on a Regex, and what else the native does not do
_split_any = on ->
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
_install_global("_split_any", _split_any)

# Number.to for a decimal, or a list that is very long
_to_any = to, fn ->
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

_install_global("_to_any", _to_any)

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
# (only here: a function that is passed on sees the names defined before it)
_install_global("_join_any", _join_any)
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
#. String.random: one of the characters, picked at random
_install_method(String, "random", _get_random)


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

# replace of a Regex, or with something that is not a String
_replace_any = from, to ->
    if isRegex(from): return _replace_regex(this, from, to)
    if from.size == 0: return this
    if not this.find(from): return this
    return this.split(from).join(to)
_install_global("_replace_any", _replace_any)

_install_method(Args, "flatten", _flatten)

#. MutableSet.sortInPlace(fn): put the elements in order, see `List.sort`; returns the set
_mutableset_sort = fn ->
    sorted = this.sort(args.block or fn or null)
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

_install_method(Set, "random", _get_random)
_install_method(Set, "sum", _sum)
_install_method(Set, "mean", _mean)
_install_method(Set, "median", _median)
_install_method(Set, "first", _first)
_install_method(Set, "last", _last)
_install_method(Set, "addAll", _set_addAll)
_install_method(Set, "subsetOf", _subsetOf)
_install_method(Set, "disjoint", _disjoint)
_install_method(List, "addAll", _list_addAll)
_install_method(List, "random", _get_random)
_install_method(List, "sum", _sum)
_install_method(List, "mean", _mean)
_install_method(List, "median", _median)
_install_method(List, "randomize", _randomize)
_install_method(List, "flatten", _flatten)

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
    _fill(n, $block)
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
_install_method(Map, "setAll", _map_setAll)

_install(Object, "each", _object_each)
_install(Object, "map", _object_map)
_install(Object, "filter", _object_filter)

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

_install_method(MutableMap, "filterInPlace", _hashmap_filter)

# TODO perhaps these methods must lock the array?
_install_method(MutableList, "addAll", _addAll)
_install_method(MutableList, "random", _get_random)
_install_method(MutableList, "filterInPlace", _mutablelist_filter)
_install_method(MutableList, "sum", _sum)
_install_method(MutableList, "mean", _mean)
_install_method(MutableList, "median", _median)
_install_method(MutableList, "randomize", _randomize)
#. MutableList.randomizeInPlace: put the elements in random order (shuffle them); returns the list
_install_method(MutableList, "randomizeInPlace", (-> randomize(this)))
_install_method(MutableList, "flatten", _flatten)

# Bytes and MutableBytes: the bytes as numbers from 0 to 255
[Bytes, MutableBytes].each: cls ->
    _install_method(cls, "random", _get_random)

_install_method(MutableSet, "random", _get_random)
_install_method(MutableSet, "filterInPlace", _mutableset_filter)
_install_method(MutableSet, "sortInPlace", _mutableset_sort)
_install_method(MutableSet, "sum", _sum)
_install_method(MutableSet, "mean", _mean)
_install_method(MutableSet, "median", _median)
_install_method(MutableSet, "first", _first)
_install_method(MutableSet, "last", _last)
_install_method(MutableSet, "subsetOf", _subsetOf)
_install_method(MutableSet, "disjoint", _disjoint)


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
    assert sp.size == 2 and sp[1] == "hello" and sp[2] == "world"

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
_exports = {{ Number, try, min, max, toString, isa, test, dirname, filename, Mock,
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
            {       }: hints.inWords(at[1])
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
    if not io.Path(file).exists:
        if file.startsWith("-"): throw "unknown option $file, see tl --help"
        throw "cannot find $file"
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
