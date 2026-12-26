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
## Files, pipes and the network
`io/` has the programs: `io/run.py` runs those that check behaviour, `io/bench.py` compares cost with Python,
`io/typing.py` and `io/paste.py` type in the REPL through a pty. Run them under load too (a `cargo build` next to
them): `io.run` waited for ever about once in 1500 times, only then.

Where hotel costs more than Python (2026-12-26): reading lines 1.5x, `Path.exists` 4x. Sockets, timers,
processes and whole files are about even. Many small writes cost half of Python's: those the host did not take yet go
out as one, up to 64 kB.
- [x] reading: a file whole, by line, by part, 1M lines, one line of 50 MB, 500 MB, past the end
- [x] writing: many small writes, 5000 files, to a file opened for reading, copying in 200 tasks at once
- [ ] writing: a full disk, a file that is removed or truncated while it is read
- [x] a character cut in two by a read, `\r\n`, invalid utf8 in a file
- [x] special files: /dev/zero, /dev/null, a directory, a fifo nobody has opened yet
- [~] running out of file descriptors, threads or ports
- [x] sockets: bulk, ping pong, 7000 connections with a task each, idle ones with a busy one, a slow reader
- [x] sockets: closed by the other side or another task while reading or writing, two readers, two writers
- [~] sockets: half closed, connecting to an address that never answers, ipv6; [ ] unix sockets (also many)
- [~] udp: 2000 messages, one that is too long
- [~] udp: messages of 0 bytes; [ ] broadcast
- [~] processes: 300 at once, 2000 in a row, 500 MB of output, one that cannot start
- [ ] processes: feeding stdin while reading stdout, one that ignores the end of its input, signals
- [x] timers: 20000 sleeping tasks, with others that work; aborting a task that sleeps, reads or waits
- [ ] a program whose main task throws while others wait for a socket: it prints the error and goes on, by design?
- [x] http: bodies cut short, chunked, garbage as headers, a client that is gone, servers that misbehave
- [~] http: 1000 requests, 50 at once; [ ] many with keep-alive (it has none), an inflated body has only the limit of 1 GB
- [x] websockets: ping, close, messages in parts, 10 MB messages, writing while reading
- [x] tasks that write, buffer and flush while another closes: nothing lost without an error (`close_random.tl SEED MANY`)
- [ ] known and left: closing the body stream of an http answer waits for a task that reads it; of two tasks that flush and close a failing file one gets the error
- [ ] https: large bodies, connections cut in the middle
- [x] terminal: the REPL in a pty: utf8, long pastes, escape sequences cut in two, no width
- [x] terminal: a session of 2000 statements (was 10 s, now 0.2 s, in 15 MB; 20000 functions take 12 s, a name is searched in all frames before)
- [ ] terminal: ctrl-c while a program runs, resizing while editing a line over several rows
- [ ] the live editor's tape with sockets and files that changed
- [ ] memory mapping: not in hotel; a `Bytes` on a mapped file would make reading parts of large files cheap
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
