// Compare two builds on test/bench/suite.tl, natively and in wasm:
//   node test/bench/ab.mjs <checkout A> <checkout B> [--wasm|--native] [--rounds 5] [--load N] [name...]
// A checkout has ./tl and wasm/target/.../hotel_wasm.wasm built (each runs with its own modules).
// Runs take turns (A B, B A, ...) so that a change in the machine's speed hits both; the best time of
// each benchmark counts. A result that differs between the two is an error.
import { execFileSync } from "node:child_process"
import { loadavg } from "node:os"
import { dirname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const here = dirname(fileURLToPath(import.meta.url))
const args = process.argv.slice(2)
const flag = name => { const at = args.indexOf(name); if (at >= 0) args.splice(at, 1); return at >= 0 }
const option = (name, value) => { const at = args.indexOf(name); return at < 0 ? value : args.splice(at, 2)[1] }
const onlyWasm = flag("--wasm"), onlyNative = flag("--native")
const rounds = Number(option("--rounds", "5"))
const dirs = args.splice(0, 2).map(d => resolve(d))
const suite = join(here, "suite.tl")

if (loadavg()[0] > 2.5) console.log(`(load average ${loadavg()[0].toFixed(1)}: something else runs, times are less reliable)`)

function run(dir, wasm) {
  const out = wasm
    ? execFileSync("node", [join(here, "wasm.mjs"), "--modules", join(dir, "modules"),
        "--wasm", join(dir, "wasm/target/wasm32-unknown-unknown/release/hotel_wasm.wasm"), suite, ...args], { encoding: "utf8" })
    : execFileSync(join(dir, "tl"), [suite, ...args], { encoding: "utf8", env: { ...process.env, TL_MODULE_PATH: join(dir, "modules") } })
  return out.trim().split("\n").map(l => l.split("\t"))
}

let differ = false
for (const wasm of onlyWasm ? [true] : onlyNative ? [false] : [false, true]) {
  const best = [new Map(), new Map()], results = [new Map(), new Map()]
  for (let r = 0; r < rounds; r++) {
    for (const i of r % 2 ? [1, 0] : [0, 1]) {
      for (const [name, ms, result] of run(dirs[i], wasm)) {
        best[i].set(name, Math.min(best[i].get(name) ?? Infinity, Number(ms)))
        results[i].set(name, result)
      }
    }
  }
  console.log(`\n${wasm ? "wasm" : "native"}, best of ${rounds} x 3`.padEnd(30) + "A ms".padStart(9) + "B ms".padStart(9) + "A/B".padStart(8))
  let sum = 0, n = 0
  for (const [name, a] of best[0]) {
    const b = best[1].get(name)
    if (b === undefined) continue
    const wrong = results[0].get(name) !== results[1].get(name)
    differ ||= wrong
    console.log(`  ${name}`.padEnd(29) + a.toFixed(1).padStart(9) + b.toFixed(1).padStart(9) + (a / b).toFixed(2).padStart(7) + "x" + (wrong ? "  RESULTS DIFFER" : ""))
    sum += Math.log(a / b); n++
  }
  console.log("  geometric mean".padEnd(47) + Math.exp(sum / n).toFixed(2).padStart(7) + "x")
}
if (differ) process.exit(1)
