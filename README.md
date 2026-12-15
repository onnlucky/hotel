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

![The hotel editor showing values next to the code and an error with its stack](screenshot.png)

This is editing a solution for: https://adventofcode.com/2026/day/9 . The
error in this code is that the `baseTime` function receives a `#` in the 5th
run, but doesn't return a value for it.

**Try it in your browser: https://onnlucky.github.io/hotel/** — the editor with
hotel running in WebAssembly, nothing to install. To use it offline, download
[hotel.html](https://onnlucky.github.io/hotel/hotel.html): the same editor in
one file. In the browser your scratch file is kept in the browser's storage,
other files live in memory, and there are no sockets or processes.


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
example, `String.split` returns a `List` which is an immutable. Like strings
themselves, which are immutable in most languages.

As a last example:

```
page = html.parse(http.get("https://en.wikipedia.org/wiki/Hotel"))
print(page.find("p").text)
```

Which will print the first paragraph of the Wikipedia article on hotels. (Not this
language, haha).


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

(Please ignore the CMakeLists.txt, it is a project description for IDEs.)

requires libgc (aka boehmgc or bdw-gc)
optionally libopenssl, portaudio, cairo + libjpeg
and for a graphics environment, either gtk or cocoa

```
make
sudo make PREFIX=/usr install
```

That will install a `tl` command, the main interpreter. Also a `gtl` command,
that last one is for opening windows in a desktop environment.

To disable building certain parts, you can use: `NO_PORTAUDIO=1`, `NO_CAIRO=1`,
`NO_OPENSSL=1`, `NO_GRAPHICS=1`.

A headless install:

```
make NO_PORTAUDIO=1 NO_GRAPHICS=1
sudo make NO_PORTAUDIO=1 NO_GRAPHICS=1 PREFIX=/usr install
```

Run the editor:
```
./tl --editor
```

## macOS

```
xcode-select --install
brew install bdw-gc libatomic_ops cairo portaudio
make BUILD=release install
```


## License

The MIT License (MIT)

Copyright (c) 2026 Onne Gorter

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
