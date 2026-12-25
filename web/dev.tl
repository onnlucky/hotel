# The live editor in the browser, for working on it: serves the build (target/web, see
# build.sh) and builds it again when a source changes; the page, told which build it is, asks
# dev.json every second and offers to reload when a newer build is ready (the green button), or
# says why a build failed.
#
#   ./tl web/dev.tl [port]      (8018 by default; then open http://localhost:8018)
#
# What it watches: the Rust VM and its wasm crate, the boot files built into it, the modules, the
# editor (modules/live) and the files of web. It builds without hotel.html (the page as one
# file, HOTEL_WEB_QUICK=1), and serves everything uncached, so a reload gets the new build.

io.chdir(".") # (sets Task.locals.cwd)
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
PORT = Number(args.get(1, "8018"))

# [directory, extensions or names, recursive]
WATCH = [
    ["src", [".rs"], true],
    [".", ["Cargo.toml", "build.rs"], false],
    ["wasm/src", [".rs"], true],
    ["wasm", ["Cargo.toml"], false],
    ["src/boot", [".tlb"], false],
    ["modules", [".tl", ".tlb", ".txt"], false],
    ["modules/live", [".tl", ".html", ".js", ".css"], false],
    ["web", [".js", ".tl", ".sh"], false],
    ["web/site", [".md", ".tl", ".css", ".html", ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".avif", ".ico"], true]
]
# build.sh compiles server.tl itself; tl --editor may write this
IGNORE = [|"modules/live/server.tlb"|]

# ---- what changed ----

# file -> [mtime, size, text]: mtime is in whole seconds, so a file changed in the last two seconds
# also has its text (two saves in one second differ in it); else text is null
stamps = ->
    catch: e ->
        # a file that went away while looking, say: the watching goes on
        print "dev: $(try(e.msg, e))"
        Task.sleep(1)
        goto stamps()
    found = Map.mutable
    now = time()
    walk = dir, exts, deep ->
        io.Dir("$HOTEL/$dir").each: name ->
            if name == "." or name == "..": continue
            rel = "$dir/$name"
            st = _Path_stat("$HOTEL/$rel")
            if st.mode & _Stat_IFMT == _Stat_IFDIR:
                if deep: walk(rel, exts, deep)
                continue
            if IGNORE.has(rel) or not exts.any(e -> name.lower.endsWith(e.lower)): continue
            text = { now - st.mtime < 2 }: try(io.File("$HOTEL/$rel").readString, null)
                   {                    }: null
            found[rel] = [st.mtime, st.size, text]
    WATCH.each: w -> if io.Path("$HOTEL/$(w[1])").isDir: walk(w[1], w[2], w[3])
    found

same = a, b -> a[1] == b[1] and a[2] == b[2] and (a[3] == null or b[3] == null or a[3] == b[3])

changed = old, new ->
    files = List.mutable
    new.each: f, s -> if not old.has(f) or not same(old[f], s): files.add(f)
    old.each: f, s -> if not new.has(f): files.add(f)
    files.sort

# ---- building ----

# what dev.json says: the build ready to load, what changed in each build (newest last), and
# whether one is building or failed (error: what the build said last, summary: its line saying error)
var $status = {build=null, state="building", error=null, summary=null, changes=[]}

build = files ->
    $status = Object.set($status, {state="building", error=null, summary=null})
    more = { files.size > 4 }: " …"
           {                }: ""
    shown = files[:4].join(", ") + more
    print "dev: building ($shown)"
    started = time()
    siteOnly = not files.isEmpty and files.all(f -> f.startsWith("web/site/")) and io.Path("$OUT/index.html").isFile
    flag = { siteOnly }: "--website-only"
           {          }: ""
    output, code = io.shell('HOTEL_WEB_QUICK=1 exec "$0" $1', "$WEB/build.sh", flag, allowerror=true)
    if code != 0:
        tail = output.trim.split("\n")[-25:]
        print "dev: build failed\n  " + tail.join("\n  ")
        _, said = tail.reverse.find(l -> l.lower.find("error"))
        $status = Object.set($status, {state="failed", error=tail.join("\n"), summary=(said or tail[-1] or "").trim})
        return
    # the page knows which build it is (and asks dev.json, see index.html)
    id = "$((time() * 1000) // 1)"
    index = io.File("$OUT/index.html")
    tag = "<script>window.HOTEL_WASM = true</script>"
    page = index.readString.split("\n").filter(l -> not l.find("window.HOTEL_BUILD")).join("\n")
    if not page.find(tag): throw "index.html without $tag"
    index.write(page.replace(tag, "$tag\n<script>window.HOTEL_BUILD = \"$id\"</script>"))
    $status = Object.set($status, {build=id, state="ok", changes=($status.changes + [[id, files]])[-50:]})
    print "dev: built $id in $((time() - started).round(1))s"

watch = ->
    var $seen = stamps()
    tryBuild(["(start)"])
    loop:
        Task.sleep(0.3)
        var $now = stamps()
        if changed($seen, $now).isEmpty: continue
        # wait for the edits to settle (an editor saving several files, a git checkout)
        loop:
            Task.sleep(0.3)
            later = stamps()
            if changed($now, later).isEmpty: break
            $now = later
        files = changed($seen, $now)
        $seen = $now
        tryBuild(files)

# a build that throws (not one that fails: that is in $status) says so, and the watching goes on
tryBuild = files ->
    catch: e -> print "dev: $(try(e.msg, e))"
    build(files)

# ---- serving ----

TYPES = [
    html="text/html; charset=utf-8", js="text/javascript; charset=utf-8", css="text/css; charset=utf-8",
    json="application/json", wasm="application/wasm", tl="text/plain; charset=utf-8", txt="text/plain; charset=utf-8",
    png="image/png", jpg="image/jpeg", jpeg="image/jpeg", gif="image/gif",
    svg="image/svg+xml", webp="image/webp", avif="image/avif", ico="image/x-icon"
]

reply = conn, status, type, body ->
    conn.status = status
    conn.setContentType(type)
    conn.setHeader("Cache-Control", "no-store")
    conn.write(body)

serve = conn ->
    path = try(conn.url.path)
    if not path: return # a connection without a request, like a port check
    if path == "/dev.json": return reply(conn, 200, TYPES["json"], json.toString($status))
    name = { path == "/" }: "index.html"
           {             }: path[2:]
    file = "$OUT/$name"
    if name.find("..") or not io.Path(file).isFile: return reply(conn, 404, "text/plain", "not found")
    ext = name.split(".")[-1].lower
    reply(conn, 200, TYPES.get(ext, "application/octet-stream"), io.File(file).read)

io.mkdir(OUT, parents=true)

# One dev.tl per build: two would each write their build into the same index.html, and the page of
# one would always see a newer build in the other. dev.pid says which one runs (pid and port)
PIDFILE = "$OUT/dev.pid"
running = (
    catch: e -> return null
    was = io.File(PIDFILE).readString.trim.split(" ")
    out, code = io.shell('ps -p "$0" -o command=', was[1], allowerror=true)
    { code == 0 and out.find("dev.tl") }: was
)
if running: throw "dev.tl already serves this build (pid $(running[1]), port $(running[2])): stop it first"

# Another server on the port would answer some of the page's requests: localhost is both ::1 and
# 127.0.0.1, and a server listening on one (or on all of IPv6, as `python3 -m http.server`) does not
# keep another from listening on the other. The page then may get its dev.json from that one.
answers = host ->
    catch: e -> return false
    http.get("http://$host:$PORT/")
    true
taken = ["127.0.0.1", "[::1]"].filter(h -> answers(h))
if not taken.isEmpty: throw "port $PORT is in use (on $(taken.join(" and "))): stop that server, or give dev.tl another port"

# dev.json is served from memory, a file of it (dev.py wrote one) would be stale
["dev.json", "dev.json.tmp"].each: f -> if io.Path("$OUT/$f").exists: io.Path("$OUT/$f").unlink
io.File(PIDFILE).write("$(io.pid()) $PORT")

server = http.Server.new(PORT, host="127.0.0.1")
# (no IPv6 loopback: IPv4 only)
server6 = try(http.Server.new(PORT, host="::1"), null)
print "dev: serving target/web at http://localhost:$PORT"
!watch()
if server6: !(server6.serve: conn -> serve(conn))
server.serve: conn -> serve(conn)
