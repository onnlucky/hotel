# What is drawn to compare a Canvas of the native tl with a browser's: name -> function that draws on a
# new Canvas of W by H. Names that start with "text" need the fonts of the system the pictures in
# ref/ were made on.

W = 200
H = 150
PI = 3.14159265358979

scenes = List.mutable
scene = name, draw -> scenes.add([name, draw])

# a picture to draw: 4 by 3 pixels, one half transparent
tiles = Image.fromGrid(["rgby", "ykrg", "bhkr"],
    ["r"="red", "g"="#00c040", "b"="blue", "y"="gold", "k"="black", "h"="#ff008080"])
# a photo like one: smooth, 60 by 40
smooth = (
    img = Image.new(60, 40)
    40.times: j -> 60.times: i -> img.set(i - 1, j - 1, i / 60, j / 40, 1 - i * j / 2400, 1)
    img
)
# another canvas to draw
stamp = ->
    s = Canvas.new(40, 40)
    s.fillStyle = "teal"; s.beginPath; s.arc(20, 20, 18, 0, 2 * PI); s.fill
    s.fillStyle = "rgba(255, 255, 0, 0.6)"; s.fillRect(10, 10, 20, 10)
    s

scene("rects", c ->
    c.fillStyle = "tomato"; c.fillRect(10, 10, 60, 40)
    c.fillStyle = "rgba(0, 0, 255, 0.5)"; c.fillRect(40, 30, 60, 40)
    c.fillStyle = "hsl(120, 60%, 40%)"; c.fillRect(110.5, 10.25, 30.5, 40.5)
    c.fillStyle = "#0a08"; c.fillRect(190, 140, -40, -30)
    c.strokeRect(10, 90, 50, 40); c.lineWidth = 3; c.strokeStyle = "navy"; c.strokeRect(80.5, 90.5, 50, 40)
    c.clearRect(20, 20, 10, 10); c.clearRect(45.5, 35.5, 10, 10)
)
scene("lines", c ->
    caps = ["butt", "round", "square"]; joins = ["miter", "round", "bevel"]
    caps.each: cap, i ->
        c.lineWidth = 10; c.lineCap = cap; c.lineJoin = joins[i]; c.strokeStyle = ["#c33", "#3a3", "#33c"][i]
        c.beginPath; c.moveTo(20, i * 40 - 20); c.lineTo(60, i * 40 + 5); c.lineTo(100, i * 40 - 20); c.stroke
        c.lineWidth = i; c.beginPath; c.moveTo(120, i * 40 - 20); c.lineTo(190, i * 40 + 3); c.stroke
    c.lineWidth = 0.5; c.beginPath; c.moveTo(5, 140); c.lineTo(195, 145); c.stroke
    c.lineWidth = 8; c.miterLimit = 1.5; c.lineJoin = "miter"; c.beginPath; c.moveTo(120, 125); c.lineTo(150, 135); c.lineTo(120, 140); c.stroke
)
scene("dashes", c ->
    c.lineWidth = 4; c.setLineDash([12, 6]); c.beginPath; c.moveTo(10, 10); c.lineTo(190, 10); c.stroke
    c.setLineDash([5]); c.lineDashOffset = 3; c.strokeRect(20, 30, 60, 40)
    c.lineCap = "round"; c.setLineDash([0, 9]); c.beginPath; c.arc(140, 60, 35, 0, 2 * PI); c.stroke
    c.lineCap = "butt"; c.setLineDash([20, 4, 4, 4]); c.lineWidth = 2
    c.beginPath; c.moveTo(10, 140); c.bezierCurveTo(60, 60, 120, 180, 190, 110); c.stroke
)
scene("curves", c ->
    c.fillStyle = "purple"; c.beginPath; c.moveTo(10, 60); c.quadraticCurveTo(40, 0, 70, 60); c.bezierCurveTo(60, 90, 20, 30, 10, 60); c.fill
    c.fillStyle = "orange"; c.beginPath; c.arc(110, 40, 30, 0.3, 5); c.fill
    c.beginPath; c.arc(165, 40, 25, 0.3, 5, true); c.stroke
    c.fillStyle = "seagreen"; c.beginPath; c.ellipse(50, 110, 40, 20, 0.5, 0, 2 * PI); c.fill
    c.lineWidth = 4; c.beginPath; c.moveTo(110, 90); c.arcTo(180, 90, 180, 140, 25); c.lineTo(180, 140); c.stroke
    c.beginPath; c.ellipse(130, 120, 20, 12, -0.3, 1, 4); c.closePath; c.stroke
)
scene("arcs", c ->
    # what the angles of an arc mean
    [[0, PI, false], [0, PI, true], [PI, 0, false], [0, 7, false], [0, -7, true], [0, -1, false], [1, 0, true], [0, -2 * PI, false]].each: a, i ->
        c.beginPath; c.arc(((i - 1) % 4) * 48 + 28, ((i - 1) // 4) * 60 + 40, 18, a[1], a[2], a[3]); c.lineWidth = 3; c.stroke
)
scene("roundrects", c ->
    c.fillStyle = "steelblue"; c.beginPath; c.roundRect(10, 10, 80, 50, 12); c.fill
    c.beginPath; c.roundRect(110, 10, 80, 50, [0, 10, 20, 30]); c.stroke
    c.beginPath; c.roundRect(10, 80, 80, 50, [40, 100]); c.fill
    c.beginPath; c.roundRect(190, 130, -80, -50, [{x=30, y=10}, 5]); c.fill
)
scene("fillrules", c ->
    star = cx ->
        c.beginPath
        5.times: i -> c.lineTo(cx + 45 * sin(i * 4 * PI / 5), 60 - 45 * cos(i * 4 * PI / 5))
        c.closePath
    c.fillStyle = "crimson"; star(50); c.fill; star(150); c.fill("evenodd")
    p = Path2D.new; p.rect(20, 115, 160, 25); p.rect(40, 120, 120, 15)
    c.fill(p, "evenodd")
)
scene("svg", c ->
    c.fillStyle = "darkorange"
    c.fill(Path2D("M10 80 C 40 10, 65 10, 95 80 S 150 150, 180 80 z"))
    c.stroke(Path2D("m20,20h30v20h-30zM70 20q15-20 30 0t30 0"))
    c.lineWidth = 3; c.stroke(Path2D("M 20 120 A 25 15 -30 0 1 60 110 a 10 10 0 1 0 30 20 L190 120"))
)
scene("transforms", c ->
    c.translate(50, 40); c.rotate(0.4); c.fillStyle = "olive"; c.fillRect(-25, -15, 50, 30)
    c.scale(2, 0.5); c.lineWidth = 6; c.strokeRect(-20, -30, 40, 60)
    c.setTransform(1, 0.3, -0.5, 1, 140, 30); c.fillStyle = "indigo"; c.fillRect(0, 0, 40, 60)
    c.resetTransform; c.beginPath; c.moveTo(20, 100); c.scale(3, 1); c.lineTo(20, 140); c.lineWidth = 4; c.stroke
    c.setTransform({a=1, b=0, c=0, d=-1, e=100, f=140}); c.fillRect(0, 0, 20, 10)
)
scene("clips", c ->
    c.save; c.beginPath; c.arc(50, 50, 40, 0, 2 * PI); c.clip
    c.fillStyle = "gold"; c.fillRect(0, 0, 100, 60); c.beginPath; c.rect(30, 0, 100, 100); c.clip
    c.fillStyle = "navy"; c.fillRect(0, 40, 100, 100); c.clearRect(40, 30, 10, 40); c.restore
    c.save; c.translate(150, 75); c.rotate(PI / 4); c.beginPath; c.rect(-30, -30, 60, 60); c.clip; c.resetTransform
    c.fillStyle = "green"; c.fillRect(100, 0, 100, 150); c.restore
    c.fillStyle = "gray"; c.fillRect(0, 130, 200, 10)
    c.beginPath; c.clip; c.fillRect(0, 0, 200, 150)
)
scene("linear", c ->
    g = c.createLinearGradient(20, 0, 180, 0); g.addColorStop(0, "red").addColorStop(0.5, "yellow").addColorStop(1, "blue")
    c.fillStyle = g; c.fillRect(0, 0, 200, 45)
    g = c.createLinearGradient(0, 50, 60, 100); g.addColorStop(0.2, "rgba(255, 0, 0, 0)").addColorStop(0.8, "rgba(0, 128, 0, 0.8)").addColorStop(0.8, "black")
    c.fillStyle = g; c.fillRect(0, 50, 90, 60)
    c.strokeStyle = g; c.lineWidth = 12; c.save; c.translate(110, 0); c.strokeRect(10, 60, 60, 40); c.restore
    g = c.createLinearGradient(5, 5, 5, 5); g.addColorStop(0, "red").addColorStop(1, "lime"); c.fillStyle = g; c.fillRect(0, 120, 90, 20)
    g = c.createLinearGradient(0, 0, 1, 1); g.addColorStop(0.3, "teal"); c.globalAlpha = 0.5; c.fillStyle = g; c.fillRect(110, 120, 80, 20)
)
scene("radial", c ->
    g = c.createRadialGradient(50, 50, 0, 50, 50, 45); g.addColorStop(0, "white").addColorStop(1, "darkred")
    c.fillStyle = g; c.fillRect(0, 0, 100, 100)
    g = c.createRadialGradient(130, 40, 5, 150, 50, 40); g.addColorStop(0, "cyan").addColorStop(0.7, "blue").addColorStop(1, "transparent")
    c.fillStyle = g; c.fillRect(100, 0, 100, 100)
    g = c.createRadialGradient(30, 125, 8, 90, 125, 18); g.addColorStop(0, "orange").addColorStop(1, "purple")
    c.fillStyle = g; c.fillRect(0, 100, 200, 50)
)
scene("conic", c ->
    g = c.createConicGradient(0.5, 60, 70); g.addColorStop(0, "red").addColorStop(0.33, "lime").addColorStop(0.66, "blue").addColorStop(1, "red")
    c.fillStyle = g; c.beginPath; c.arc(60, 70, 50, 0, 2 * PI); c.fill
    g = c.createConicGradient(0, 150, 70); g.addColorStop(0, "white").addColorStop(0.25, "black").addColorStop(0.25, "gold").addColorStop(0.9, "teal")
    c.fillStyle = g; c.fillRect(115, 30, 70, 80)
)
scene("images", c ->
    c.drawImage(smooth, 5, 5)
    c.drawImage(smooth, 70, 5, 90, 60)
    c.drawImage(smooth, 5, 75, 30, 20)
    c.drawImage(smooth, 10, 10, 20, 20, 70, 75, 50, 50)
    c.save; c.translate(160, 100); c.rotate(0.5); c.drawImage(smooth, -30, -20); c.restore
    c.globalAlpha = 0.4; c.drawImage(smooth, 5, 105)
)
scene("pixels", c ->
    c.imageSmoothingEnabled = false; c.drawImage(tiles, 10, 10, 80, 60)
    c.imageSmoothingEnabled = true; c.drawImage(tiles, 105, 10, 80, 60)
    c.drawImage(tiles, 1, 0, 2, 2, 10, 80, 60, 60)
    c.imageSmoothingEnabled = false; c.drawImage(tiles, -2, -1, 8, 6, 90, 80, 80, 60)
)
scene("quality", c ->
    c.imageSmoothingQuality = "high"; c.drawImage(tiles, 5, 5, 90, 65); c.drawImage(smooth, 105, 5, 15, 10); c.drawImage(smooth, 130, 5, 7, 5)
    c.imageSmoothingQuality = "medium"; c.drawImage(tiles, 5, 80, 90, 65); c.drawImage(smooth, 105, 80, 15, 10); c.drawImage(smooth, 130, 80, 24, 16)
)
scene("canvases", c ->
    s = stamp(); c.drawImage(s, 5, 5); c.drawImage(s, 60, 5, 80, 60); c.drawImage(c, 0, 0, 100, 60, 90, 80, 100, 60)
)
scene("patterns", c ->
    s = stamp()
    c.fillStyle = c.createPattern(s, "repeat"); c.fillRect(5, 5, 90, 65)
    c.save; c.translate(105, 5); c.fillStyle = c.createPattern(s, "repeat-x"); c.fillRect(0, 0, 90, 65); c.restore
    c.save; c.translate(5, 80); c.fillStyle = c.createPattern(s, "repeat-y"); c.fillRect(0, 0, 90, 65); c.restore
    c.save; c.translate(115, 85); c.scale(0.5, 0.5); c.fillStyle = c.createPattern(s, "no-repeat"); c.fillRect(-10, -10, 90, 65); c.restore
    c.save; c.translate(150, 80); c.rotate(0.3); c.fillStyle = c.createPattern(tiles, "repeat"); c.fillRect(0, 0, 40, 50); c.restore
)
scene("pixeldata", c ->
    c.fillStyle = "#abc"; c.fillRect(0, 0, 200, 150)
    c.putImageData(smooth, 10, 10); c.putImageData(tiles, 80, 10); c.putImageData(smooth, 100, 50, 10, 5, 30, 20); c.putImageData(smooth, -30, 100)
    c.fillStyle = "rgba(200, 30, 60, 0.3)"; c.clearRect(140, 100, 40, 40); c.fillRect(140, 100, 40, 40)
    c.putImageData(c.getImageData(150, 90, 40, 40), 60, 105)
)
BLENDS = ["source-over", "source-in", "source-out", "source-atop", "destination-over", "destination-in", "destination-out",
    "destination-atop", "lighter", "copy", "xor", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn",
    "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity"]
scene("blends", c ->
    BLENDS.each: op, i ->
        x = ((i - 1) % 6) * 33 + 2; y = ((i - 1) // 6) * 30 + 2
        c.save; c.beginPath; c.rect(x, y, 31, 28); c.clip
        c.fillStyle = "rgba(30, 140, 200, 0.8)"; c.fillRect(x, y, 20, 18)
        c.globalCompositeOperation = op; c.fillStyle = "rgba(230, 120, 40, 0.9)"
        c.beginPath; c.arc(x + 18, y + 16, 10, 0, 2 * PI); c.fill; c.restore
)
scene("alpha", c ->
    c.globalAlpha = 0.5; c.fillStyle = "red"; c.fillRect(10, 10, 60, 60); c.fillStyle = "rgba(0, 0, 255, 0.5)"; c.fillRect(40, 40, 60, 60)
    c.lineWidth = 10; c.strokeRect(120, 20, 50, 50); c.globalAlpha = 0.1; 10.times: c.fillRect(120, 90, 50, 50)
)
scene("shadows", c ->
    c.shadowColor = "rgba(0, 0, 0, 0.6)"; c.shadowOffsetX = 6; c.shadowOffsetY = 5; c.fillStyle = "tomato"; c.fillRect(10, 10, 50, 40)
    c.shadowBlur = 8; c.fillRect(90, 10, 50, 40)
    c.shadowBlur = 20; c.shadowColor = "blue"; c.beginPath; c.arc(50, 105, 22, 0, 2 * PI); c.fill
    c.shadowOffsetX = 1000; c.shadowBlur = 4; c.shadowColor = "green"; c.fillRect(-890, 80, 40, 40)
    c.shadowOffsetX = 5; c.lineWidth = 4; c.strokeRect(155, 80, 30, 40)
)
scene("filters", c ->
    s = stamp()
    ["blur(3px)", "grayscale(1)", "sepia(80%)", "invert(1)", "hue-rotate(90deg)", "brightness(1.5)", "contrast(200%)", "saturate(30%)",
        "opacity(40%)", "drop-shadow(4px 4px 2px red)", "blur(1px) invert(100%)", "none"].each: f, i ->
        c.filter = f; c.drawImage(s, ((i - 1) % 4) * 50 + 4, ((i - 1) // 4) * 50 + 4)
)
scene("many", c ->
    # small things, as a chart or a game draws them
    40.times: i ->
        c.fillStyle = "hsl($(i * 9), 70%, 50%)"; c.fillRect(i * 4.75, 60 - 40 * sin(i / 5), 4, 60)
        c.beginPath; c.arc(i * 4.75, 75 + 50 * cos(i / 7), 2.5, 0, 2 * PI); c.fill
    c.beginPath; 100.times: i -> c.lineTo(i * 2, 75 + 60 * sin(i / 6) * (i / 100))
    c.stroke
)
scene("text", c ->
    c.fillText("The quick brown fox (10px)", 5, 12)
    c.font = "16px Arial"; c.fillText("AVATAR To. Wx, Hamburg", 5, 35)
    c.font = "bold 20px Helvetica"; c.fillStyle = "maroon"; c.fillText("Bold & big", 5, 60)
    c.font = "italic 20px Georgia"; c.fillText("Georgia it", 110, 60)
    c.font = "18px 'Courier New'"; c.fillText("mono 0123", 5, 85)
    c.font = "18px Times"; c.fillText("Times gjpq", 110, 85)
    c.font = "40px Verdana"; c.strokeStyle = "navy"; c.strokeText("Stroke", 5, 130)
)
scene("text-align", c ->
    c.font = "14px Arial"; c.beginPath; c.moveTo(100, 0); c.lineTo(100, 100); c.stroke
    ["left", "center", "right", "start", "end"].each: a, i -> c.textAlign = a; c.fillText("align $a", 100, i * 18)
    c.textAlign = "left"; c.font = "13px Arial"; c.beginPath; c.moveTo(0, 125); c.lineTo(200, 125); c.stroke
    ["top", "hanging", "middle", "alphabetic", "ideographic", "bottom"].each: b, i -> c.textBaseline = b; c.fillText("xÁg", i * 32 - 25, 125)
)
scene("text-more", c ->
    c.font = "30px Impact, Arial"; c.save; c.translate(20, 60); c.rotate(-0.3); c.scale(1.5, 1); c.fillText("Rotated", 0, 0); c.restore
    c.font = "15px Arial"; c.letterSpacing = "3px"; c.fillText("letters", 5, 90); c.letterSpacing = "0px"; c.wordSpacing = "10px"; c.fillText("a few words", 90, 90)
    c.wordSpacing = "0px"; c.fillText("much too wide for this", 5, 115, 80)
    g = c.createLinearGradient(100, 0, 200, 0); g.addColorStop(0, "red").addColorStop(1, "blue"); c.fillStyle = g
    c.font = "900 28px Arial"; c.shadowColor = "gray"; c.shadowBlur = 3; c.shadowOffsetX = 2; c.fillText("Grad", 110, 135)
)

# ---- what is read back ----

# name -> value: numbers, text, or an object of numbers
reads = ->
    c = Canvas.new(W, H)
    out = List.mutable
    read = name, v -> out.add([name, v])
    ["tomato", "#ABC", "rgba(10, 20, 30, 0.5)", "rgb(300 0 0)", "hsl(200, 50%, 50%)", "hsla(200, 50%, 50%, 0.33)", "#11223344", "nope", "transparent"].each: s ->
        c.fillStyle = "black"; c.fillStyle = s; read("fillStyle $s", c.fillStyle)
    ["12px Arial", "italic bold 12px/30px Georgia, serif", "700 1.5em 'Times New Roman'", "300 12pt Arial", "nope", "small-caps 9px x", "12px"].each: f ->
        c.font = "10px serif"; c.font = f; read("font $f", c.font)
    c.lineWidth = 3; c.lineWidth = -1; read("lineWidth", c.lineWidth)
    c.lineCap = "round"; c.lineCap = "nope"; read("lineCap", c.lineCap)
    c.globalAlpha = 2; read("globalAlpha", c.globalAlpha)
    c.globalCompositeOperation = "xor"; c.globalCompositeOperation = "nope"; read("gco", c.globalCompositeOperation)
    c.shadowColor = "red"; read("shadowColor", c.shadowColor); read("shadowBlur", c.shadowBlur)
    c.setLineDash([1, 2, 3]); read("getLineDash", c.getLineDash)
    c.save; c.textAlign = "center"; c.restore; read("textAlign", c.textAlign)
    read("defaults", [c.textBaseline, c.direction, c.lineJoin, c.miterLimit, c.imageSmoothingEnabled, c.imageSmoothingQuality, c.filter, c.letterSpacing, c.fontKerning, c.strokeStyle])
    c.translate(10, 20); c.scale(2, 3); c.rotate(0.5); read("getTransform", c.getTransform)
    c.reset; read("reset", c.fillStyle + c.font)
    c.beginPath; c.rect(10, 10, 50, 50); c.rect(20, 20, 20, 20)
    [[15, 15], [30, 30], [10, 10], [60, 30], [70, 30]].each: p ->
        read("isPointInPath $p", c.isPointInPath(p[1], p[2])); read("isPointInPath evenodd $p", c.isPointInPath(p[1], p[2], "evenodd"))
    c.lineWidth = 6; read("isPointInStroke", [c.isPointInStroke(12, 30), c.isPointInStroke(15, 30), c.isPointInStroke(8, 30)])
    p = Path2D.new; p.arc(0, 0, 10, 0, 2 * PI); c.translate(50, 50)
    read("isPointInPath path", [c.isPointInPath(p, 50, 50), c.isPointInPath(p, 5, 5), c.isPointInPath(p, 58, 58)])
    c.reset; c.fillStyle = "rgba(200, 100, 50, 0.5)"; c.fillRect(0, 0, 10, 10)
    read("getImageData", c.getImageData(8, 8, 3, 1).data.read.toList)
    ["10px sans-serif", "20px Arial", "bold 20px Helvetica", "20px Times", "16px Georgia", "13px 'Courier New'", "24px monospace", "20px serif"].each: f ->
        c.font = f
        read("text width $f", c.measureText("Hamburgefons AV To 123").width)
        read("text metrics $f", c.measureText("Ágx"))
    c.font = "20px Arial"; c.textBaseline = "middle"; c.textAlign = "center"; read("text metrics centered", c.measureText("Ágx"))
    out.toList

{scenes=scenes.toList, reads=reads, W=W, H=H}
