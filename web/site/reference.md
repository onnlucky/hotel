---
title: hotel — reference
heading: hotel reference
---

Values don't change unless you make them mutable, indentation makes blocks, and counting starts
at 1.

## The basics

```
x = 42                      # a name, bound once
var n = 0                   # a variable
n += 1

name = "world"
print "hello $name"         # hello world
```

### if and else

```
if n > 10: print "many"
else if n > 1: print "some"
else: print "one"

if done:
    save()
    print "saved"
```

Only `false`, `null` and `undefined` are false. `0`, `""` and `[]` are true; test those with
`== 0` or `.isEmpty`.

### Guards

A table of conditions: the first true one gives the value, `{ }` is everything else.

```
say = { n % 15 == 0 }: "FizzBuzz"
      { n % 3 == 0  }: "Fizz"
      { n % 5 == 0  }: "Buzz"
      {             }: n
```

### Functions

```
add = a, b -> a + b
add(1, 2)                   # 3

greet = name, greeting(="hello") ->
    "$greeting $name"       # the last line is the result
```

### Classes

```
class Point(x, y):
    len = -> sqrt(x * x + y * y)

p = Point(3, 4)
p.len                       # 5
p == Point(3, 4)            # true

mutable class Counter(var count(=0)):
    inc = -> count += 1

c = Counter()
c.inc
c.count                     # 1
```

A `class` is a value: it never changes and compares by its fields. A `mutable class` has an
identity and `var` fields.

## Values

```
42   1_000_000   0xff   0b101         # whole numbers, any size
3.14   0.10                           # exact decimals: 0.1 + 0.2 == 0.3
1.5f   Float(x)                       # floats, only when you ask

"hello $name, $(n + 1)"               # $ fills in a name or an expression
'no $ here'
"""
    several lines,
    indented like the closing quotes
    """

true   false   null   undefined

[1, 2, 3]                             # List
[|1, 2, 3|]                           # Set
[a=1, b=2]                            # Map
{x=1, y=2}                            # object
```

- Indexes start at 1: `xs[1]` is the first, `xs[-1]` the last.
- Slices include both ends: `"hello"[2:4] == "ell"`, `xs[2:]`, `xs[:-2]`.
- A character is a String of one: `"abc"[1] == "a"`.

### Mutable values

Lists, sets, maps and objects never change; `add`, `set` and friends give a new one. For one
that changes, ask for it:

```
xs = List.mutable(1, 2)               # or [1, 2].mutable
xs.add(3)
counts = Map.mutable(default=0)
counts["a"] += 1
seen = Set.mutable()
```

- Values compare by what they hold (`[1, 2] == [1, 2]`), mutables by identity.
- `filter`, `map`, `sort` and the like never change a mutable; they return a new value.
  `sortInPlace`, `filterInPlace`, `reverseInPlace` do.
- `.toList`, `.toSet`, `.toMap` give an unchanging copy back.

### null and undefined

`null` is "nothing here yet": a `var` with no value, a guard with no match. `undefined` is
"nothing can be here": past the end of a list, a missing map key, an argument not given.

```
m = [a=1]
m["b"]                                # undefined
m["b"] or 0                           # 0
m.get("b", 0)                         # 0
m.has("b")                            # false
```

Doing math with either throws. Passing `undefined` on (to a function, into a list) throws too,
and the error says where it came from.

## Operators

| | |
| --- | --- |
| `+ - * / // % **` | `7 / 2 == 3.5`, `7 // 2 == 3`, `-1 % 5 == 4`; `/.` divides as floats |
| `== != < <= > >=` | `<` throws for things that don't compare, like `1 < "a"`; they chain: `1 < x <= 10` |
| `and or not xor` | `and` and `or` give one of their sides: `m[k] or 0` |
| `+` on strings | joins, turning the other side into text: `"n=" + 3 == "n=3"` |
| `\| & -` on sets | union, intersection, difference |
| `<< >> >>> & \| ^ ~` | bits |
| `isa`, `?` | `p isa Point`; `o?name` is null when o has no name |

`q, r = 7 // 2` also gives the remainder.

## Loops

```
xs.each: x -> print x
xs.each: x, i -> print "$i: $x"
1.to(5): i -> print i
10.times: print "hi"

while n < 10:
    n += 1

var line = null
while (line = input.readLine):          # in ( ) a var can be set in a condition
    print line

loop:
    line = input.readLine
    if not line: break
    if line.startsWith("#"): continue
    handle(line)
```

`1.to(5)` without a block is the list `[1, 2, 3, 4, 5]`.

## Taking values apart

```
a, b = 1, 2
a, b = b, a                           # the right side is evaluated first: a swap
xs[1], xs[2] = xs[2], xs[1]           # of a mutable list
q, r = 7 // 2                         # what a function returns with `return 3, 1`

[x, y] = [1, 2]                       # a list of two
[first, ..rest] = xs                  # one or more, `rest` a list; `..` alone skips them
{{name, age}} = person                # fields; {name=n} gives one another name
["host"=h] = config                   # keys of a map
pairs.each: [k, v] -> print k, v      # also as a parameter
{{name, age(=0)}} = person            # a default for what may be missing
[x, y, z(=0)] = point                 # two or three elements

a, b = ..xs                           # the elements as values; too few leaves b undefined
[0, ..xs, 9]                          # in a list or set
[=, ..defaults, ..options]            # a map: the last one wins; {..p, x=5} for an object
```

A pattern throws when the value does not fit: `[x, y]` takes a list of exactly two, a field or key
has to be there, unless it has a default. A null is there: it takes no default. `_` is a name for what you don't need.

## Functions and blocks

```
f(1, 2)
f 1, 2                                # the same, for a statement
f(y=2, 1)                             # by name
xs.size                               # no () needed without arguments

sq = (x -> x * x)                     # in an expression, wrap it in ()
```

- A parameter without a default is required: leaving it out gives `undefined`. Write
  `x(=null)` to make it optional.
- `f = a, ..rest ->` takes any number of arguments: `rest` is the list of those after `a`.
- `f(..xs)` passes each element of a list; a map or object passes its values by name.
- `args` holds what a function got: `args["name"]` a named one, and `g(..args)` passes all of it on.
- `&x` takes an argument unevaluated; call `x()` to get it.
- `goto f(x)` calls without growing the stack.

A `:` at the end of a call passes the indented code after it as a block:

```
ys = xs.map: x -> x * 2

withTitle = title ->
    print "== $title"
    args.block

withTitle "report":
    print "all good"
```

`args.block` calls the block, with values as `args.block(1, 2)`, and throws if there is none.
`args["block"]` gives the block itself, `args.has("block")` tells if there is one.

- The block goes to the outermost call: `print xs.map: ...` gives it to `print`. Write
  `print(xs.map: x -> x * 2)`.
- `return` in a block returns from the function around it.

```
firstEven = xs ->
    xs.each: x -> if x % 2 == 0: return x
    null
```

## Classes

```
class Rule(local line):               # local: an argument, not a field
    local parts = line.split(": ")
    name = parts[1]                   # assigned at the top: a field
    rest = parts[2]
    describe = -> "$name: $rest"      # a function: a method
    static parse = text -> Rule(text)

class Point3(local x, local y, z):
    extend Point(x, y)                # runs Point's constructor here
    len = -> sqrt(super.len ** 2 + z ** 2)
```

- Inside a class, `x` is `this.x`.
- A field is set once. Only `var` fields of a `mutable class` change later.
- `{x=1, y=2}` is an object without a class; `{{ x, y }}` is `{x=x, y=y}`.

## Errors

```
throw "out of range"

catch: e -> print "failed: $e"        # for the rest of this function
risky()

v = try(risky(), "fallback")
assert x > 0, "x must be positive"    # an error shows both sides too: -1 > 0
```

## Tasks and concurrency

`!` runs a call in a task of its own. `.value` waits for its result.

```
t = !slowSum(1_000_000)
other()                               # runs meanwhile
t.value

results = Task.waitAll(!fetch(a), !fetch(b))
```

An error in a task is thrown where its `value` is asked for. When nobody can ask any more, as for
`!save(x)` on a line of its own, it is printed, and the program exits with status 1.

A mutable value takes one call at a time, like an actor: a call runs to its end, even when it
waits, before another task's call starts. Many tasks can share one counter safely:

```
c = Counter()
Task.waitAll(List.fill(100): !c.inc)
c.count                               # 100
```

Tasks that wait for each other in a circle get a `DeadlockError` that names the circle.

Limit a task to run untrusted or runaway code:

```
t = Task.new(100_000, depth=1000, time=0.5)
t.run: loop: 1 + 1
t.value                               # throws "Out of quota"
```

| | |
| --- | --- |
| `Task.sleep(s)`, `Task.yield` | wait, or let others run |
| `t.abort`, `t.isDone` | stop a task, see if it ended |
| `t.add(v)`, `Task.current.get` | send to a task, take the next message |

See it run in the [actors demo](./?demo=actors).

## Library

### Lists

| | |
| --- | --- |
| `size first last isEmpty` | |
| `get(i, default)` | an index that may not be there |
| `each map filter reduce` | blocks get `(x, i)`; `xs.reduce(0): sum, x -> sum + x` |
| `any all count find indexOf` | `find` gives `i, x` |
| `sum min max mean median` | |
| `sort reverse randomize random` | `sort((a, b -> a > b))` for your own order |
| `slice flatten join` | |
| `List.fill(3, 0)` | `List.fill(3): i -> i * i` |
| mutable: `add insert remove pop clear` | change the list |

### Sets

`has union intersect difference subsetOf`, the list methods, and `add del` (new set, or in place
for a mutable one).

### Maps

| | |
| --- | --- |
| `keys values has get set del` | |
| `each map filter find min max sort` | blocks get `(key, value)`; `k, v = m.max` |
| `Map.mutable(default=0)` | missing keys read as 0 |
| `Map.mutable: List.mutable` | missing keys get a new value: `groups[k].add(x)` |

A `Map` keeps the order keys were added.

### Strings

`size split trim upper lower replace find startsWith endsWith reverse times each map`

```
"a, b".split(", ")                    # ["a", "b"]
"ab".times(3)                         # "ababab"
"a".code                              # 97, and 97.toChar is "a"
"1 + 2".eval                          # 3
```

`Regex` is POSIX: `[0-9]`, not `\d`.

```
m = Regex("([a-z]+)=([0-9]+)").match("x=42")
m[1]                                  # "x"
m[2]                                  # "42"
```

### Numbers

Numbers stay exact: `1 / 3 == 0.333333`, at 6 digits unless you ask for more with
`Decimal.precision(10): ...`. A float anywhere makes the result a float.

`abs round floor ceil sqrt sin cos gcd lcm min max random`, `round(2)` for 2 digits,
`Number("42")` (null when it isn't one).

### Bytes

`Bytes(0x48, "i")` holds bytes, `"€".bytes` gives a string's utf8, `String(b)` reads them back.
`Buffer.new` is a stream: `write` at the end, `read` from the front.

### Everything else

| | |
| --- | --- |
| `print(a, b, sep=", ")` | |
| `toString(x)`, `repr(x)` | |
| `isNumber isString isList isMap isSet isFunction isDefined isUndefined ...` | |
| `time()`, `localtime()` | |
| `Canvas.new(w, h)` | the browser's canvas API, also outside a browser; `c.getImageData(0, 0, w, h).writePNG(file)` saves it |
| `Image.new(w, h)`, `img.set(x, y, color)`, `img.writePNG(file)` | |

### Modules

Use a module by its name; it loads the first time. A module file gives its last line, usually
`{{ parse, toString }}`.

| | |
| --- | --- |
| `io` | `io.File(path).readString`, `write`, `Dir`, `Path`, `run`, `shell`, `getenv` |
| `json` | `parse`, `toString` |
| `http` | `get`, `post`, `Server`, `WebSocket` |
| `html` | `parse`, `escape` |
| `markdown` | `toHTML` |
| `crypto` | `sha256(x).toHex`, `hmac`, `randomBytes(n)` |
| `log` | `info`, `error` |

## Examples

- [Fibonacci spiral](example-fibonacci.html)
- [Dining philosophers](example-philosophers.html)
