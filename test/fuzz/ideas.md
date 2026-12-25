# What to test with random programs

`[x]` was tested in many random variations, `[~]` only in a few handwritten programs, `[ ]` not yet: pick
those first. What is here:

- `programs/`: handwritten programs, each `name.tl` with what it should print from `name.py` or
  `name.out`; `run.py [name...]` runs them.
- `gen.py FROM TO [--size N]`: random programs (control flow, functions, classes), checked against an
  interpreter of the same program in Python; `--reduce SEED...` makes a failing one small, `TRACED=1`
  runs them traced and journaled, as the live editor does (`traced.tl`).
- `gen_values.py FROM TO`: operations on numbers, strings and collections. `gen_misc.py FROM TO`: json,
  regexes, bytes, floats and tasks; `gen_misc.py --quota FROM TO` runs the programs of `gen.py` with limits.
- `mutate.py FROM TO`: damaged programs, they may only give an error.
- `bugs/`: what is found and not fixed yet, with a comment on what seems wrong.

## Control flow
- [x] return: from nested blocks, guards, `( )` scopes, loops, several values, postfix if
- [x] break / continue: `loop`, `while`, `each`, `times`, `to`, nested, inside guards and if
- [x] throw / catch: rest of scope, rethrow, in loops, in blocks, in `( )`, errors in handlers
- [x] catch together with return, break, continue
- [x] goto: tail calls, mutual recursion, with a handler
- [x] guards: as value, as statement, nested, in lists and parentheses, no branch taken
- [x] if / else if / else, as value, postfix, unless
- [x] and / or / xor / not: short circuit, values they give, with undefined and null
- [~] deep recursion, mutual recursion, non-tail
## Functions
- [x] closures: counters, sharing a var, loop variables captured per round
- [~] defaults, also expressions that use earlier arguments; missing arguments
- [x] named arguments in any order
- [~] `args`, `args[2:]`, `args["name"]`
- [~] lazy arguments `&x`
- [~] blocks: `args.block`, forwarding a block, block to the outer call
- [~] multiple return values, passed on, dropped, too few
- [~] higher order functions, currying, y-combinator
- [~] calls without parentheses, nested, with operators
- [x] evaluation order of operands, arguments, elements
## Values
- [x] ints, bignums, floored `//` and `%`
- [~] bit operators
- [x] decimals: precision, rounding
- [ ] decimals: the leftover of `/`, `Decimal.precision` and `Decimal.rounding` for a block
- [x] floats
- [x] strings: slices, find, split, replace, unicode
- [ ] strings: interpolation of expressions, `"""` texts, escapes
- [x] lists: slices, negative index, sort, reduce, flatten, find
- [x] sets: operators, by value, order
- [x] maps: order, sort, defaults, nested keys
- [~] mutable set, aliasing, changing a collection while iterating (list and map methods are done)
- [x] op-assign on vars, indexes, fields, nested targets
- [~] null and undefined
- [x] bytes
- [ ] buffers and streams
- [x] regex
- [x] json round trip
## Classes
- [~] value classes: equality, hashing, as Map key, printing
- [x] mutable classes, var fields
- [x] extend, super, overrides
- [~] diamonds
- [~] inner classes, implicit this, statics
- [~] constructor code: early return, throw, catch, conditional fields
## Tasks
- [x] `!`, value, waitAll, errors from a task
- [x] locks: many tasks changing one value
- [x] quota, time and depth limits
- [ ] abort
- [ ] deadlock
## Syntax
- [x] layout: continuation lines, comments everywhere, `;`, blocks on one line
- [ ] trailing commas, brackets over several lines
- [~] eval of generated code
- [x] malformed programs: an error, never a crash or hang
## Large and torture
- [~] algorithms: sorting, graphs, dp, parsers, interpreters
- [x] large generated functions: many locals, many statements, deep nesting
- [~] many objects, cycles, memory
- [x] values nested very deep: `==`, `compare`, hashing, `sort`, `flatten`, `Bytes`, `toString` and `join`
- [ ] the live editor's focus, breakpoints and undo on random programs; random programs in wasm
