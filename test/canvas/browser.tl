# Run in a browser on the wasm build (page.html): draws the scenes and leaves them in its file system.

s = scenes
s.scenes.each: scene ->
    c = Canvas.new(s.W, s.H)
    scene[2](c)
    c.getImageData(0, 0, s.W, s.H).writePNG("/out/$(scene[1]).png")
io.File("/out/reads.json").write(json.toString(s.reads()))
print "done " + s.scenes.map(e -> e[1]).join(",")
