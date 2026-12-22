# Draws the scenes (scenes.tl) and compares pictures: used by run.tl and serve.tl.

u32 = b, at -> b[at] * 0x1000000 + b[at + 1] * 0x10000 + b[at + 2] * 0x100 + b[at + 3]

# the pixels of a PNG as Image.writePNG makes one (rgba, no filters): [width, height, Bytes]
readPNG = file ->
    b = io.File(file).read
    w = u32(b, 17); h = u32(b, 21)
    data = List.mutable
    var at = 9
    while at < b.size:
        n = u32(b, at)
        if b[at + 4:at + 7] == Bytes("IDAT"): data.add(b[at + 8:at + 7 + n])
        at += 12 + n
    raw = zlib.inflate(Bytes(data.toList))
    row = w * 4 + 1
    [w, h, Bytes(0.to(h - 1).map(y -> raw[y * row + 2:y * row + row]))]

# how much two pictures of the same size differ: per pixel the most any channel does (premultiplied,
# from 0 to 255). {max, mean, off}: off is the percentage of pixels that differ more than 24.
# With `out`, a picture of where they do is written there
compare = a, b, out(=null) ->
    if a[1] != b[1] or a[2] != b[2]: throw "sizes differ: $(a[1])x$(a[2]) and $(b[1])x$(b[2])"
    n = a[1] * a[2]
    x = a[3]; y = b[3]
    image = { out }: Image.new(a[1], a[2])
    var most = 0; var sum = 0; var off = 0
    row = a[1] * 4
    a[2].times: j ->
        # most rows and pixels are the same
        s = (j - 1) * row
        if x[s + 1:s + row] == y[s + 1:s + row]: continue
        a[1].times: k ->
            i = s + k * 4 - 3
            if x[i:i + 3] == y[i:i + 3]: continue
            xa = x[i + 3]; ya = y[i + 3]
            d = [(x[i] * xa - y[i] * ya).abs, (x[i + 1] * xa - y[i + 1] * ya).abs, (x[i + 2] * xa - y[i + 2] * ya).abs, (xa - ya).abs * 255].max // 255
            if d == 0: continue
            sum += d
            if d > most: most = d
            if d > 24: off += 1
            if image: image.set(k - 1, j - 1, [d * 4 / 255, 1].min, 0, 0, 1)
    if image: image.writePNG(out)
    {max=most, mean=(sum / n).round(2), off=(off * 100 / n).round(2)}

# whether what tl gave for a read, a, is what a browser gave, b: numbers about so, and tl may have
# more fields
near = a, b, by ->
    { a == b }: true
    { isNumber(a) and isNumber(b) }: (a - b).abs <= by
    { isList(a) and isList(b)     }: a.size == b.size and a.all(e, i -> near(e, b[i], by))
    { isObject(a) and isObject(b) }: Object.keys(b).all(k -> near(try(Object.get(a, k), null), Object.get(b, k), by))
    {                             }: false

{{ readPNG, compare, near }}
