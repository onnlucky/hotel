// The JavaScript host of the hotel VM in wasm (rustvm/wasm): loads hotel.wasm, puts files in its
// file system in memory, boots init and keeps it running without blocking the page: run in slices
// of a few milliseconds, sleep until the next timer or request. Works in a browser and in node.
//
//   const vm = await Hotel.load(wasmBytes)
//   vm.putFile("/modules/init.tlb", bytes) ...
//   vm.boot(["/home/script.tl"])
//   vm.onoutput = text => ...; vm.ondone = result => ...
//   const reply = await vm.request("/run", body)   // a script that serves requests (see host.rs)

const SLICE = 8 // milliseconds the VM runs before the page gets a turn

class Hotel {
  static async load(wasm) {
    let memory = null
    const imports = { env: {
      hotel_now: () => performance.now(),
      hotel_wall: () => Date.now(),
      hotel_panic: (ptr, len) => console.error("hotel VM panic:", new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len))),
    } }
    const { instance } = await WebAssembly.instantiate(wasm, imports)
    memory = instance.exports.memory
    return new Hotel(instance.exports)
  }

  // in a page: fetch hotel.wasm and the modules (modules.bin, see build.sh), put files in its file
  // system (path -> text or bytes), and boot with args. wasm and modules are urls, or the bytes (an
  // ArrayBuffer or a promise of one); the single file page (hotel.html) sets Hotel.embedded to its
  // own bytes
  static async start({ wasm = Hotel.embedded?.wasm ?? "hotel.wasm", modules = Hotel.embedded?.modules ?? "modules.bin",
                       files = {}, args = [] } = {}) {
    const bytes = x => typeof x === "string" ? fetch(x).then(r => r.arrayBuffer()) : x
    const [code, bundle] = await Promise.all([bytes(wasm), bytes(modules)])
    const vm = await Hotel.load(code)
    vm.putBundle(new Uint8Array(bundle))
    for (const [path, data] of Object.entries(files)) vm.putFile(path, data)
    vm.boot(args)
    return vm
  }

  constructor(exports) {
    this.x = exports
    this.encoder = new TextEncoder()
    this.decoder = new TextDecoder()
    this.waiting = new Map() // request id -> resolve
    this.timer = null
    this.scheduled = false
    this.done = false
    this.onoutput = text => console.log(text)
    this.ondone = result => {}
  }

  // copy bytes into wasm memory, for a call that takes them over
  put(bytes) {
    if (typeof bytes === "string") bytes = this.encoder.encode(bytes)
    const ptr = this.x.hotel_alloc(bytes.length)
    new Uint8Array(this.x.memory.buffer, ptr, bytes.length).set(bytes)
    return [ptr, bytes.length]
  }
  out(len = this.x.hotel_out_len()) {
    return new Uint8Array(this.x.memory.buffer, this.x.hotel_out_ptr(), len).slice()
  }

  // files packed by build.sh: per file u32 path length, path, u32 data length, data
  putBundle(bytes) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
    let at = 0
    while (at < bytes.length) {
      const plen = view.getUint32(at, true)
      const path = this.decoder.decode(bytes.subarray(at + 4, at + 4 + plen))
      at += 4 + plen
      const dlen = view.getUint32(at, true)
      this.putFile(path, bytes.subarray(at + 4, at + 4 + dlen))
      at += 4 + dlen
    }
  }

  putFile(path, bytes) { this.x.hotel_put_file(...this.put(path), ...this.put(bytes)) }
  getFile(path) { return this.x.hotel_get_file(...this.put(path)) < 0 ? null : this.out() }

  boot(args = []) {
    if (this.x.hotel_boot(...this.put(args.join("\n"))) < 0) throw new Error(this.decoder.decode(this.out()))
    this.wake()
  }

  // ask the script something; the promise resolves with its reply (text)
  request(url, body = "") {
    const id = this.x.hotel_request(...this.put(url), ...this.put(body))
    if (id < 0) return Promise.reject(new Error("the hotel VM is not running"))
    const p = new Promise(resolve => this.waiting.set(id, resolve))
    this.wake()
    return p
  }

  // run again soon
  wake() {
    if (this.timer !== null) { clearTimeout(this.timer); this.timer = null }
    if (this.scheduled || this.done) return
    this.scheduled = true
    setTimeout(() => { this.scheduled = false; this.step() }, 0)
  }

  step() {
    const state = this.x.hotel_run(SLICE)
    this.flush()
    if (state === 2) {
      this.done = true
      this.x.hotel_result()
      this.ondone(this.decoder.decode(this.out()))
      return
    }
    if (state === 0) return this.wake()
    const next = this.x.hotel_next_timer()
    if (next >= 0) this.timer = setTimeout(() => { this.timer = null; this.step() }, next)
  }

  // pass on what was printed and the replies
  flush() {
    const n = this.x.hotel_take_output()
    if (n) this.onoutput(this.decoder.decode(this.out(n)))
    const count = this.x.hotel_take_replies()
    if (!count) return
    const buf = this.out()
    const view = new DataView(buf.buffer)
    let at = 0
    for (let i = 0; i < count; i++) {
      const id = view.getUint32(at, true), len = view.getUint32(at + 4, true)
      const text = this.decoder.decode(buf.subarray(at + 8, at + 8 + len))
      at += 8 + len
      const resolve = this.waiting.get(id)
      this.waiting.delete(id)
      if (resolve) resolve(text)
    }
  }
}

if (typeof module !== "undefined") module.exports = { Hotel }
else globalThis.Hotel = Hotel
