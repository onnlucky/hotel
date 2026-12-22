# The scenes (scenes.tl) drawn by a browser next to what tl draws:
#
#   ./tl web/build.tl; ./tl test/canvas/serve.tl [port]     then open http://localhost:8019
#
# The page runs the scenes on the wasm build (target/web) and sends the pictures here, which compares
# them. Its button keeps them as the pictures run.tl compares with, in test/canvas/ref.

io.chdir(".") # (sets Task.locals.cwd)
HERE = (
    file, fn, line = Task.stacktrace.get(1)
    cwd = Task.locals.cwd
    { file.startsWith("/") }: dirname(file)
    {                      }: dirname("$cwd/$file")
)
WEB = "$HERE/../../target/web"
OUT = "$HERE/../../target/canvas"
PORT = Number(args.get(1, "8019"))
io.mkdir("$OUT/browser", parents=true)

reply = conn, type, body ->
    conn.setContentType(type)
    conn.setHeader("Cache-Control", "no-store")
    conn.write(body)

NAMES = scenes.scenes.map(s -> s[1]).toSet

serve = conn ->
    path = try(conn.url.path)
    if not path: return
    name = path.split("/")[-1].replace(".png", "")
    { path == "/"                        }: reply(conn, "text/html; charset=utf-8", io.File("$HERE/page.html").read)
    { path == "/hotel.js"                }: reply(conn, "text/javascript", io.File("$WEB/hotel.js").read)
    { path == "/hotel.wasm"              }: reply(conn, "application/wasm", io.File("$WEB/hotel.wasm").read)
    { path == "/scenes.tl"               }: reply(conn, "text/plain", io.File("$HERE/scenes.tl").read)
    { path == "/browser.tl"              }: reply(conn, "text/plain", io.File("$HERE/browser.tl").read)
    { path == "/reads"                   }: io.File("$OUT/browser/reads.json").write(conn.body); reply(conn, "text/plain", "ok")
    { path == "/save"                    }:
        io.mkdir("$HERE/ref", parents=true)
        (NAMES.map(n -> "$n.png").toList + ["reads.json"]).each: f -> io.File("$HERE/ref/$f").write(io.File("$OUT/browser/$f").read)
        reply(conn, "text/plain", "saved $(NAMES.size) pictures")
    { not NAMES.has(name)                }: conn.status = 404; reply(conn, "text/plain", "not found")
    { path.startsWith("/compare/")       }:
        io.File("$OUT/browser/$name.png").write(conn.body)
        _, scene = scenes.scenes.find(s -> s[1] == name)
        c = Canvas.new(scenes.W, scenes.H)
        scene[2](c)
        c.getImageData(0, 0, scenes.W, scenes.H).writePNG("$OUT/$name.png")
        d = pictures.compare(pictures.readPNG("$OUT/$name.png"), pictures.readPNG("$OUT/browser/$name.png"), "$OUT/$name-diff.png")
        reply(conn, "application/json", json.toString(d))
    { path.startsWith("/tl/")            }: reply(conn, "image/png", io.File("$OUT/$name.png").read)
    { path.startsWith("/diff/")          }: reply(conn, "image/png", io.File("$OUT/$name-diff.png").read)

server = http.Server.new(PORT, host="127.0.0.1")
print "http://localhost:$PORT"
server.serve: conn -> serve(conn)
