// The JavaScript host of the hotel VM in wasm (wasm): loads hotel.wasm, puts files in its
// file system in memory, boots init and keeps it running without blocking the page: run in slices
// of a few milliseconds, sleep until the next timer or request. Works in a browser and in node.
//
//   const vm = await Hotel.load(wasmBytes)
//   vm.putFile("/modules/init.tlb", bytes) ...
//   vm.boot(["/home/script.tl"])
//   vm.onoutput = text => ...; vm.ondone = result => ...
//   const reply = await vm.request("/run", body)   // a script that serves requests (see host.rs)

const SLICE = 12 // milliseconds the VM runs before the page gets a turn
const FRAME_INTERVAL = 80 // max ms of silent compute before yielding a paint frame

// ---- canvases: a Canvas of hotel draws on a real canvas (see src/natives/canvas.rs) ----

// how commands and values are written, as canvas.rs enc
const CMD = { CALL: 0, SET: 1, RESET: 2, COPY: 3, GET: 4 }
const TAG = { NULL: 0, NUM: 1, STR: 2, BOOL: 3, LIST: 4, IMAGE: 5, PATH: 6, GRADIENT: 7, PATTERN: 8,
              CANVAS: 9, OBJECT: 10, ERROR: 11 }
// what measureText gives
const METRICS = ["width", "actualBoundingBoxLeft", "actualBoundingBoxRight", "actualBoundingBoxAscent",
  "actualBoundingBoxDescent", "fontBoundingBoxAscent", "fontBoundingBoxDescent", "emHeightAscent",
  "emHeightDescent", "hangingBaseline", "alphabeticBaseline", "ideographicBaseline"]

class Canvases {
  constructor() {
    this.map = new Map() // handle -> {canvas, ctx}
    this.next = 1
    this.result = new Uint8Array(0) // of the last read
    this.memory = null
    this.dirty = false
    this.decoder = new TextDecoder()
    this.encoder = new TextEncoder()
  }

  // a canvas element in a page, else an OffscreenCanvas, else none (node)
  static element(width, height) {
    let c = null
    if (typeof document !== "undefined") c = document.createElement("canvas")
    else if (typeof OffscreenCanvas !== "undefined") c = new OffscreenCanvas(width, height)
    if (c) { c.width = width; c.height = height }
    return c
  }

  add(canvas) {
    const id = this.next++
    this.map.set(id, { canvas, ctx: canvas.getContext("2d") })
    return id
  }
  get(handle) { return this.map.get(handle)?.canvas ?? null }

  imports() {
    const bytes = (ptr, len) => new Uint8Array(this.memory.buffer, ptr, len)
    return {
      hotel_canvas_new: (w, h) => { const c = Canvases.element(w, h); return c ? this.add(c) : -1 },
      hotel_canvas_draw: (ptr, len) => this.batch(bytes(ptr, len).slice()),
      hotel_canvas_read: (handle, ptr, len) => {
        this.result = this.read(handle, bytes(ptr, len).slice())
        return this.result.length
      },
      hotel_canvas_take: ptr => bytes(ptr, this.result.length).set(this.result),
      hotel_canvas_release: handle => { this.map.delete(handle) },
    }
  }

  // commands: per command its canvas, its length, the command
  batch(b) {
    if (b.length) this.dirty = true
    const view = new DataView(b.buffer, b.byteOffset, b.byteLength)
    for (let at = 0; at < b.length;) {
      const handle = view.getUint32(at, true), len = view.getUint32(at + 4, true)
      const cmd = b.subarray(at + 8, at + 8 + len)
      at += 8 + len
      try { this.run(handle, cmd) } catch (e) { console.warn("canvas:", e.message) }
    }
  }

  read(handle, cmd) {
    const w = new Writer(this.encoder)
    try { this.encode(w, this.run(handle, cmd)) }
    catch (e) { w.u8(TAG.ERROR); w.str(e.message) }
    return w.bytes()
  }

  run(handle, cmd) {
    const e = this.map.get(handle)
    if (!e) throw new Error("the canvas is gone")
    const r = new Reader(cmd, this.decoder)
    const kind = r.u8(), name = r.str(), argc = r.u8()
    const args = []
    for (let i = 0; i < argc; i++) args.push(this.value(r, e.ctx))
    switch (kind) {
      case CMD.CALL:
        if (name === "drawImage") args[0] = this.drawable(args[0])
        return e.ctx[name](...args)
      case CMD.SET:
        if (name === "width" || name === "height") e.canvas[name] = args[0]
        else e.ctx[name] = args[0]
        return
      case CMD.GET: return e.ctx[name]
      case CMD.RESET: e.canvas.width = args[0]; e.canvas.height = args[1]; return
      case CMD.COPY:
        if (!args[0]) return
        e.canvas.width = args[0].width; e.canvas.height = args[0].height
        e.ctx.drawImage(args[0], 0, 0)
        return
    }
  }

  // an ImageData as something drawImage and createPattern take
  drawable(v) {
    if (typeof ImageData === "undefined" || !(v instanceof ImageData)) return v
    const c = Canvases.element(v.width, v.height)
    c.getContext("2d").putImageData(v, 0, 0)
    return c
  }

  value(r, ctx) {
    switch (r.u8()) {
      case TAG.NULL: return null
      case TAG.NUM: return r.f64()
      case TAG.STR: return r.str()
      case TAG.BOOL: return r.u8() !== 0
      case TAG.LIST: { const n = r.u32(), a = []; for (let i = 0; i < n; i++) a.push(this.value(r, ctx)); return a }
      case TAG.IMAGE: {
        const w = r.u32(), h = r.u32()
        return new ImageData(new Uint8ClampedArray(r.take(w * h * 4)), w, h)
      }
      case TAG.PATH: {
        const n = r.u32()
        let p = null
        for (let i = 0; i < n; i++) {
          const name = r.str(), argc = r.u8(), args = []
          for (let j = 0; j < argc; j++) args.push(this.value(r, ctx))
          if (i === 0 && name === "svg") p = new Path2D(args[0])
          else { p = p ?? new Path2D(); p[name](...args) }
        }
        return p ?? new Path2D()
      }
      case TAG.GRADIENT: {
        const kind = r.str(), n = r.u8(), c = []
        for (let i = 0; i < n; i++) c.push(r.f64())
        const g = kind === "linear" ? ctx.createLinearGradient(...c)
          : kind === "radial" ? ctx.createRadialGradient(...c) : ctx.createConicGradient(...c)
        const stops = r.u32()
        for (let i = 0; i < stops; i++) {
          const offset = r.f64(), color = r.str()
          try { g.addColorStop(offset, color) } catch (e) { console.warn("canvas:", e.message) }
        }
        return g
      }
      case TAG.PATTERN: {
        const source = this.drawable(this.value(r, ctx)), repetition = this.value(r, ctx)
        return source ? ctx.createPattern(source, repetition) : null
      }
      case TAG.CANVAS: return this.get(r.u32())
      case TAG.OBJECT: {
        const n = r.u32(), o = {}
        for (let i = 0; i < n; i++) { const k = r.str(); o[k] = this.value(r, ctx) }
        return o
      }
      default: throw new Error("a canvas command of an unknown kind")
    }
  }

  // what a read gave, for the VM: numbers, text, lists, ImageData, a DOMMatrix or TextMetrics as
  // an object; anything else (a CanvasGradient) as null
  encode(w, v) {
    if (v === null || v === undefined) return w.u8(TAG.NULL)
    switch (typeof v) {
      case "number": w.u8(TAG.NUM); return w.f64(v)
      case "string": w.u8(TAG.STR); return w.str(v)
      case "boolean": w.u8(TAG.BOOL); return w.u8(v ? 1 : 0)
    }
    if (Array.isArray(v)) { w.u8(TAG.LIST); w.u32(v.length); for (const e of v) this.encode(w, e); return }
    if (typeof ImageData !== "undefined" && v instanceof ImageData) {
      w.u8(TAG.IMAGE); w.u32(v.width); w.u32(v.height); return w.raw(new Uint8Array(v.data.buffer, v.data.byteOffset, v.data.byteLength))
    }
    const fields = typeof TextMetrics !== "undefined" && v instanceof TextMetrics ? METRICS.filter(k => typeof v[k] === "number")
      : "a" in v && "f" in v && "is2D" in v ? ["a", "b", "c", "d", "e", "f"] : null
    if (!fields) return w.u8(TAG.NULL)
    w.u8(TAG.OBJECT); w.u32(fields.length)
    for (const k of fields) { w.str(k); this.encode(w, v[k]) }
  }
}

class Reader {
  constructor(b, decoder) { this.b = b; this.view = new DataView(b.buffer, b.byteOffset, b.byteLength); this.at = 0; this.decoder = decoder }
  u8() { return this.b[this.at++] }
  u32() { const v = this.view.getUint32(this.at, true); this.at += 4; return v }
  f64() { const v = this.view.getFloat64(this.at, true); this.at += 8; return v }
  take(n) { const s = this.b.subarray(this.at, this.at + n); this.at += n; return s }
  str() { return this.decoder.decode(this.take(this.u32())) }
}

class Writer {
  constructor(encoder) { this.buf = new Uint8Array(64); this.len = 0; this.encoder = encoder }
  room(n) {
    if (this.len + n <= this.buf.length) return
    const b = new Uint8Array(Math.max(this.buf.length * 2, this.len + n))
    b.set(this.buf.subarray(0, this.len)); this.buf = b
  }
  u8(v) { this.room(1); this.buf[this.len++] = v }
  u32(v) { this.room(4); new DataView(this.buf.buffer).setUint32(this.len, v, true); this.len += 4 }
  f64(v) { this.room(8); new DataView(this.buf.buffer).setFloat64(this.len, v, true); this.len += 8 }
  raw(b) { this.room(b.length); this.buf.set(b, this.len); this.len += b.length }
  str(s) { const b = this.encoder.encode(s); this.u32(b.length); this.raw(b) }
  bytes() { return this.buf.slice(0, this.len) }
}

class Hotel {
  // compile hotel.wasm once per URL (or bytes) and share the compiled WebAssembly.Module across
  // editors on the same page so instantiating additional editors is fast
  static _compiled = new Map()
  static _wasm = "hotel.wasm"
  static _base = typeof document !== "undefined" && document.currentScript?.src
    ? new URL("./", document.currentScript.src).href
    : (typeof location !== "undefined" ? location.href : undefined)

  static resolveUrl(url) {
    return Hotel._base ? new URL(url, Hotel._base).href : url
  }

  static compile(wasm) {
    if (wasm instanceof WebAssembly.Module) return Promise.resolve(wasm)
    const key = typeof wasm === "string" ? Hotel.resolveUrl(wasm) : wasm
    if (!Hotel._compiled.has(key)) {
      const p = typeof wasm === "string"
        ? fetch(key).then(async r => {
            if (!r.ok) throw new Error(`failed to fetch ${key}: ${r.status}`)
            if (WebAssembly.compileStreaming) {
              try { return await WebAssembly.compileStreaming(r.clone()) } catch (e) {}
            }
            return WebAssembly.compile(await r.arrayBuffer())
          })
        : Promise.resolve(wasm).then(b => b instanceof WebAssembly.Module ? b : WebAssembly.compile(b))
      p.catch(() => Hotel._compiled.delete(key))
      Hotel._compiled.set(key, p)
    }
    return Hotel._compiled.get(key)
  }

  static async load(wasm) {
    let memory = null
    const canvases = new Canvases()
    const imports = { env: {
      hotel_now: () => performance.now(),
      hotel_wall: () => Date.now(),
      // getRandomValues fills at most 64k at a time
      hotel_random: (ptr, len) => {
        if (!globalThis.crypto?.getRandomValues) return 0
        for (let at = 0; at < len; at += 65536) globalThis.crypto.getRandomValues(new Uint8Array(memory.buffer, ptr + at, Math.min(65536, len - at)))
        return 1
      },
      hotel_panic: (ptr, len) => console.error("hotel VM panic:", new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len))),
      ...canvases.imports(),
    } }
    const mod = await Hotel.compile(wasm)
    const instance = await WebAssembly.instantiate(mod, imports)
    memory = instance.exports.memory
    canvases.memory = memory
    return new Hotel(instance.exports, canvases)
  }

  // in a page: fetch hotel.wasm (with modules embedded in its "hotel.modules" custom section, or
  // from a separate modules url/buffer), put files in its file system (path -> text or bytes, or a
  // function of the vm giving them, called once the modules are in: vm => vm.getFile(path) copies
  // one), and boot with args. The single-file page (hotel.html) sets Hotel.embedded to its own bytes
  static async start({ wasm = Hotel.embedded?.wasm ?? Hotel._wasm, modules = Hotel.embedded?.modules ?? null,
                       files = {}, args = [] } = {}) {
    const mod = await Hotel.compile(wasm)
    let bundle
    if (modules !== null && modules !== undefined) {
      bundle = typeof modules === "string" ? await fetch(Hotel.resolveUrl(modules)).then(r => r.arrayBuffer()) : await modules
    } else {
      const secs = WebAssembly.Module.customSections(mod, "hotel.modules")
      if (!secs.length) throw new Error("hotel.wasm has no embedded hotel.modules section; pass { modules }")
      bundle = secs[0]
    }
    const vm = await Hotel.load(mod)
    vm.putBundle(new Uint8Array(bundle))
    for (const [path, data] of Object.entries(files)) vm.putFile(path, typeof data === "function" ? data(vm) : data)
    vm.boot(args)
    return vm
  }

  constructor(exports, canvases) {
    this.x = exports
    this.canvases = canvases
    this.encoder = new TextEncoder()
    this.decoder = new TextDecoder()
    this.waiting = new Map() // request id -> resolve
    this.timer = null
    this.raf = null
    this.scheduled = false
    this.done = false
    this.lastFrame = 0
    this.channel = null
    // MessageChannel avoids the 4ms nested setTimeout clamp in browsers; in node prefer setImmediate
    if (typeof setImmediate !== "function" && typeof MessageChannel === "function") {
      this.channel = new MessageChannel()
      this.channel.port1.onmessage = () => { this.scheduled = false; if (!this.done) this.step() }
    }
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

  // the files below root are kept elsewhere: list(path) gives [{name, dir, size}] and read(path) the bytes, or null,
  // for paths relative to root, when a script looks there. Again to forget what they gave
  mount(root, { list, read }) {
    this.mounted = { root, list, read }
    this.x.hotel_mount(...this.put(root))
  }
  _getWanted() {
    if (!this.mounted || !this.x.hotel_wanted()) return
    const { root, list, read } = this.mounted
    for (const line of this.decoder.decode(this.out()).split("\n")) {
      const at = line.indexOf(" "), path = line.slice(at + 1), rel = path.slice(root.length + 1)
      const got = line.slice(0, at) === "names"
        ? list(rel).catch(() => []).then(all => this.x.hotel_put_names(...this.put(path),
            ...this.put(all.map(e => `${e.dir ? "d" : e.size} ${e.name}`).join("\n"))))
        : read(rel).catch(() => null).then(bytes => bytes ? this.putFile(path, bytes) : this.x.hotel_no_file(...this.put(path)))
      got.then(() => this.wake())
    }
  }

  boot(args = []) {
    if (this.x.hotel_boot(...this.put(args.join("\n"))) < 0) throw new Error(this.decoder.decode(this.out()))
    this.wake()
  }

  // ask the script something; the promise resolves with its reply (text)
  request(url, body = "") {
    const id = this.x.hotel_request(...this.put(url), ...this.put(body))
    if (id < 0) return Promise.reject(new Error("the hotel VM is not running"))
    const p = new Promise((resolve, reject) => this.waiting.set(id, { resolve, reject }))
    this.wake()
    return p
  }

  // the canvas a Canvas of the script draws on, by its handle (_canvas_handle), or null
  canvas(handle) { return this.canvases.get(handle) }

  // draw the Canvas with handle on canvas (an element of the page) as it was after its first upto
  // commands (all when upto is null), at its own size; false when there is no such Canvas
  // how many commands the canvas with handle was given, -1 when it is gone
  canvasVersion(handle) { return this.x.hotel_canvas_version(handle) }

  showCanvas(handle, upto, canvas) {
    const dst = this.canvases.add(canvas)
    try { return this.x.hotel_canvas_show(handle, upto ?? -1, dst) === 0 }
    finally { this.canvases.map.delete(dst) }
  }

  stop() {
    this.done = true
    if (this.timer !== null) { clearTimeout(this.timer); this.timer = null }
    if (this.raf !== null) { cancelAnimationFrame(this.raf); this.raf = null }
    if (this.channel) { this.channel.port1.close(); this.channel.port2.close(); this.channel = null }
    for (const w of this.waiting.values()) w.reject(new Error("the hotel VM stopped"))
    this.waiting.clear()
  }

  _now() { return typeof performance !== "undefined" ? performance.now() : Date.now() }

  // schedule step() on the next macrotask with no 4ms timer clamp
  _postStep() {
    if (this.scheduled || this.done) return
    this.scheduled = true
    if (this.channel) this.channel.port2.postMessage(null)
    else if (typeof setImmediate === "function") setImmediate(() => { this.scheduled = false; if (!this.done) this.step() })
    else setTimeout(() => { this.scheduled = false; if (!this.done) this.step() }, 0)
  }

  // run again soon; when paint is true, let the browser paint a frame first
  wake(paint = false) {
    if (this.timer !== null) { clearTimeout(this.timer); this.timer = null }
    if (this.scheduled || this.raf !== null || this.done) return
    const canRaf = paint && typeof requestAnimationFrame === "function" &&
      (typeof document === "undefined" || !document.hidden)
    if (canRaf) {
      // post to macrotask inside rAF so the browser paints this frame before the next slice runs
      this.raf = requestAnimationFrame(() => {
        this.raf = null
        this.lastFrame = this._now()
        this._postStep()
      })
      return
    }
    if (!paint && this.lastFrame === 0) this.lastFrame = this._now()
    this._postStep()
  }

  step() {
    this.canvases.dirty = false
    const state = this.x.hotel_run(SLICE)
    const dirty = this.flush() || this.canvases.dirty
    this._getWanted()
    if (state === 2) {
      this.stop()
      this.x.hotel_result()
      this.ondone(this.decoder.decode(this.out()))
      return
    }
    if (state === 0) {
      const needFrame = dirty || (this._now() - this.lastFrame >= FRAME_INTERVAL)
      return this.wake(needFrame)
    }
    this.lastFrame = 0
    const next = this.x.hotel_next_timer()
    if (next >= 0) this.timer = setTimeout(() => { this.timer = null; this.step() }, next)
  }

  // pass on what was printed and the replies; returns true if anything was flushed
  flush() {
    let any = false
    const n = this.x.hotel_take_output()
    if (n) { any = true; this.onoutput(this.decoder.decode(this.out(n))) }
    const count = this.x.hotel_take_replies()
    if (!count) return any
    any = true
    const buf = this.out()
    const view = new DataView(buf.buffer)
    let at = 0
    for (let i = 0; i < count; i++) {
      const id = view.getUint32(at, true), len = view.getUint32(at + 4, true)
      const text = this.decoder.decode(buf.subarray(at + 8, at + 8 + len))
      at += 8 + len
      const entry = this.waiting.get(id)
      this.waiting.delete(id)
      if (entry) entry.resolve(text)
    }
    return any
  }
}

if (typeof module !== "undefined") module.exports = { Hotel, Canvases }
else globalThis.Hotel = Hotel
