# Writes hotel.html: the browser build in rustvm/target/web (see build.tl) as one self-contained
# HTML file that needs no server and nothing from the network: hotel.css, hotel.js, and hotel.wasm
# (which already contains modules.bin) gzipped in base64 and unpacked by the browser.
#
#   ./tl rustvm/web/single.tl <build_dir>

OUT = args[1]

var $page = io.File("$OUT/index.html").readString

cssMatch = Regex('<link rel="stylesheet" href="hotel\\.css(\\?[^"]*)?">').match($page)
if not cssMatch: throw "missing hotel.css link tag in $OUT/index.html"
css = io.File("$OUT/hotel.css").readString
$page = $page.replace(cssMatch.main, "<style>\n$css\n</style>")

jsMatch = Regex('<script src="hotel\\.js(\\?[^"]*)?"></script>').match($page)
if not jsMatch: throw "missing hotel.js script tag in $OUT/index.html"
js = io.File("$OUT/hotel.js").readString.replace("</script", "<\\/script").replace("</SCRIPT", "<\\/SCRIPT")
$page = $page.replace(jsMatch.main, "<script>\n$js\n</script>")

wasmB64 = io.shell('gzip -9 -c "$0" | base64', "$OUT/hotel.wasm").replace("\n", "").replace("\r", "")
embedded = """
    <script>
    Hotel.embedded = (() => {
      const unpack = b64 => fetch("data:application/octet-stream;base64," + b64)
        .then(r => new Response(r.body.pipeThrough(new DecompressionStream("gzip"))).arrayBuffer())
      return { wasm: unpack("$wasmB64") }
    })()
    </script>
    """

bootTag = "<script>Hotel.page()</script>"
if not $page.find(bootTag): throw "missing $bootTag in $OUT/index.html"
$page = $page.replace(bootTag, "$embedded\n$bootTag")

dest = "$OUT/hotel.html"
io.File(dest).write($page)
print "hotel.html: $($page.byteSize) bytes"
