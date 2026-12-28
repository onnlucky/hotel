// Run the specs on the VM in wasm, in node, each file in a process of its own: make test-wasm
//   node test/wasm.mjs [name...]     test/spec/name.tl, or all that can work there
// It prints what fails. A spec that needs what wasm in node does not have goes in SKIP, with why.
import { spawn } from "node:child_process"
import { readdirSync } from "node:fs"
import { availableParallelism } from "node:os"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

// a spec file, or one test in it: "file - name of the test"
const SKIP = {
  "background": "no processes",
  "canvas": "no canvas in node",
  "couchdb": "no sockets",
  "files": "no files the system keeps open",
  "host": "no sockets",
  "http": "no sockets",
  "exitcode": "no processes",
  "live": "no processes",
  "piped": "no processes",
  "dir - io.mkdir with parents=true creates nested directories and is idempotent": "no processes",
  "email - email.send separates options from recipients with --": "no processes",
  "modules - a program that is started does not keep our sockets": "no sockets",
  "losttasks": "no processes",
  "explore - a scheduler that waits sees that what went on outside ended without waking a task": "no processes",
  "persist - a store tells about the first line it skips": "no processes",
  "utf8 - a script can start with a byte order mark": "no processes",
  "utf8 - arguments and environment variables that are not utf8": "no processes",
  "streams - a character that comes in two parts": "no sockets",
  "streams - two tasks reading lines each get a whole one": "no sockets",
  "streams - several readers of one stream take whole pieces": "no sockets",
  "streams - several readers of a number of bytes": "no sockets",
  "streams - waiting to read does not keep writes and close waiting": "no sockets",
  "streams - closing ends the reading of other tasks": "no sockets",
  "streams - errors of writing a file are thrown": "a file in memory opened readonly can be written",
  "streams - closing a connection the other side dropped does not throw": "no sockets",
  "streams - Server.serve returns when the server is closed": "no sockets",
  "streams - a program that ended: writing throws, writeclose and close do not": "no processes",
  "streams - a program that starts to read late gets all": "no processes",
  "streams - a task aborted in a write aborts the connection, not when the write was done": "no sockets",
  "streams - abort does not wait, and wakes who reads and writes": "no sockets",
  "streams - abort drops what buffer held back": "no sockets",
  "streams - holding back does not wait for a write that is going on": "no sockets",
  "streams - buffer, then close or writeclose, is buffer, flush, then close or writeclose": "no sockets",
  "streams - close sends what was held back when another task writes": "no sockets",
  "streams - close waits for its turn when another task writes": "no sockets",
  "streams - write a lot, close for writing, while reading the answer, of a server": "no sockets",
  "streams - write a lot, close, while reading the answer, of a program": "no processes",
  "streams - write returns when all of it is out, however slow the other side reads": "no sockets",
  "streams - reading what is no file on disk": "no /dev",
  "streams - a file that is the input of the program is read from its start to its end": "no processes",
  "streams - readString(size) does not wait for more after an invalid character": "no sockets",
  "streams - size and readClosed do not wait for a task that reads": "no sockets",
  "streams - a buffered write after close throws": "no sockets",
  "streams - closing while others write, flush and read keeps no streams": "no sockets",
  "streams - writes of several tasks to one stream stay whole and in the order of each": "no sockets",
  "streams - small writes to who does not read wait": "no sockets",
  "streams - small writes throw when the other side is gone": "no sockets",
  "streams - readLine waits for a line, also mixed with other reads": "no sockets",
  "streams - concurrent Buffer writes to one stream do not interleave": "no sockets",
  "string - print writes values as toString does": "no processes",
}
const SECONDS = 60 // for one file

const test = dirname(fileURLToPath(import.meta.url))
const all = readdirSync(join(test, "spec")).filter(name => name.endsWith(".tl")).map(name => name.slice(0, -3)).sort()
const named = process.argv.slice(2)
const files = named.length ? named : all.filter(name => !SKIP[name])
let passed = 0, failed = 0
const skipped = named.length ? [] : all.filter(name => SKIP[name])
const wrong = (...lines) => { failed++; console.log(lines.join("\n")) }

const run = name => new Promise(resolve => {
  const child = spawn(process.execPath, [join(test, "bench/wasm.mjs"), "--home", test, join(test, "runspec.tl"), name], { timeout: SECONDS * 1000 })
  let out = ""
  child.stdout.on("data", data => out += data)
  child.stderr.on("data", data => out += data)
  child.on("error", error => out += error)
  child.on("close", (code, signal) => resolve([out, signal]))
})

const check = async name => {
  const [out, signal] = await run(name)
  const skips = Object.keys(SKIP).filter(skip => skip.startsWith(name + " - "))
  passed += out.match(/^pass: .* - /gm)?.length ?? 0
  // a failed test, with the lines of its error
  for (const fail of out.match(/^FAIL: .*(\n(?!pass: |FAIL: |specification: ).*)*/gm) ?? []) {
    const skip = skips.find(skip => fail.startsWith(`FAIL: ${skip} `))
    if (skip) skipped.push(skip)
    else wrong(fail.trimEnd())
  }
  for (const skip of skips) {
    if (out.includes(`\npass: ${skip}\n`) || out.startsWith(`pass: ${skip}\n`)) wrong(`FAIL: ${skip}: works now, take it out of SKIP in test/wasm.mjs`)
  }
  // the last line of a run that got to its end
  if (!/^specification: /m.test(out)) wrong(`FAIL: ${name} - ${signal ? `stopped after ${SECONDS} seconds` : "the VM ended"}`, out.split("\n").slice(-20).join("\n"))
}

for (const skip of Object.keys(SKIP)) if (!all.includes(skip.split(" - ")[0])) wrong(`FAIL: ${skip}: in SKIP, but there is no such spec`)
const todo = [...files]
await Promise.all(Array.from({ length: Math.min(8, availableParallelism()) }, async () => {
  while (todo.length) await check(todo.shift())
}))
for (const skip of skipped.sort()) console.log(`skipped: ${skip} (${SKIP[skip]})`)
console.log(`wasm: ${passed} passed, ${failed} failed, in ${files.length} spec files`)
process.exit(failed ? 1 : 0)
