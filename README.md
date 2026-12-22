# Hotel - A Programming language

author: Onne Gorter

Hotel is a dynamic programming language, it borrows from functional languages
and has concurrency built in. Language-wise, it is inspired a lot by
JavaScript, Ruby and a little bit of Erlang and OCaml.

## Alpha

Hotel is usable, I've used it for 15 years, but it is at best alpha quality.

## Goals

I had two goals in mind developing hotel:
- a language that would be easy to teach.
- code that reads like the problem it solves.

Every tradeoff is made in favor of humans, not the machine. For example, hotel
doesn't have an import statement. No noise on top of every file, nothing to
explain when teaching. And numbers are in decimals, so 0.1 + 0.2 is 0.3. The
first element is list[1].

And in hotel, anything can be isolated, because nothing has global effects. The
only true global is that running code takes memory and cpu. And that code might
be waiting on files or network requests. Both are dealt with in the same way:
it's easy to move things to the background in a separate task.

## Editor

Hotel comes with an editor that is constantly running your code in the
background, as you type, showing you the values that run through your program.
If you hit an error, you click it and edit the problem area. The editor keeps
rerunning that code with the parameters and environment that caused the
problem, which makes it very easy to fix.

![The hotel editor showing values next to the code and an error with its stack](web/screenshot.png)

This is editing a solution for: https://adventofcode.com/2026/day/9 . The
error in this code is that the `baseTime` function receives a `#` in the 5th
run, but doesn't return a value for it.

Try it for yourself: https://onnlucky.github.io/hotel/


## Mini Tutorial

```
a = "hello"
b = "world"
print(a, b)
```
Outputs "hello world" on the console, `a` and `b` are not so much variables, but
immutable name bindings. Hotel supports mutations, but you have to ask.

```
var x = 0
"hello world".split.each: word ->
  x += word.size
print x
```

Outputs 10. While not a bad solution, it can also be written without
mutability:

```
"hello world".split.map(word -> word.size).sum
```

The choice is yours. But hotel's default choices are immutable. Like in this
example, `String.split` returns a `List` which is an immutable. Just like
strings themselves, which are immutable in most languages.


Hotel makes it easy to interface with the outside world:

```
page = html.parse(http.get("https://en.wikipedia.org/wiki/Hotel"))
print page.findAll("p").filter(p -> not p.text.isEmpty).first.text
```

Which will print the first paragraph of the Wikipedia article on hotels. (Not this
language, haha).


Hotel is also good at running many tasks in parallel:

```
# Simulating slow server where each request takes a second.
server = http.listen(8123)
!server.serve: req ->
    sleep(1)
    req.write("hello from $(req.url.path)")

# Do five requests at once, each in its own task.
start = time()
pages = Task.waitAll(1.to(5).map(i -> !http.get("http://localhost:8123/page$i")))
print pages
print "5 requests in", (time() - start).round(1), "seconds"
server.close
```

Outputs:

```
["hello from /page1", "hello from /page2", …, "hello from /page5"]
5 requests in 1.0 seconds
```


## Hotel - The Name

It is called hotel for a reason. You came here to solve your problem. Hotel,
the programming language, does the chores and housekeeping for you. So you can
focus on the problem at hand.

hotel |hōˈtel|
noun

1. an establishment providing accommodations, meals, and other services for
   travellers and tourists.
2. a code word representing the letter H, used in radio communication.
3. a programming language providing many services for programmers and
   developers.


## Building

Hotel is written in Rust; building it needs a Rust toolchain (https://rustup.rs) and make.
Up to version 0.3.4 hotel was written in C:
[0.3.4](https://github.com/onnlucky/hotel/tree/0.3.4) is the last version of that.

```
make
sudo make install
```

That will install a `tl` command, the interpreter, with its modules in `/usr/local/lib/tl`. To
install somewhere else, give both the same prefix: `make PREFIX=/usr` and
`sudo make PREFIX=/usr install`.
`make test` runs the tests, `make web` builds the editor for the browser (the VM in wasm, needs
`rustup target add wasm32-unknown-unknown`) into `target/web`.

Run the editor so it can also load and save:
```
./tl --editor [file.tl]
```


## License

The MIT License (MIT)

Copyright (c) 2015-2026 Onne Gorter

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies
of the Software, and to permit persons to whom the Software is furnished to do
so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
