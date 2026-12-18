# Build the browser editor and the website into rustvm/target/web:
#   hotel.wasm       the hotel VM in wasm (rustvm/wasm) with all modules in a "hotel.modules" section
#   hotel.js         one self-contained JS bundle (Hotel VM host + CodeMirror 6 + live editor)
#   hotel.css        one scoped stylesheet for full-page and embedded editors
#   index.html       the full-page live editor
#   *.html           rendered from website/*.md via modules/markdown.tl + dom.tl
#   hotel.html       single-file offline standalone editor (skipped if HOTEL_WEB_QUICK=1)
#
# Usage:
#   ./tl rustvm/web/build.tl                 full build
#   ./tl rustvm/web/build.tl --website-only  only re-render website/*.md

io.chdir(".")
WEB = (
    file, fn, line = Task.stacktrace.get(1)
    cwd = Task.locals.cwd
    cwd = { cwd.endsWith("/.") }: cwd[:-3]
          {                    }: cwd
    { file.startsWith("/") }: dirname(file)
    {                      }: dirname("$cwd/$file")
)
HOTEL = dirname(dirname(WEB))
OUT = "$HOTEL/rustvm/target/web"
VENDOR = "$HOTEL/rustvm/target/web-vendor"
TL = "$HOTEL/tl"

websiteOnly = args.find("--website-only") != null
quick = io.getenv("HOTEL_WEB_QUICK") != null and io.getenv("HOTEL_WEB_QUICK") != ""
verOut, verCode = io.shell("git rev-parse --short HEAD", dir=HOTEL, allowerror=true)
VER = { verCode == 0 }: verOut.trim
      {              }: ""
Q = { VER != "" }: "?v=$VER"
    {           }: ""

io.mkdir(OUT, parents=true)

# unsigned 32-bit little endian
u32le = n -> Bytes(n & 0xFF, (n >> 8) & 0xFF, (n >> 16) & 0xFF, (n >> 24) & 0xFF)

# unsigned LEB128 for WebAssembly section lengths
uleb128 = n ->
    out = Bytes.mutable
    var $v = n
    loop:
        b = $v & 0x7F
        $v = $v >> 7
        if $v > 0: out.add(b | 0x80)
        else:
            out.add(b)
            return out.toBytes

# build wasm + modules + hotel.js + hotel.css + index.html
if not websiteOnly:
    # 1. cargo build wasm (prefer rustup's cargo which has wasm32-unknown-unknown)
    home = io.getenv("HOME") or ""
    cargo = { io.Path("$home/.cargo/bin/cargo").isFile }: "$home/.cargo/bin/cargo"
            { io.Path("/opt/homebrew/opt/rustup/bin/cargo").isFile }: "/opt/homebrew/opt/rustup/bin/cargo"
            { }: "cargo"
    cargoDir = dirname(cargo)
    pathEnv = { cargoDir != "" and cargoDir != "." }: "$cargoDir:$(io.getenv("PATH") or "")"
              {                                    }: (io.getenv("PATH") or "")
    io.shell('PATH="$0" "$1" build --release --target wasm32-unknown-unknown', pathEnv, cargo, dir="$HOTEL/rustvm/wasm")

    # 2. compile modules/live/server.tl ahead of time into a temp directory
    tmp = io.shell("mktemp -d").trim
    io.File("$tmp/server.tl").write(io.File("$HOTEL/modules/live/server.tl").read)
    outCompile, code = io.shell('TL_MODULE_PATH="$0" "$1" "$2" server.tl', "$HOTEL/modules", TL, "$HOTEL/tlcompiler", dir=tmp, allowerror=true)
    if code != 0:
        io.shell('rm -rf "$0"', tmp, allowerror=true)
        throw "modules/live/server.tl failed to compile:\n$outCompile"

    # 3. pack modules + server.tlb into a "hotel.modules" WASM custom section on hotel.wasm
    files = List.mutable
    modNames = List.mutable
    io.Dir("$HOTEL/modules").each: name ->
        if name.endsWith(".tlb") or name.endsWith(".tl") or name.endsWith(".txt"): modNames.add(name)
    modNames.sort.each: name -> files.add(["/modules/$name", "$HOTEL/modules/$name"])

    liveNames = List.mutable
    io.Dir("$HOTEL/modules/live").each: name ->
        if name.endsWith(".tl"): liveNames.add(name)
    liveNames.sort.each: name -> files.add(["/modules/live/$name", "$HOTEL/modules/live/$name"])
    files.add(["/modules/live/server.tlb", "$tmp/server.tlb"])

    bundle = Bytes.mutable
    files.each: pair ->
        pbytes = pair[1].bytes
        data = io.File(pair[2]).read or Bytes()
        bundle.add(u32le(pbytes.size), pbytes, u32le(data.size), data)
    io.shell('rm -rf "$0"', tmp, allowerror=true)

    bundleBytes = bundle.toBytes
    secName = "hotel.modules".bytes
    payload = Bytes.mutable(uleb128(secName.size), secName, bundleBytes).toBytes
    section = Bytes.mutable(0x00, uleb128(payload.size), payload).toBytes

    wasmIn = io.File("$HOTEL/rustvm/wasm/target/wasm32-unknown-unknown/release/hotel_wasm.wasm").read
    if not wasmIn.startsWith(Bytes(0x00, "asm")): throw "invalid wasm header"
    io.File("$OUT/hotel.wasm").write(wasmIn, section)
    print "hotel.wasm: $(wasmIn.size) + $(bundleBytes.size) modules ($(files.size) files) = $(wasmIn.size + section.size) bytes"

    # remove legacy split artifacts if present
    ["edits.js", "graphics.js", "modules.bin"].each: f ->
        p = io.Path("$OUT/$f")
        if p.exists: p.unlink

    # 4. one CSS file + one JS bundle
    io.File("$OUT/hotel.css").write(io.File("$HOTEL/modules/live/editor.css").read)
    bundleOut = io.shell('TL_MODULE_PATH="$0" "$1" "$2" "$3" "$4" "$5" "$6"',
        "$HOTEL/modules", TL, "$WEB/bundle.tl", HOTEL, VENDOR, "$OUT/hotel.js", VER)
    print bundleOut.trim

    # 5. full-page live editor
    indexHtml = """
        <!doctype html>
        <html lang="en">
        <head>
        <meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <title>hotel</title>
        <link rel="stylesheet" href="hotel.css$Q">
        </head>
        <body class="hotel-page">
        <header>
          <h1>hotel</h1>
          <div class="hotel-where"><span class="hotel-file"></span><span class="hotel-stats">starting</span></div>
          <span class="hotel-status"></span>
          <button class="hotel-upgrade" hidden aria-label="save and reload the editor">↻</button>
          <button class="hotel-commands" title="all commands and their keys (Cmd/Ctrl-K)">Commands</button>
          <button class="hotel-restart" title="run the whole script from scratch, reading files and drawing random numbers fresh">Re-run</button>
          <button class="hotel-save" title="save (Cmd/Ctrl-S)">Save</button>
          <a href="embed.html" target="_blank" rel="noopener" title="embed live hotel editors on any page">Embed</a>
          <a href="reference.html" target="_blank" rel="noopener" title="hotel language reference">Reference</a>
          <a href="https://github.com/onnlucky/hotel" target="_blank" rel="noopener" title="hotel on GitHub">GitHub</a>
        </header>
        <div class="hotel-editor">
          <div class="hotel-stopbar" hidden></div>
          <div class="hotel-cm"></div>
        </div>
        <script>window.HOTEL_WASM = true</script>
        <script src="hotel.js$Q"></script>
        <script>Hotel.page()</script>
        </body>
        </html>
        """ + "\n"
    io.File("$OUT/index.html").write(indexHtml)

# 6. build website/*.md -> rustvm/target/web/*.html
siteBuild = "$HOTEL/website/build.tl"
if io.Path(siteBuild).isFile:
    siteOut = io.shell('TL_MODULE_PATH="$0" "$1" "$2" "$3" "$4"', "$HOTEL/modules", TL, siteBuild, OUT, VER)
    if siteOut.trim != "": print siteOut.trim

# 7. single-file offline standalone editor (hotel.html)
if not websiteOnly and not quick:
    singleOut = io.shell('TL_MODULE_PATH="$0" "$1" "$2" "$3"', "$HOTEL/modules", TL, "$WEB/single.tl", OUT)
    print singleOut.trim
