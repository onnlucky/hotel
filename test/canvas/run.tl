# Compares what a Canvas of the native tl draws with what a browser drew:
#
#   ./tl test/canvas/run.tl [name...]
#
# test/canvas/ref has the pictures of a browser, serve.tl makes them. The pictures of tl and where
# they differ are left in target/canvas. Edges differ a little, as they do between browsers: a scene
# fails when more of its pixels differ than LIMIT (or its own), see pictures.tl.

io.chdir(".") # (sets Task.locals.cwd)
HERE = (
    file, fn, line = Task.stacktrace.get(1)
    cwd = Task.locals.cwd
    { file.startsWith("/") }: dirname(file)
    {                      }: dirname("$cwd/$file")
)
OUT = "$HERE/../../target/canvas"
LIMIT = 1
# blends draws nothing but small circles, and Chrome's own renderer cuts a bit off their edges. Text
# is outlines with the system's smoothing in a browser, which tl only comes close to (font.rs).
LIMITS = [blends=4, text=9, "text-align"=3.5, "text-more"=3.5]
# the fonts are those of the system the browser ran on
FONTS = system.platform == "macos"

io.mkdir(OUT, parents=true)
failed = List.mutable
scenes.scenes.each: scene ->
    name = scene[1]
    if args.size > 0 and not args.toList.find(name): continue
    c = Canvas.new(scenes.W, scenes.H)
    scene[2](c)
    file = "$OUT/$name.png"
    c.getImageData(0, 0, scenes.W, scenes.H).writePNG(file)
    ref = "$HERE/ref/$name.png"
    if not io.Path(ref).isFile: print "$name: no picture in ref"; continue
    if name.startsWith("text") and not FONTS: print "$name: skipped, other fonts"; continue
    d = pictures.compare(pictures.readPNG(file), pictures.readPNG(ref), "$OUT/$name-diff.png")
    ok = d.off <= LIMITS.get(name, LIMIT)
    if not ok: failed.add(name)
    mark = { ok }: "ok  "
           {    }: "FAIL"
    print "$mark $name: $(d.off)% off, mean $(d.mean), max $(d.max)"

# the live editor shows a canvas as it was after some of its commands
if args.size == 0:
    c = Canvas.new(4, 4)
    c.fillStyle = "#ff0000"; c.fillRect(0, 0, 4, 4)
    c.fillStyle = "#0000ff"; c.fillRect(0, 0, 4, 4)
    pixel = img -> (img.writePNG("$OUT/upto.png"); pictures.readPNG("$OUT/upto.png")[3][1:4])
    assert pixel(_canvas_image(c, 2)) == Bytes(255, 0, 0, 255), "upto 2 is red"
    assert pixel(_canvas_image(c, 4)) == Bytes(0, 0, 255, 255), "upto 4 is blue"
    assert pixel(_canvas_image(c)) == Bytes(0, 0, 255, 255), "now is blue"

if args.size == 0 and io.Path("$HERE/ref/reads.json").isFile:
    theirs = json.parse(io.File("$HERE/ref/reads.json").readString)
    ours = json.parse(json.toString(scenes.reads()))
    ours.each: read, i ->
        name = read[1]
        if name.startsWith("text") and not FONTS: continue
        by = { name.startsWith("text") }: 1.01
             {                         }: 0.001
        if theirs[i][1] == name and pictures.near(read[2], theirs[i][2], by): continue
        failed.add(name)
        print "FAIL $name:\n  tl      $(read[2])\n  browser $(theirs[i][2])"

if not failed.isEmpty: throw "$(failed.size) differ from the browser: $(failed.join(", "))"
print "PASS: canvas"
