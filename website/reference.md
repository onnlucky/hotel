---
title: hotel — reference
heading: hotel reference
---

## Examples

- [Fibonacci Spiral](example-fibonacci.html) — recursive functions, graphics
- [Dining philosophers](example-philosophers.html) — tasks, actor-style mutable objects, deadlock detection

## Basics

```
# line comment     (# inline comment #)     ### multi-line comment ###

x = 42                 # immutable binding
var n = 0              # mutable variable (closures can change it)
n += 1                 # op-assign: += -= *= /= //= %= **= <<= >>= &= |= ^=
m[k] += 1              # also on mutable indexes and var fields (o.n += 1)
f(n += 1)              # op-assign returns the new value

a, b = f()             # multiple return values: `return 1, 2`
x, var y = f()         # mix immutable and mutable bindings
```

- Indentation defines blocks; `;` separates statements on one line.
- A line starting with an operator continues the line above only when indented deeper than its block.
- `$` is a normal identifier character (often used as a prefix for mutable variables, like `var $total = 0`).

## Values

```
42   1_000_000   0xff   0b101   -1        # exact Int (arbitrary precision)
3.14   0.10   1.0                         # exact Decimal (0.1 + 0.2 == 0.3)
1.5f   1f   Float(x)                      # binary Float (double)

"hello $name $(x + 1)"                    # interpolated String (`$$` for literal `$`)
'no $interpolation'                       # literal `$`, same backslash escapes
t = """                                   # multiline String (''' without $)
    line one $name                        # stripped to closing quotes' indent
      line two
    """

true   false   null   undefined

[1, 2, 3]                                 # List (immutable)
[|1, 2, 3|]         [||]                  # Set (immutable, insertion order)
[a=1, 2="b", "x y"=3]   [=]               # Map (immutable, insertion order)
{x=1, y=2}          {{ x, y }}            # Object (immutable value object; shorthand for {x=x, y=y})
Bytes(0x48, "i", [1, 2])                  # Bytes (immutable, 0..255)

List.mutable(1, 2)     [1, 2].mutable     # MutableList
Set.mutable(1, 2)      [|1, 2|].mutable   # MutableSet
Map.mutable(default=0) [a=1].mutable      # MutableMap
Bytes.mutable(1, 2)    b.mutable          # MutableBytes
Buffer.new             Regex("[0-9]+")    # byte stream; POSIX ERE regex
```

- **1-based indexing**: `xs[1]` is the first element, `xs[-1]` is the last.
- **Inclusive slices**: `"hello"[2:4] == "ell"`, `xs[2:]`, `xs[:-2]`.
- **Truthiness**: only `false`, `null`, and `undefined` are falsy. Empty lists, sets, maps, strings, and `0` are truthy — use `.isEmpty` or `== 0`.
- `null` means "no value now" (`var x`, uninitialized slots, unmatched guards). It compares with `==` and concatenates with strings, but arithmetic and `<` throw.
- `undefined` means "no value possible" (out-of-range index, missing map key, missing argument, `[].max`). Operators pass it through (`m[k] + 1` is `undefined`), `or` falls back (`m[k] or 0`), and conditions treat it as false. Passing it to a function, calling a method on it, ordering with `<`, or storing it in a collection throws `UndefinedError` with the stack where it came from. Test with `isUndefined(x)`, `isDefined(x)`, `m.has(k)`, or `m.get(k, fallback)`.

## Value vs identity

Immutable values are compared and hashed by **value**. Mutable values are compared and hashed by **identity**.

| Kind | Compared by | Examples |
| --- | --- | --- |
| Immutable | Value | Numbers (`1 == 1.0`), `String`, `Bytes`, `List`, `Set`, `Map`, `{x=1}`, `class`. |
| Mutable | Identity | `MutableList`, `MutableSet`, `MutableMap`, `MutableBytes`, `Buffer`, `mutable class`. |

```
[1, 2] == [1, 2]                          # true  (value)
[a=1, b=2] == [b=2, a=1]                  # true  (value)
Point(3, 4) == Point(3, 4)                # true  (value class)

a = List.mutable(1, 2)
b = List.mutable(1, 2)
a == b                                    # false (different objects)
a == a                                    # true  (same object)
```

- `Set` membership and `Map` / `MutableMap` keys follow `==`: immutable keys match by value (`[1, 2]` finds `[1, 2]`), mutable keys match only the exact same instance.
- An immutable `List` containing mutable elements still compares by value, comparing each element with `==`.
- A `mutable class` cannot `extend` a value `class`, and a plain `class` cannot `extend` a `mutable class`.
- **Shared methods on mutables never mutate in place**: `filter`, `sort`, `reverse`, `randomize`, `slice`, `map`, `flatten`, `union`, `intersect`, and `difference` leave the receiver unchanged and return an immutable collection. In-place variants end in `InPlace` (`sortInPlace`, `filterInPlace`, `reverseInPlace`, `unionInPlace`, …) and return the receiver.
- Convert back to immutable with `.toList`, `.toSet`, `.toMap`, `.toBytes`.

## Operators

| Group | Operators | Notes |
| --- | --- | --- |
| Arithmetic | `+ - * / // /. % **` | `7 / 2 == 3.5` (exact/Decimal), `7 // 2 == 3` (floored int div), `7 /. 2 == 3.5f` (Float). `/` and `//` return a second value: `q, r = 10.00 / 3` (leftover), `q, m = 7 // 2` (modulo). `%` and `//` are floored (`-1 % 5 == 4`). Division by `0` throws (except Float → infinity). |
| Bitwise | `<< >> >>> & \| ^ ~` | `>>>` is unsigned right shift. |
| Sets | `\| & -` | Union, intersection, difference of two sets (returns a new `Set`). |
| Strings | `+` | Concatenates; converts the other side with `toString` (`"n=" + 3 == "n=3"`). Repeat with `"ab".times(3)` (`*` throws). |
| Comparison | `== != < <= > >=` | `<` throws on unrelated types (e.g. `null < 1`, `1 < "a"`). `compare(a, b)` gives `-1`, `0`, or `1` for any two values. |
| Logic | `not`, `and`, `xor`, `or` | Listed tightest to loosest. `and` and `or` short-circuit and return an operand; `xor` evaluates both and returns a boolean. |
| Type / safe | `isa`, `o?name` | `p isa Point` checks class membership. `o?name` returns `null` if `name` is missing instead of throwing. |

## Control flow

### if / else if / else

```
if x > 3: print "big"
else if x > 1: print "medium"
else: print "small"

if x > 0:
    y = x * 2
    print y

# as an expression (else goes on its own line)
label = if x > 0: "pos"
        else: "non-pos"

# functional form (both branches are lazy)
label = if(x > 0, "pos", "non-pos")
```

### Postfix if and unless

```
print "big" if x > 3
return unless ok
count += 1 if matched
```

### Guards

Multi-way conditional and expression. An empty `{ }` is the else branch; if none match and there is no `{ }`, the value is `null`. Guard lines align (except inside `(...)` holding only guards).

```
kind = { x == 1 }: "one"
       { x == 2 }: "two"
       {        }: "many"

# multi-line guard bodies
{ n < 0 }:
    print "negative"
{ n == 0 }:
    print "zero"
{ }:
    print "positive"
```

### while and loop

```
var n = 0
while n < 10:
    n += 1

loop:
    line = stream.readLine
    if not line: break
    if line.startsWith("#"): continue
    process(line)
```

`break` and `continue` work in `while`, `loop`, `each`, `times`, and `to`. `goto f(x)` performs a tail call without growing the stack.

## Loops & ranges

### 1.to(10)

Inclusive integer range. Without a block, returns a `List`. With a block or function, iterates without allocating a list.

```
1.to(5)                         # [1, 2, 3, 4, 5]
1.to(10).map(i -> i * i).sum    # 385

1.to(10): i ->
    print i
```

> If the receiver is larger than the argument, `to` still counts upward from the smaller to the larger (`5.to(1) == [1, 2, 3, 4, 5]`); use `.reverse` or `while` to count down.

### 10.times

Runs a block or function `n` times, passing the 1-based step number `1..n`. Does nothing if `n <= 0`.

```
10.times: print "hi"
5.times: i -> print i           # prints 1, 2, 3, 4, 5
```

### each and List.fill

```
["a", "b", "c"].each: x -> print x
["a", "b", "c"].each: x, i -> print "$i: $x"   # element and 1-based index
[a=1, b=2].each: k, v -> print "$k=$v"

List.fill(4, 0)                 # [0, 0, 0, 0] (mutable value throws)
List.fill(4): i -> i * i        # [1, 4, 9, 16]
```

## Functions

```
add = a, b -> a + b             # one-line function
sq = (x -> x * x)               # parenthesize inside expressions

dist = x, y ->                  # multi-line: last expression is returned
    dx = x * x
    dy = y * y
    sqrt(dx + dy)

# calls
f(1, 2)                         # standard call
f 1, 2                          # parens optional for a simple statement call
f(y=2, 1)                       # named arguments in any order
xs.size                         # zero-arg methods need no parens
```

- **Defaults** (no space before `(`): `f = x, y(=10) -> x + y`. Non-literal defaults evaluate when the argument is missing or `undefined` (`f = x, y(=x * 2) -> ...`). A parameter without a default receives `undefined` when omitted; write `x(=null)` for an optional one.
- **Lazy parameters**: `f = &expr -> expr()` receives the caller's expression as a thunk.
- **`args`**: inside any function, `args[1]`, `args[2:]` (rest args), `args["name"]`, `args.get("name", default)`, `args.has(k)`, `args.size`, `args.names`, `args.block`, `args.this`, `args.invoke(fn)`.
- **Field functions**: reading `obj.fn` calls a function stored in a field; use `Object.get(obj, "fn")` to read it without calling.

## Blocks

A trailing `:` passes a block to a call as `args.block`, with optional parameters before `->`.

```
xs.each: x -> print x
xs.map: x, i -> x * i
10.times: print "hi"

# writing a function that takes a block
withHeader = title ->
    print "=== $title ==="
    args.block.call             # call with no arguments

twice = x ->
    b = args.block              # bind first to pass arguments
    [b(x), b(x)]

withHeader "report":
    print "line 1"
    print "line 2"
```

- **Precedence**: without parens, a block attaches to the **outer** call (so `if xs.isEmpty: ...` works, and `solve lines.map: l -> ...` passes the block to `solve`). Wrap inner calls in parens to attach the block to them: `solve(lines.map: l -> f(l))`.
- **Non-local `return`**: `return` inside a block returns from the enclosing function, or from an enclosing `( ... )` scope.
- **Loop control**: `break` exits the enclosing loop block (`while`, `loop`, `each`, `times`, `to`); `continue` skips to the next iteration.

```
firstEven = xs ->
    xs.each: x -> if x % 2 == 0: return x
    null

v = (if ok: return 1; 2)        # returns from ( ... ), v is 1 or 2
```

## Errors

```
throw "something went wrong"
Error("bad input").throw

# catch handles errors for the rest of the current scope
safe = ->
    catch: e -> return "failed: $e"
    risky()

# scoped to an expression (catch must be on its own line)
v = (catch: e -> return 0
     risky())

# shorthand: fallback value (or null) on error
v = try(risky(), 0)

assert x > 0, "must be positive"
```

Built-in error types: `Error`, `UndefinedError`, `ArgumentError`, `DeadlockError`. Errors carry `e.msg` and `e.stack`. Do not attach a block to an unparenthesized `assert` — write `assert(f(2): ...) == y`.

## Objects & classes

```
p = {x=1, y=2}
p.x                             # 1
Object.set(p, {x=5})            # {x=5, y=2} (immutable)

class Point(x, y):              # parameters become fields
    len = -> sqrt(x ** 2 + y ** 2)
    static origin = -> Point(0, 0)

p = Point(3, 4)
p.len                           # 5
p isa Point                     # true

class Rule(local line):         # local: constructor parameter, not a field
    local parts = line.split(": ")
    name = parts[1]             # top-level assignment in body = field
    rest = { parts.size > 1 }: parts[2]
           {                }: null

mutable class Counter(var count(=0)):   # mutable class: identity equality, locked, may have var fields
    var steps = 0
    inc = ->
        steps += 1
        count += 1

class Point3(local x, local y, z):
    extend Point(x, y)          # runs Point's constructor here
    len = -> sqrt(super.len ** 2 + z ** 2)

class Empty(a)                  # no body: no colon
Anon = { x -> val = x * 2 }     # anonymous class expression (`mutable { ... }` for mutable)
```

- **Value vs mutable**: a plain `class` is an immutable value class (compares by class and fields, hashable, cannot declare `var` fields). A `mutable class` compares by identity, locks calls to one task at a time, prints with a leading `*` (like `*Counter(count=1)`), and may declare `var` fields (or none at all, e.g. a lock-only object).
- **Write-once fields**: non-`var` fields are set once in the constructor; reading one before it is set throws; unset fields become `null` when the constructor finishes. Only `var` fields can be reassigned later.
- **Implicit `this`**: inside methods and constructors, bare names resolve to locals/args, then own members (late-bound, so overrides apply), then enclosing scopes, then base members defined in the same file, then globals. Base members from another module need `this.x`.
- **Inner classes**: a `class Inner(...)` inside a class body has access to the outer instance's members and is constructed via `outer.Inner(...)`.
- **Object helpers**: `Object.keys(o)`, `Object.values(o)`, `Object.size(o)`, `Object.has(o, k)`, `Object.get(o, k)`, `Object.set(o, ...)`, `Object.del(o, *keys)`, `Object.merge(*objs)`, `Object.toMap(o)`.

## Tasks & actors

```
t = !slowCompute(x)             # run call in a new Task
res = t.value                   # wait for result (rethrows task errors)

bg = !(                         # background block
    a = step1()
    step2(a)
)

# fan-out and wait for all
tasks = List.fill(10): i -> !work(i)
results = Task.waitAll(tasks)   # List of results in order
pair = Task.waitAll(!f(), !g()) # or pass tasks directly
```

### Sandboxing and task controls

```
t = Task.new(100_000, depth=1000, time=0.5)
t.run: loop: 1 + 1
t.value                         # throws "Out of quota" / "Out of time" / "Out of recursion"
```

| Method | Description |
| --- | --- |
| `Task.new(limit, depth, time)` | Create a task. `limit`: max calls (`"Out of quota"`). `depth`: max recursion (`0` unlimited, default 1,000,000; `"Out of recursion"`). `time`: CPU seconds, waiting excluded (`"Out of time"`). |
| `t.run: ...` | Start a created task with a block or function. |
| `t.value` / `t.wait` | Wait until done; return result or rethrow error. |
| `t.result` | Wait until done; return the final value or thrown value without throwing. |
| `Task.waitAll(ts)` | Wait for a list of tasks (or task arguments); return a `List` of their values. |
| `t.isDone`, `t.id`, `t.abort` | Check status, task id, or forcefully terminate a task. |
| `t.add(v)`, `t.get`, `t.poll` | Task message queue: send (blocks until received), receive (blocks), or non-blocking receive (`null` if empty). |
| `t.background(true)` | Do not keep the VM alive waiting for this task. |
| `Task.current`, `Task.yield` | Current task; yield to other runnable tasks. |
| `Task.locals`, `Task.stacktrace`, `t.errorStack` | Task-local object, current call stack, stack of last thrown value. |
| `sleep(s)` / `io.wait(s)` | Pause the current task for `s` seconds. |

### Mutable values as actors

- Every mutable value (`MutableList`, `MutableMap`, `MutableSet`, `MutableBytes`, `Buffer`, or an object of a `mutable class`) acts like an actor with its own lock.
- A method call or op-assign (`counts[w] += 1`, `o.n += 1`) runs to completion — even if it yields or waits — before another task's call or field read on that value starts. Other tasks wait in FIFO order.
- The task holding the lock can call the same value freely without deadlocking.
- **Deadlock detection**: if tasks wait on each other's locks (or results) in a cycle, one task throws `DeadlockError` naming the cycle and releases its locks so the others proceed.

## Collections

### List & MutableList

| Methods | Description |
| --- | --- |
| `List(*xs)`, `List.mutable(*xs)`, `List.fill(n, v\|block)` | Constructors. |
| `size`, `isEmpty`, `first`, `last`, `get(i, default, wrap=false)` | Length and access (1-based; negative from end; `wrap=true` wraps continuously around `1..size`). |
| `has(x)` / `contains(x)`, `indexOf(x)`, `find(x\|block, from)` | Search. `find` returns `pos, elem` (or `null`); `indexOf` returns `pos`. |
| `each`, `map`, `filter`, `reduce(init?, fn)` | Iteration & transforms. Blocks get `(elem, index)`; `reduce` gets `(acc, elem)`. `filter` without args drops falsy values. |
| `any`, `all`, `count` | Test predicate `(elem, index)`, or truthiness if omitted. |
| `sum`, `min`, `max`, `mean`, `median` | Aggregations (`min`/`max`/`mean`/`median` return `undefined` on empty list unless given a default). |
| `sort(cmp?)`, `reverse`, `randomize`, `random` | Order & sampling. `cmp(a, b)` returns true when `a` comes before `b`. |
| `slice(a, b)`, `flatten`, `join(sep="")`, `toSet`, `toChar`, `mutable` | Slicing, combining, conversions. |
| *List only (new list)*: `set(i, v)`, `add(v)`, `prepend(v)`, `addAll(xs)`, `cat(xs)`, `remove(i)` | Return a new immutable `List`. |
| *MutableList (in place)*: `xs[i] = v`, `set`, `add(*vs)`, `addAll`, `cat`, `prepend`, `insert(i, v)`, `remove(i)`, `splice(a, b, *ls)`, `pop`, `clear` | Mutate and return the list (`add` also returns the new index as 2nd result; `remove`/`pop` return the removed item). |
| *MutableList in-place transforms*: `filterInPlace`, `sortInPlace`, `reverseInPlace`, `randomizeInPlace`, `toList` | Mutate in place and return the list; `toList` makes an immutable `List`. |

### Set & MutableSet

Insertion-ordered unique values. Supports `size`, `isEmpty`, `first`, `last`, `get(i, default)`, `has(v)`, `find(v)`, `slice(a, b)`, `union(other)` (`|`), `intersect(other)` (`&`), `difference(other)` (`-`), `subsetOf(other)`, `disjoint(other)`, `each`, `map`, `filter`, `reduce`, `any`, `all`, `count`, `sum`, `min`, `max`, `mean`, `median`, `sort` (returns `List`), `join`, `random`, `toList`, `toSet`, `mutable`.

- `Set`: `add(*vs)`, `addAll(xs)`, `del(*vs)` return a new `Set`.
- `MutableSet`: `add(*vs)`, `addAll(xs)`, `del(*vs)`, `clear`, `filterInPlace`, `sortInPlace`, `unionInPlace`, `intersectInPlace`, `differenceInPlace` mutate and return the set.

### Map & MutableMap

```
counts = Map.mutable(default=0)         # missing keys read as 0 (not stored)
counts["a"] += 1                        # 1

groups = Map.mutable: List.mutable      # missing keys run block(key) and store it
groups["even"].add(2)
```

`Map` preserves insertion order; `MutableMap` is in hash order. Both support: `size`, `isEmpty`, `keys` (`Set`), `values` (`List`), `has(k)`, `get(k, default)`, `set(k, v)`, `setAll(*maps)`, `del(*keys)`, `each`, `map`, `filter`, `reduce`, `find`, `any`, `all`, `count`, `min`, `max`, `sort` (returns `Map`, sorted by value), `toList` (`[[k, v], ...]`), `toMap`, `mutable`. `Map` also has `first`, `last`, and `toObject`. `MutableMap` adds `m[k] = v`, `clear`, and `filterInPlace`.

> Map blocks receive `(key, value, index)`; `reduce` receives `(acc, key, value)`. `find`, `first`, `last`, `min`, and `max` return `key, value`.

## Strings & regex

UTF-8 text indexed by Unicode code point. A character is a 1-character `String`.

| Method | Description |
| --- | --- |
| `String(*vals)` | Build string from strings, `Bytes`/`Buffer` (UTF-8), code-point numbers, lists, or via `toString`. |
| `size`, `byteSize`, `bytes` | Character count, UTF-8 byte count, UTF-8 `Bytes`. |
| `s[i]`, `s[a:b]`, `code(i=1)` | Character, slice, Unicode code point (`"a".code == 97`; inverse: `97.toChar`, `[104, 105].toChar`). |
| `split(on=" ", trim=false, keepempty=true, limit)` | Split on string or `Regex`. `"abc".split("")` gives characters. |
| `find(s, from, upto, backward)` | Position of substring or code point, or `null`. |
| `replace(from, to)` | Replace all occurrences. |
| `startsWith(s, from=1)`, `endsWith(s)` | Prefix / suffix check. |
| `trim(chars?)`, `upper`, `lower`, `reverse`, `escape` | Whitespace/character trim, Unicode case, reverse, backslash-escape. |
| `times(n)`, `cat(*ss)`, `each`, `map`, `random`, `eval(env?)` | Repeat, concatenate, iterate characters, evaluate hotel code. |

### Regex (POSIX ERE)

Uses POSIX Extended Regular Expressions: use `[0-9]` and `[a-z]` rather than `\d` / `\w`.

```
r = Regex("([a-z]+)=([0-9]+)")
m = r.match("x=42")             # Match or null
m.main                          # "x=42"
m[1]                            # "x"
m[2]                            # "42"
b, e = m.group(2)               # 3, 4 (start and end; group(0) is main)
b, e = r.find("id: x=42")       # 5, 8 (or null)
```

## Numbers

- Exact integers (arbitrary size) and exact `Decimal` (`0.1 + 0.2 == 0.3`). A `Float` on either side makes the result a `Float`.
- A `Decimal` keeps its digits after the point (`0.10.precision == 2`). Results keep the most precise operand's digits, stay exact up to `Decimal.precision` (default `6`), and round beyond that.
- `Decimal.precision(n): ...` and `Decimal.rounding(mode): ...` scope precision and rounding (`"half"`, `"even"`, `"floor"`, `"ceil"`, `"trunc"`) to a block or the current task.
- **Methods**: `abs`, `round(digits=0, rounding)`, `floor`, `ceil`, `trunc`, `precision`, `toChar`, `times`, `to`.
- **Conversions**: `Number(s)` (parses string, returns `null` on failure), `Decimal(x, digits?, rounding?)`, `Float(x)`.
- **Math globals**: `sqrt`, `gcd(*ns)`, `lcm(*ns)`, `min(a, b)`, `max(a, b)`, `random()` (`[0, 1)` Decimal), `random(n)` (`[0, n)` matching the type of `n`), `random(a, b)` (inclusive `[a, b]` for Ints, `[a, b)` Decimal or Float otherwise), `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`, `tanh`.

## Bytes & buffers

- **Bytes** (immutable, by value): `Bytes(0x48, "i", [1, 2])`. Elements are integers `0..255` (anything else throws). Methods: `size`, `isEmpty`, `get(i, default)`, `slice(a, b)`, `find(x, from)`, `startsWith(x)`, `endsWith(x)`, `reverse`, `toList`, `toHex`, `toBytes`, `mutable`, `each`, `map`, `reduce`, `any`, `all`, `count`, `indexOf`, `random`. `Bytes + Bytes` concatenates; `String(b)` decodes UTF-8.
- **MutableBytes** (mutable, by identity): `Bytes.mutable(...)` or `b.mutable`. Adds `b[i] = byte`, `set`, `add(*vs)`, `insert(i, *vs)`, `remove(i)`, `splice(a, b, *vs)`, `pop`, `clear`, `reverseInPlace`.
- **Buffer** (mutable byte stream): `Buffer.new(*vs)`. Write at end with `write(*vs)`; read from front with `read(max?)` (returns `Bytes`) or `readByte`. Also `size`, `find`, `startsWith`, `rewind`, `compact`, `clear`.

## Built-ins & modules

### Globals

| Name | Description |
| --- | --- |
| `print(*vals, sep=" ", begin="", end="\n")` | Print values using `toString`. |
| `show(*vals)` | In the live editor, opens an inspector for the values (or renders a single `Canvas`/`Graphics` directly). Outside the editor, alias for `print`. |
| `toString(v)`, `repr(v)` | Human / code string; VM representation. |
| `bool(v, t=true, f=false)` | Return `t` if `v` is truthy, else `f`. |
| `compare(a, b)` | Total ordering: `-1`, `0`, or `1`. |
| Type predicates | `isNumber`, `isInt`, `isDecimal`, `isFloat`, `isBignum`, `isString`, `isBool`, `isNull`, `isDefined`, `isUndefined`, `isList`, `isMutableList`, `isSet`, `isMutableSet`, `isMap`, `isMutableMap`, `isBytes`, `isMutableBytes`, `isBuffer`, `isObject`, `isMutableObject`, `isFunction`, `isRegex`, `isUserClass`. |
| Time | `time(obj?)` (Unix seconds as Decimal), `localtime(ts?)`, `gmtime(ts?)`, `strftime(fmt, t?)`, `strptime(fmt, s)`. |
| Drawing | `Canvas.new(w, h)` (browser 2D canvas API); `Graphics.new(w, h)` (recorded vector drawing: `color`, `moveTo`, `lineTo`, `curveTo`, `rectangle`, `arc`, `fill`, `stroke`, `setLineWidth`, `setFont`, `fillText`, `save`, `restore`, `translate`, `rotate`, `scale`, `image`, `writeHTML`); `Image.new(w, h)`, `Image.fromGrid(lines, colors)`, `img.set(x, y, color)`, `img.writePNG(file)`. |

### Standard modules

No `import` statement: referencing a module name loads it automatically. A module file exports its last expression (typically `{{ fn1, fn2 }}`).

| Module | Main exports |
| --- | --- |
| `io` | `File(path)` (`read`, `readString`, `write`, `open`), `Dir`, `Path`, `Socket`, `Stream`, `run`, `shell`, `wait`, `getenv`, `chdir`, `mkdir`, `effect(key, -> work)`. |
| `json` | `parse(s)`, `toString(v)`, `toBytes(v)`, `toBuffer(v)`. |
| `http` | `get(url)`, `post(url, body)`, `send(method, url, body?)`, `Server`, `WebSocket`. |
| `html` | `parse(s)`, `escape(s)`, `unescape(s)`. |
| `markdown` | `parse(s)`, `parseDoc(s)`, `toHTML(s)` (builds `dom.Node` trees). |
| `crypto` | Browser / Rust VM: `sha256`, `md5`, `sha1`, `sha224`, `sha384`, `sha512`, `hash(name, x)`, `Hash(name)`, `hmac`, `Hmac`, `randomBytes(n)`, `equal(a, b)`. |
| `log` | `info`, `debug`, `warning`, `error`, level controls. |

## Live editor

- **Inspect & pin**: hover any variable, statement, or drawing to open its overlay; click inside the overlay to pin it. Hold `Cmd` (or `Ctrl`) to hover without delay.
- **Runs & focus**: functions and blocks show run counts and pickers (`1 2 3 …`) after their header line. Click a number to inspect that run, or click `◎` to focus and re-run just that call as you edit.
- **Errors & stepping**: click an inline error to inspect its call stack and locals. Click `▸` in the left gutter to run to that line and step (`F10` over, `F11` into, `Shift-F11` out, `F8` continue).
- **Shortcuts**: `Cmd/Ctrl-K` command palette (format, paste & translate from Python/JS/Rust/Go, jumps), `Cmd/Ctrl-S` save, `Cmd/Ctrl-/` comment, `Cmd/Ctrl-I` or `Cmd`-click jump to definition, `Cmd/Ctrl-R` / `F2` rename, `Ctrl-Space` autocomplete.
- **Concurrency demo**: open [`?demo=actors`](./?demo=actors) in the browser editor.
