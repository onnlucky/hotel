# Build the browser editor and the website into target/web:
#   hotel.wasm       the hotel VM in wasm (wasm) with all modules in a "hotel.modules" section
#   hotel.js         one self-contained JS bundle (Hotel VM host + CodeMirror 6 + live editor)
#   hotel.css        one scoped stylesheet for full-page and embedded editors
#   index.html       the full-page live editor
#   *.html           rendered from web/site/*.md via modules/markdown.tl + dom.tl
#   hotel.html       single-file offline standalone editor (skipped if HOTEL_WEB_QUICK=1)
#
# Usage:
#   ./tl web/build.tl                 full build
#   ./tl web/build.tl --website-only  only re-render web/site/*.md

io.chdir(".")
WEB = (
    file, fn, line = Task.stacktrace.get(1)
    cwd = Task.locals.cwd
    cwd = { cwd.endsWith("/.") }: cwd[:-3]
          {                    }: cwd
    { file.startsWith("/") }: dirname(file)
    {                      }: dirname("$cwd/$file")
)
HOTEL = dirname(WEB)
OUT = "$HOTEL/target/web"
VENDOR = "$HOTEL/target/web-vendor"
TL = "$HOTEL/tl"

websiteOnly = args.find("--website-only") != null
quick = io.getenv("HOTEL_WEB_QUICK") != null and io.getenv("HOTEL_WEB_QUICK") != ""
verOut, verCode = io.shell("git rev-parse --short HEAD", dir=HOTEL, allowerror=true)
VER = { verCode == 0 }: verOut.trim
      {              }: ""
Q = { VER != "" }: "?v=$VER"
    {           }: ""
# what tl says it is, "0.4.0-90-g3efbb54": the page shows it without the commit
VERSION = system.version
SHORT_VERSION = VERSION.split("-g")[1]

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
    io.shell('PATH="$0" "$1" build --release --target wasm32-unknown-unknown', pathEnv, cargo, dir="$HOTEL/wasm")

    # 2. compile modules/live/server.tl ahead of time into a temp directory
    tmp = io.shell("mktemp -d").trim
    io.File("$tmp/server.tl").write(io.File("$HOTEL/modules/live/server.tl").read)
    outCompile, code = io.shell('TL_MODULE_PATH="$0" "$1" "$2" server.tl', "$HOTEL/modules", TL, "$HOTEL/tools/tlcompiler", dir=tmp, allowerror=true)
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

    wasmIn = io.File("$HOTEL/wasm/target/wasm32-unknown-unknown/release/hotel_wasm.wasm").read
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
          <div class="hotel-name"><h1>hotel</h1><span class="hotel-version" title="hotel $VERSION">$SHORT_VERSION</span></div>
          <div class="hotel-where"><span class="hotel-file"></span><span class="hotel-stats">starting</span></div>
          <span class="hotel-status"></span>
          <button class="hotel-upgrade" hidden aria-label="save and reload the editor">↻</button>
          <button class="hotel-commands" title="all commands and their keys (Cmd/Ctrl-K)">Commands</button>
          <button class="hotel-restart" title="run the whole script from scratch, reading files and drawing random numbers fresh">Re-run</button>
          <a href="reference.html" target="_blank" rel="noopener" title="hotel language reference">Reference</a>
          <a class="hotel-github" href="https://github.com/onnlucky/hotel" target="_blank" rel="noopener" title="hotel on GitHub" aria-label="hotel on GitHub"><svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true"><path fill="currentColor" d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg></a>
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

# 6. build web/site/*.md -> target/web/*.html
siteBuild = "$WEB/site/build.tl"
if io.Path(siteBuild).isFile:
    siteOut = io.shell('TL_MODULE_PATH="$0" "$1" "$2" "$3" "$4"', "$HOTEL/modules", TL, siteBuild, OUT, VER)
    if siteOut.trim != "": print siteOut.trim

# 7. single-file offline standalone editor (hotel.html)
if not websiteOnly and not quick:
    singleOut = io.shell('TL_MODULE_PATH="$0" "$1" "$2" "$3"', "$HOTEL/modules", TL, "$WEB/single.tl", OUT)
    print singleOut.trim
