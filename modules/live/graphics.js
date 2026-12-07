// Draws a hotel Graphics on a canvas: the drawing as Graphics.toJSON gives it, {width, height, ops,
// images}. Used by the live editor (index.html) and by the pages Graphics.writeHTML writes, so it is
// a plain script that defines one global, hotelGraphics.
//
// The operations are those of gtl's Graphics (cairo): one color for fill and stroke, fill and stroke
// start a new path unless asked to keep it, fillText draws at the current point, text adds text to
// the path. What a canvas does differently is done here: the current point is tracked, resetClip
// undoes the clips made since the last save (a canvas cannot drop a clip), text in a path is drawn
// when the path is filled or stroked.
"use strict"
var hotelGraphics = (function () {
  var OPERATORS = {
    clear: "destination-out", source: "copy", over: "source-over", "in": "source-in",
    out: "source-out", atop: "source-atop", dest_over: "destination-over",
    dest_in: "destination-in", dest_out: "destination-out", dest_atop: "destination-atop",
    xor: "xor", add: "lighter", saturate: "lighter", multiply: "multiply", screen: "screen",
    overlay: "overlay", darken: "darken", lighten: "lighten", color_dodge: "color-dodge",
    color_burn: "color-burn", hard_light: "hard-light", soft_light: "soft-light",
    difference: "difference", exclusion: "exclusion", hsl_hue: "hue",
    hsl_saturation: "saturation", hsl_color: "color", hsl_luminosity: "luminosity",
  }
  var GENERIC_FONTS = { serif: 1, "sans-serif": 1, monospace: 1, cursive: 1, fantasy: 1, "system-ui": 1 }

  // the pixels of an image ({width, height, rgba: base64}) as a canvas, to drawImage
  function imageCanvas(image) {
    var canvas = document.createElement("canvas")
    canvas.width = image.width
    canvas.height = image.height
    var bytes = atob(image.rgba || "")
    var data = new Uint8ClampedArray(image.width * image.height * 4)
    for (var i = 0; i < bytes.length && i < data.length; i++) data[i] = bytes.charCodeAt(i)
    canvas.getContext("2d").putImageData(new ImageData(data, image.width, image.height), 0, 0)
    return canvas
  }

  // a drawing on a canvas of its own size, to drawImage
  function graphicsCanvas(drawing, images) {
    var canvas = document.createElement("canvas")
    canvas.width = drawing.width
    canvas.height = drawing.height
    replay(canvas.getContext("2d"), drawing.ops, images)
    return canvas
  }

  function rgba(c) {
    return "rgba(" + Math.round(c[0] * 255) + "," + Math.round(c[1] * 255) + "," +
      Math.round(c[2] * 255) + "," + c[3] + ")"
  }

  function fontOf(name, size, italic, bold) {
    var family = GENERIC_FONTS[name] ? name : JSON.stringify(String(name))
    return (italic ? "italic " : "") + (bold ? "bold " : "") + size + "px " + family
  }

  // draw ops on ctx; images: the images they use, as canvases (made when first used)
  function replay(ctx, ops, images) {
    var levels = [{ clips: 0, rule: "nonzero", draw: true }] // a level per save: clips made in it
    var level = levels[0]
    var cx = null, cy = null, sx = null, sy = null           // current point, start of the subpath
    var texts = []                                           // text in the path (see the text op)
    ctx.save()
    var at = function (x, y) { cx = x; cy = y }
    var newPath = function () { ctx.beginPath(); cx = cy = sx = sy = null; texts = [] }
    var paintTexts = function (stroke) {
      if (!texts.length) return
      ctx.save()
      for (var i = 0; i < texts.length; i++) {
        var t = texts[i]
        ctx.setTransform(t.transform)
        ctx.font = t.font
        if (stroke) ctx.strokeText(t.text, t.x, t.y); else ctx.fillText(t.text, t.x, t.y)
      }
      ctx.restore()
    }
    for (var n = 0; n < ops.length; n++) {
      var op = ops[n], a = op
      switch (op[0]) {
        case "save":
          ctx.save()
          level = { clips: 0, rule: level.rule, draw: level.draw }
          levels.push(level)
          break
        case "restore":
          if (levels.length <= 1) break
          for (var i = 0; i <= level.clips; i++) ctx.restore()
          levels.pop()
          level = levels[levels.length - 1]
          break
        case "resetClip": {
          // a canvas only drops a clip by restoring: keep the rest of the state across that
          var keep = {
            transform: ctx.getTransform(), fillStyle: ctx.fillStyle, strokeStyle: ctx.strokeStyle,
            lineWidth: ctx.lineWidth, lineCap: ctx.lineCap, lineJoin: ctx.lineJoin,
            miterLimit: ctx.miterLimit, font: ctx.font, op: ctx.globalCompositeOperation,
          }
          for (var i = 0; i < level.clips; i++) ctx.restore()
          level.clips = 0
          ctx.setTransform(keep.transform)
          ctx.fillStyle = keep.fillStyle; ctx.strokeStyle = keep.strokeStyle
          ctx.lineWidth = keep.lineWidth; ctx.lineCap = keep.lineCap; ctx.lineJoin = keep.lineJoin
          ctx.miterLimit = keep.miterLimit; ctx.font = keep.font; ctx.globalCompositeOperation = keep.op
          break
        }
        case "clip":
          ctx.save()
          level.clips += 1
          ctx.clip(level.rule)
          if (!a[1]) newPath()
          break
        case "setOperator":
          level.draw = a[1] !== "dest"
          ctx.globalCompositeOperation = OPERATORS[a[1]] || "source-over"
          break
        case "setFillRule": level.rule = a[1] === "even_odd" ? "evenodd" : "nonzero"; break
        case "setLineCap": ctx.lineCap = a[1]; break
        case "setLineJoin": ctx.lineJoin = a[1]; break
        case "setLineWidth": ctx.lineWidth = a[1]; break
        case "setMiterLimit": ctx.miterLimit = a[1]; break
        case "color": ctx.fillStyle = ctx.strokeStyle = rgba(a.slice(1)); break
        case "fill":
          if (level.draw) { ctx.fill(level.rule); paintTexts(false) }
          if (!a[1]) newPath()
          break
        case "stroke":
          if (level.draw) { ctx.stroke(); paintTexts(true) }
          if (!a[1]) newPath()
          break
        case "newPath": newPath(); break
        case "closePath":
          ctx.closePath()
          if (sx !== null) at(sx, sy)
          break
        case "moveTo": ctx.moveTo(a[1], a[2]); at(a[1], a[2]); sx = cx; sy = cy; break
        case "lineTo": ctx.lineTo(a[1], a[2]); if (sx === null) { sx = a[1]; sy = a[2] } at(a[1], a[2]); break
        case "curveTo":
          ctx.bezierCurveTo(a[1], a[2], a[3], a[4], a[5], a[6])
          if (sx === null) { sx = a[1]; sy = a[2] }
          at(a[5], a[6])
          break
        case "moveToRel": case "lineToRel": case "curveToRel": {
          var x0 = cx === null ? 0 : cx, y0 = cy === null ? 0 : cy
          if (op[0] === "moveToRel") { ctx.moveTo(x0 + a[1], y0 + a[2]); at(x0 + a[1], y0 + a[2]); sx = cx; sy = cy }
          else if (op[0] === "lineToRel") { ctx.lineTo(x0 + a[1], y0 + a[2]); at(x0 + a[1], y0 + a[2]) }
          else {
            ctx.bezierCurveTo(x0 + a[1], y0 + a[2], x0 + a[3], y0 + a[4], x0 + a[5], y0 + a[6])
            at(x0 + a[5], y0 + a[6])
          }
          break
        }
        case "arc":
          if (a[3] <= 0) break
          ctx.arc(a[1], a[2], a[3], a[4], a[5], !!a[6])
          at(a[1] + a[3] * Math.cos(a[5]), a[2] + a[3] * Math.sin(a[5]))
          if (sx === null) { sx = a[1] + a[3] * Math.cos(a[4]); sy = a[2] + a[3] * Math.sin(a[4]) }
          break
        case "rectangle": ctx.rect(a[1], a[2], a[3], a[4]); at(a[1], a[2]); sx = cx; sy = cy; break
        case "translate": ctx.translate(a[1], a[2]); break
        case "scale": ctx.scale(a[1], a[2]); break
        case "rotate": ctx.rotate(a[1]); break
        case "setFont": ctx.font = fontOf(a[1], a[2], a[3], a[4]); break
        case "fillText": {
          var x = cx === null ? 0 : cx, y = cy === null ? 0 : cy
          if (level.draw) ctx.fillText(a[1], x, y)
          at(x + ctx.measureText(a[1]).width, y)
          break
        }
        case "text": {
          var x = cx === null ? 0 : cx, y = cy === null ? 0 : cy
          texts.push({ text: a[1], x: x, y: y, font: ctx.font, transform: ctx.getTransform() })
          at(x + ctx.measureText(a[1]).width, y)
          break
        }
        case "image": {
          if (!level.draw) break
          var src = a[1], canvas
          if (src && typeof src.image === "number") {
            canvas = images[src.image]
            if (!(canvas instanceof HTMLCanvasElement)) canvas = images[src.image] = imageCanvas(canvas)
          } else if (src && src.ops) {
            canvas = graphicsCanvas(src, images)
          }
          if (!canvas || a[4] <= 0 || a[5] <= 0 || a[8] <= 0 || a[9] <= 0) break
          ctx.save()
          var smooth = a[10]
          if (smooth === null || smooth === undefined) {
            // by default pixels drawn larger stay sharp, smaller ones are blended
            var m = ctx.getTransform()
            var sxx = Math.hypot(m.a, m.b) * a[4] / a[8], syy = Math.hypot(m.c, m.d) * a[5] / a[9]
            smooth = sxx < 1 || syy < 1
          }
          ctx.imageSmoothingEnabled = !!smooth
          ctx.drawImage(canvas, a[6], a[7], a[8], a[9], a[2], a[3], a[4], a[5])
          ctx.restore()
          break
        }
      }
    }
    for (var i = levels.length - 1; i >= 0; i--) {
      for (var j = 0; j <= levels[i].clips; j++) ctx.restore()
    }
  }

  // draw drawing on canvas, scale times its size (a canvas pixel per drawing pixel at 1), sharp on
  // screens with more pixels per css pixel; sets the canvas size, returns the canvas
  function draw(canvas, drawing, scale) {
    scale = scale || 1
    var ratio = (typeof window !== "undefined" && window.devicePixelRatio) || 1
    canvas.width = Math.max(1, Math.round(drawing.width * scale * ratio))
    canvas.height = Math.max(1, Math.round(drawing.height * scale * ratio))
    canvas.style.width = drawing.width * scale + "px"
    canvas.style.height = drawing.height * scale + "px"
    var ctx = canvas.getContext("2d")
    ctx.setTransform(scale * ratio, 0, 0, scale * ratio, 0, 0)
    replay(ctx, drawing.ops || [], (drawing.images || []).slice())
    return canvas
  }

  // the scale to show a drawing at: as it is when it fits in max by max css pixels, else smaller;
  // a small one (an Image of a few pixels) larger, up to min pixels wide or high
  function fit(drawing, max, min) {
    var big = Math.max(drawing.width, drawing.height)
    if (big > max) return max / big
    if (min && big < min) return Math.max(1, Math.floor(min / big))
    return 1
  }

  return { draw: draw, fit: fit, replay: replay }
})()
if (typeof window !== "undefined") window.hotelGraphics = hotelGraphics
