# Bundle the hotel browser runtime + live editor + CodeMirror 6 into one classic JS file (hotel.js).
#
#   ./tl rustvm/web/bundle.tl <hotel_root> <vendor_cache_dir> <out_js> [version]
#
# Reads the pinned CodeMirror import map from modules/live/index.html, fetches any missing builds
# from esm.sh into <vendor_cache_dir>, and bundles all CodeMirror modules (in topological order),
# rustvm/web/hotel.js, modules/live/graphics.js, modules/live/edits.js, and modules/live/editor.js
# into a single self-contained IIFE exposing `Hotel` (with Hotel.upgrade, Hotel.editor, Hotel.page).

HOTEL = args[1]
VENDOR = args[2]
OUT_JS = args[3]
VER = args.get(4, "")

fetchUrl = url ->
    io.shell('curl -fsSL -A "hotel-build" "$0"', url)

# sanitize a package url path into a safe cache filename (matching the existing web-vendor cache)
cacheName = url ->
    part = url.split("esm.sh/")[2]
    out = List.mutable
    part.each: ch ->
        ok = (ch >= "A" and ch <= "Z") or (ch >= "a" and ch <= "z") or (ch >= "0" and ch <= "9") or ch == "." or ch == "@" or ch == "-"
        if ok: out.add(ch)
        else: out.add("_")
    out.join + ".mjs"

# rewrite `{a as b, c}` in an import clause -> `const {a: b, c} = __m["pkg"];`
rewriteNamedImport = specs, pkg ->
    items = List.mutable
    specs.split(",").each: part ->
        p = part.trim
        if p == "": continue
        asAt = p.find(" as ")
        if asAt:
            orig = p[:asAt - 1].trim
            alias = p[asAt + 4:].trim
            items.add("$orig: $alias")
        else:
            items.add(p)
    "const {$(items.join(", "))} = __m[$(json.toString(pkg))];"

# rewrite `{a as b, c}` in an export clause -> `return {b: a, c: c};`
rewriteExport = specs ->
    items = List.mutable
    specs.split(",").each: part ->
        p = part.trim
        if p == "": continue
        asAt = p.find(" as ")
        if asAt:
            localName = p[:asAt - 1].trim
            exported = p[asAt + 4:].trim
            items.add("$exported: $localName")
        else:
            items.add("$p: $p")
    "return {$(items.join(", "))};"

# replace all regex matches in `s` by calling `fn(match)` (or block)
replaceAll = s, re, fn(=null) ->
    cb = args.block or fn
    out = List.mutable
    var $at = 1
    loop:
        if $at > s.size: break
        m = re.match(s[$at:])
        if not m:
            out.add(s[$at:])
            break
        b, e = m.group(0)
        if b > 1: out.add(s[$at : $at + b - 2])
        out.add(cb(m))
        $at += e
    out.join

# find all unique module specifiers imported by an esm.sh vendor file
RE_PROC = Regex('import[ ]+([^ ]+)[ ]+from[ ]*"/node/process\\.mjs";')
RE_NAMED_IMP = Regex('import[ ]*\\{([^}]*)\\}[ ]*from[ ]*"([^"]+)";')
RE_DEF_IMP = Regex('import[ ]+([A-Za-z_$][A-Za-z0-9_$]*)[ ]+from[ ]*"([^"]+)";')
RE_EXPORT = Regex('export[ ]*\\{([^}]*)\\}[ ]*;')
RE_SPEC = Regex('(from|import)[ ]*"([^"]+)"')
RE_SRC_MAP = Regex('//# sourceMappingURL=[^\n]*')

# load import map from modules/live/index.html
indexHtml = io.File("$HOTEL/modules/live/index.html").readString
mapTag = '<script type="importmap">'
mapStart = indexHtml.find(mapTag)
if not mapStart: throw "importmap not found in modules/live/index.html"
mapEnd = indexHtml.find("</script>", mapStart)
mapJson = indexHtml[mapStart + mapTag.size : mapEnd - 1].trim
imports = Object.toMap(json.parse(mapJson).imports)

io.mkdir(VENDOR, parents=true)

# load or fetch every vendored CodeMirror module and record its dependencies
modules = Map.mutable
deps = Map.mutable
importNames = imports.keys

importNames.each: name ->
    url = imports[name]
    cache = "$VENDOR/$(cacheName(url))"
    if not io.Path(cache).isFile:
        stub = fetchUrl(url)
        bm = Regex('export \\* from "(/[^"]+\\.mjs)"').match(stub)
        if not bm: throw "unexpected esm.sh stub for $url"
        fetched = fetchUrl("https://esm.sh$(bm[1])")
        io.File(cache).write(fetched)
    var $code = io.File(cache).readString
    $code = replaceAll($code, RE_PROC): m -> "const $(m[1]) = { env: {} };"
    $code = replaceAll($code, RE_SRC_MAP): m -> ""
    # find dependencies
    dlist = List.mutable
    seen = Set.mutable
    var $at = 1
    loop:
        if $at > $code.size: break
        m = RE_SPEC.match($code[$at:])
        if not m: break
        _, e = m.group(0)
        spec = m[2]
        if not imports.has(spec): throw "$name imports $spec, which is not in the import map"
        if not seen.has(spec):
            seen.add(spec)
            dlist.add(spec)
        $at += e
    modules[name] = $code
    deps[name] = dlist.toList

# topological sort of CodeMirror modules
order = List.mutable
visited = Set.mutable
visit = name ->
    if visited.has(name): return
    visited.add(name)
    deps[name].each: d -> visit(d)
    order.add(name)
importNames.sort.each: name -> visit(name)

convertVendor = name, code ->
    var $s = code
    $s = replaceAll($s, RE_NAMED_IMP): m -> rewriteNamedImport(m[1], m[2])
    $s = replaceAll($s, RE_DEF_IMP): m -> "const $(m[1]) = __m[$(json.toString(m[2]))].default;"
    var $expCount = 0
    $s = replaceAll($s, RE_EXPORT): m ->
        $expCount += 1
        rewriteExport(m[1])
    if $expCount != 1: throw "expected 1 export block in $name, got $($expCount)"
    "__m[$(json.toString(name))] = (() => {\n$($s)\n})();"

RE_ED_IMP = Regex('^import[ ]*\\{([^}]*)\\}[ ]*from[ ]*"([^"]+)";?[ ]*$')
convertEditor = code ->
    lines = code.split("\n")
    out = List.mutable
    lines.each: line ->
        m = RE_ED_IMP.match(line)
        if m: out.add(rewriteNamedImport(m[1], m[2]))
        else if line.startsWith("export async function "): out.add(line[8:])
        else if line.startsWith("export function "): out.add(line[8:])
        else: out.add(line)
    out.join("\n")

hotelJs = io.File("$HOTEL/rustvm/web/hotel.js").readString
graphicsJs = io.File("$HOTEL/modules/live/graphics.js").readString
editsJs = io.File("$HOTEL/modules/live/edits.js").readString
editorJs = convertEditor(io.File("$HOTEL/modules/live/editor.js").readString)

parts = List.mutable(
    "// hotel.js — bundled Hotel WASM runtime + live editor + CodeMirror 6 (generated by rustvm/web/bundle.tl)\n",
    "(function() {\n",
    "'use strict';\n",
    "const __scriptBase = typeof document !== 'undefined' && document.currentScript?.src\n",
    "  ? new URL('./', document.currentScript.src).href\n",
    "  : (typeof location !== 'undefined' ? location.href : undefined);\n",
    "\n// ---- Hotel WASM VM host ----\n",
    "const { Hotel, Canvases } = (() => {\n",
    "const module = undefined;\n",
    hotelJs,
    "\nreturn { Hotel, Canvases };\n",
    "})();\n",
    "if (__scriptBase) Hotel._base = __scriptBase;\n",
    ({ VER != "" }: "Hotel._wasm = $(json.toString("hotel.wasm?v=$VER"));\n"
     {           }: ""),
    "\n// ---- Graphics & text edits ----\n",
    "const hotelGraphics = (() => {\n",
    graphicsJs,
    "\nreturn hotelGraphics;\n",
    "})();\n",
    "const hotelEdits = (() => {\n",
    "const module = undefined;\n",
    editsJs,
    "\nreturn hotelEdits;\n",
    "})();\n",
    "\n// ---- CodeMirror 6 ----\n",
    "const __m = Object.create(null);\n"
)

order.each: name ->
    parts.add(convertVendor(name, modules[name]), "\n")

parts.add(
    "\n// ---- Live editor ----\n",
    "const { mountEditor, upgrade, dedent } = (() => {\n",
    editorJs,
    "\nreturn { mountEditor, upgrade, dedent };\n",
    "})();\n",
    "\n// ---- Public API ----\n",
    "Hotel.mount = mountEditor;\n",
    "Hotel.upgrade = upgrade;\n",
    "Hotel.notebook = (target, opts = {}) => upgrade(target, { shared: true, ...opts });\n",
    "Hotel.dedent = dedent;\n",
    "Hotel.editor = (parent, opts = {}) => mountEditor({ mode: 'embed', parent, ...opts });\n",
    "Hotel.page = (opts = {}) => mountEditor({ mode: 'page', wasm: true, ...opts });\n",
    "Hotel.cm = __m;\n",
    "globalThis.Hotel = Hotel;\n",
    "})();\n"
)

bundle = parts.join
io.File(OUT_JS).write(bundle)
print "hotel.js: $(bundle.byteSize) bytes ($(order.size) CodeMirror modules)"
