// Run a script on the VM in wasm, in node: the host of web/hotel.js without a page.
//   node test/bench/wasm.mjs [--wasm file.wasm] [--modules dir] [--home dir] [script.tl] [args...]
// The script is test/bench/suite.tl unless the first argument names a .tl file; it finds the files of
// --home in its working directory (--home test test/runspec.tl string runs a spec). The wasm is that of
//   cd wasm && cargo build --release --target wasm32-unknown-unknown
import { readFileSync, readdirSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

const root = join(dirname(fileURLToPath(import.meta.url)), "../..")
const args = process.argv.slice(2)
const option = (name, value) => {
  const at = args.indexOf(name)
  return at < 0 ? value : args.splice(at, 2)[1]
}
const wasm = option("--wasm", join(root, "wasm/target/wasm32-unknown-unknown/release/hotel_wasm.wasm"))
const modules = option("--modules", join(root, "modules"))
const home = option("--home", null)
const script = args[0]?.endsWith(".tl") ? args.shift() : join(root, "test/bench/suite.tl")

const Hotel = new Function("document", readFileSync(join(root, "web/hotel.js"), "utf8") + "\nreturn Hotel")(undefined)
const vm = await Hotel.load(readFileSync(wasm))
for (const name of readdirSync(modules, { recursive: true })) {
  if (name.endsWith(".tl") || name.endsWith(".tlb") || name.endsWith(".txt")) vm.putFile("/modules/" + name, readFileSync(join(modules, name)))
}
// init and compiler as built into tl, not the ones make compiled: the same code as natively
for (const name of ["init.tlb", "compiler.tlb"]) vm.putFile("/modules/" + name, readFileSync(join(modules, "../src/boot", name)))
vm.putFile("/home/script.tl", readFileSync(script))
for (const name of home ? readdirSync(home, { recursive: true }) : []) {
  if (name.endsWith(".tl")) vm.putFile("/home/" + name, readFileSync(join(home, name)))
}
let text = ""
vm.onoutput = t => {
  text += t
  const end = text.lastIndexOf("\n") + 1
  process.stdout.write(text.slice(0, end))
  text = text.slice(end)
}
const done = new Promise(resolve => { vm.ondone = resolve })
vm.boot(["/home/script.tl", ...args])
const result = await done
process.stdout.write(text)
if (String(result).startsWith("Error")) { console.error(result); process.exit(1) }
