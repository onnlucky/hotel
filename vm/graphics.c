// author: Onne Gorter, license: MIT (see license.txt)

// Graphics records a drawing as a list of operations; Image holds pixels. See graphics.h.
//
// The methods of Graphics are those of gtl's Graphics (graphics/graphics.c) that draw: an operation
// is a List [name, args...] with its arguments checked and filled in, so whatever draws them
// (modules/live/graphics.js) can take them as they are. Operations are only added, so the number
// of operations tells how the drawing was at some point; a journal only keeps that number, and
// undoing it drops what was added since. Drawing an Image or another Graphics keeps it as it is
// then: an Image shares its pixels until either changes them (copy on write), a Graphics is copied.

#include "platform.h"
#include "graphics.h"

#include "value.h"
#include "string.h"
#include "buffer.h"
#include "journal.h"
#include "hashmap.h"
#include "array.h"
#include "object.h"

#include <math.h>

#define MAX_OPS 1000000          // operations one Graphics may hold
#define MAX_PIXELS (64 * 1024 * 1024) // pixels one Image may hold
#define TAU (3.141592653589793 * 2)

tlKind* tlGraphicsKind;
tlKind* tlImageKind;

struct tlGraphics {
    tlLock lock;
    intptr_t width, height;
    intptr_t size, alloc;
    tlList** ops;
    intptr_t epoch; // see journal.h
};

struct tlImage {
    tlLock lock;
    intptr_t width, height;
    uint8_t* data;   // RGBA, not premultiplied, rows top to bottom: width * height * 4 bytes
    intptr_t shared; // data is also used by a drawing or a journal: copy it before changing it
    intptr_t epoch;  // see journal.h
    intptr_t version; // counts the changes, see tlMutableVersion
};

intptr_t tlGraphicsSize(tlGraphics* g) { return g->size; }
intptr_t tlImageVersion(tlImage* img) { return img->version; }

static tlGraphics* graphicsNew(intptr_t width, intptr_t height) {
    tlGraphics* g = tlAlloc(tlGraphicsKind, sizeof(tlGraphics));
    g->width = width;
    g->height = height;
    g->epoch = tlJournalEpochNow;
    return g;
}

static tlImage* imageNew(intptr_t width, intptr_t height) {
    tlImage* img = tlAlloc(tlImageKind, sizeof(tlImage));
    img->width = width;
    img->height = height;
    img->data = malloc_atomic(width * height * 4);
    memset(img->data, 0, width * height * 4);
    img->epoch = tlJournalEpochNow;
    return img;
}

// ** journal **

static void graphicsRestore(tlJournalEntry* entry) {
    tlGraphics* g = tlGraphicsAs(entry->obj);
    g->size = entry->a;
    g->epoch = entry->epoch;
}

static void imageRestore(tlJournalEntry* entry) {
    tlImage* img = tlImageAs(entry->obj);
    img->data = entry->data;
    img->shared = true;
    img->epoch = entry->epoch;
    img->version += 1;
}

// before changing img: throws (returns false) when the task may not, records it in the journal of
// the task, and copies its pixels when they are shared
static bool imageWritable(tlTask* task, tlImage* img) {
    if (tlJournalRefuses(task, img->epoch)) { tlJournalRefuse(task); return false; }
    img->version += 1;
    intptr_t epoch = img->epoch;
    tlJournal* journal = tlJournalFor(task, &img->epoch);
    if (journal) {
        tlJournalAdd(journal, imageRestore, img, epoch, img->data, 0, 0);
        img->shared = true;
    }
    if (img->shared) {
        intptr_t size = img->width * img->height * 4;
        uint8_t* copy = malloc_atomic(size);
        memcpy(copy, img->data, size);
        img->data = copy;
        img->shared = false;
    }
    return true;
}

// add op to g; null (after throwing) when it may not
static tlHandle graphicsAdd(tlTask* task, tlGraphics* g, tlList* op) {
    if (tlJournalRefuses(task, g->epoch)) return tlJournalRefuse(task);
    if (g->size >= MAX_OPS) TL_THROW("Graphics: more than %d operations", MAX_OPS);
    intptr_t epoch = g->epoch;
    tlJournal* journal = tlJournalFor(task, &g->epoch);
    if (journal) tlJournalAdd(journal, graphicsRestore, g, epoch, null, g->size, 0);
    if (g->size == g->alloc) {
        g->alloc = g->alloc? g->alloc * 2 : 64;
        g->ops = realloc(g->ops, g->alloc * sizeof(tlList*));
        assert(g->ops);
    }
    g->ops[g->size++] = op;
    return g;
}

// ** arguments **

static bool missing(tlHandle v) {
    return !v || v == tlNull || tlUndefinedIs(v);
}

// argument at as a number, def when not given; null after throwing when it is not a number
static tlHandle numArg(tlTask* task, tlArgs* args, int at, tlHandle def, const char* method) {
    tlHandle v = tlArgsGet(args, at);
    if (missing(v)) return def;
    if (tlNumberIs(v)) return v;
    TL_THROW_NORETURN("%s: expected a number, not %s", method, tl_str(v));
    return null;
}

static double clamp01(double d) {
    if (!(d > 0)) return 0; // also NaN
    return d > 1? 1 : d;
}

static int hexDigit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static const struct { const char* name; uint32_t rgba; } colorNames[] = {
    { "transparent", 0x00000000 }, { "black", 0x000000ff }, { "white", 0xffffffff },
    { "red", 0xff0000ff }, { "green", 0x008000ff }, { "lime", 0x00ff00ff }, { "blue", 0x0000ffff },
    { "yellow", 0xffff00ff }, { "cyan", 0x00ffffff }, { "magenta", 0xff00ffff },
    { "gray", 0x808080ff }, { "grey", 0x808080ff }, { "silver", 0xc0c0c0ff },
    { "orange", 0xffa500ff }, { "purple", 0x800080ff }, { "brown", 0xa52a2aff },
    { "pink", 0xffc0cbff }, { "navy", 0x000080ff }, { "teal", 0x008080ff }, { "olive", 0x808000ff },
    { "maroon", 0x800000ff }, { "gold", 0xffd700ff }, { "tomato", 0xff6347ff },
    { "skyblue", 0x87ceebff }, { "darkgreen", 0x006400ff }, { "lightgray", 0xd3d3d3ff },
    { "lightgrey", 0xd3d3d3ff }, { "darkgray", 0xa9a9a9ff }, { "darkgrey", 0xa9a9a9ff },
    { 0, 0 }
};

// a color as text: "#rgb", "#rgba", "#rrggbb", "#rrggbbaa" or a name (colorNames)
static bool parseColorText(const char* s, int len, double rgba[4]) {
    if (len > 0 && s[0] == '#') {
        int n = len - 1;
        int d[8];
        for (int i = 0; i < n && i < 8; i++) if ((d[i] = hexDigit(s[1 + i])) < 0) return false;
        if (n == 3 || n == 4) {
            for (int i = 0; i < 4; i++) rgba[i] = i < n? (d[i] * 17) / 255.0 : 1;
            return true;
        }
        if (n == 6 || n == 8) {
            for (int i = 0; i < 4; i++) rgba[i] = i * 2 < n? (d[i * 2] * 16 + d[i * 2 + 1]) / 255.0 : 1;
            return true;
        }
        return false;
    }
    for (int i = 0; colorNames[i].name; i++) {
        if (strlen(colorNames[i].name) != (size_t)len || strncasecmp(colorNames[i].name, s, len)) continue;
        uint32_t c = colorNames[i].rgba;
        rgba[0] = ((c >> 24) & 0xff) / 255.0;
        rgba[1] = ((c >> 16) & 0xff) / 255.0;
        rgba[2] = ((c >> 8) & 0xff) / 255.0;
        rgba[3] = (c & 0xff) / 255.0;
        return true;
    }
    return false;
}

// one value as a color: a String, or a List of [r, g, b, a=1] from 0 to 1
static bool colorFrom(tlHandle v, double rgba[4]) {
    if (tlStringIs(v)) {
        tlString* s = tlStringAs(v);
        return parseColorText(tlStringData(s), tlStringSize(s), rgba);
    }
    if (tlListIs(v)) {
        tlList* list = tlListAs(v);
        int n = tlListSize(list);
        if (n < 3 || n > 4) return false;
        for (int i = 0; i < 4; i++) {
            tlHandle e = i < n? tlListGet(list, i) : null;
            if (i < n && !tlNumberIs(e)) return false;
            rgba[i] = i < n? clamp01(tl_double(e)) : 1;
        }
        return true;
    }
    return false;
}

// the color in the arguments from at: r, g, b, a=1 (numbers from 0 to 1), [r, g, b, a], "#rrggbb"
// or a name; false after throwing when it is not a color
static bool colorArg(tlTask* task, tlArgs* args, int at, double rgba[4], const char* method) {
    tlHandle v = tlArgsGet(args, at);
    if (!missing(v) && !tlNumberIs(v)) {
        if (colorFrom(v, rgba)) return true;
        TL_THROW_NORETURN("%s: not a color: %s", method, tl_str(v));
        return false;
    }
    for (int i = 0; i < 4; i++) {
        tlHandle e = tlArgsGet(args, at + i);
        if (missing(e)) { rgba[i] = i == 3? 1 : 0; continue; }
        if (!tlNumberIs(e)) {
            TL_THROW_NORETURN("%s: expected a number, not %s", method, tl_str(e));
            return false;
        }
        rgba[i] = clamp01(tl_double(e));
    }
    return true;
}

// a text argument: a String, a Char or a number (its code point), as gtl's fillText takes
static tlString* textArg(tlTask* task, tlArgs* args, int at, const char* method) {
    tlHandle v = tlArgsGet(args, at);
    if (tlStringIs(v)) return tlStringAs(v);
    if (tlCharIs(v) || tlNumberIs(v)) {
        char buf[8];
        int len = 0;
        write_utf8(tl_int(v), buf, &len);
        return tlStringFromCopy(buf, len);
    }
    TL_THROW_NORETURN("%s: expected a String or Char, not %s", method, v? tl_str(v) : "nothing");
    return null;
}

// a name argument (a String or the Graphics constant), one of names; null after throwing
static tlSym nameArg(tlTask* task, tlArgs* args, int at, const char** names, const char* method) {
    tlHandle v = tlArgsGet(args, at);
    if (tlStringIs(v) || tlSymIs_(v)) {
        const char* s = tlSymIs_(v)? tlSymData(tlSymAs_(v)) : tlStringData(tlStringAs(v));
        for (int i = 0; names[i]; i++) {
            if (!strcmp(names[i], s)) return tlSYM(names[i]);
        }
        if (!strcmp(s, "even-odd")) return tlSYM("even_odd"); // gtl's Graphics.even_odd
    }
    char list[512] = "";
    for (int i = 0; names[i]; i++) {
        if (i) strncat(list, ", ", sizeof(list) - strlen(list) - 1);
        strncat(list, names[i], sizeof(list) - strlen(list) - 1);
    }
    TL_THROW_NORETURN("%s: expected one of %s, not %s", method, list, v? tl_str(v) : "nothing");
    return null;
}

static const char* operatorNames[] = {
    "clear", "source", "over", "in", "out", "atop", "dest", "dest_over", "dest_in", "dest_out",
    "dest_atop", "xor", "add", "saturate", "multiply", "screen", "overlay", "darken", "lighten",
    "color_dodge", "color_burn", "hard_light", "soft_light", "difference", "exclusion", "hsl_hue",
    "hsl_saturation", "hsl_color", "hsl_luminosity", 0
};
static const char* fillRuleNames[] = { "winding", "even_odd", 0 };
static const char* lineCapNames[] = { "butt", "round", "square", 0 };
static const char* lineJoinNames[] = { "miter", "round", "bevel", 0 };

// ** Graphics **

#define GRAPHICS_TARGET TL_TARGET(tlGraphics, g)

// an operation of n numbers, defs their defaults
static tlHandle numericOp(tlTask* task, tlArgs* args, tlSym name, int n, const double* defs) {
    GRAPHICS_TARGET;
    tlList* op = tlListNew(1 + n);
    tlListSet_(op, 0, name);
    for (int i = 0; i < n; i++) {
        tlHandle def = defs[i] == (intptr_t)defs[i]? tlINT((intptr_t)defs[i]) : tlFLOAT(defs[i]);
        tlHandle v = numArg(task, args, i, def, tlSymData(name));
        if (!v) return null;
        tlListSet_(op, 1 + i, v);
    }
    return graphicsAdd(task, g, op);
}

#define NUMERIC_OP(fn, name, n, ...) \
static tlHandle fn(tlTask* task, tlArgs* args) { \
    static tlSym s; if (!s) s = tlSYM(name); \
    static const double defs[] = { 0, ##__VA_ARGS__ }; \
    return numericOp(task, args, s, n, defs + 1); \
}

//. object Graphics: a drawing; in the live editor (tl --editor) hovering one shows it. It records
//. what is drawn, it draws nothing itself: #Graphics.writeHTML writes a page that draws it. The same
//. methods as the Graphics of gtl, except those that read back (measureText, fontSize).
//. Coordinates start at 0, 0 top left. Every method returns the Graphics.
//. > g = Graphics.new(200, 100); g.color("tomato"); g.rectangle(10, 10, 50, 50); g.fill

//. save: keep the current state (color, line, font, transform, clip), until #restore
NUMERIC_OP(_save, "save", 0)
//. restore: go back to the state of the last #save
NUMERIC_OP(_restore, "restore", 0)
//. newPath: start a new path, forget the current one
NUMERIC_OP(_newPath, "newPath", 0)
//. closePath: a line back to the start of the current part of the path
NUMERIC_OP(_closePath, "closePath", 0)
//. resetClip: draw everywhere again (see #clip)
NUMERIC_OP(_resetClip, "resetClip", 0)
//. moveTo(x, y): start a new part of the path at x, y
NUMERIC_OP(_moveTo, "moveTo", 2, 0, 0)
//. lineTo(x, y): a line from the current point to x, y
NUMERIC_OP(_lineTo, "lineTo", 2, 0, 0)
//. curveTo(x1, y1, x2, y2, x3, y3): a bezier curve to x3, y3 with control points x1, y1 and x2, y2
NUMERIC_OP(_curveTo, "curveTo", 6, 0, 0, 0, 0, 0, 0)
//. moveToRel(dx, dy): #moveTo relative to the current point
NUMERIC_OP(_moveToRel, "moveToRel", 2, 0, 0)
//. lineToRel(dx, dy): #lineTo relative to the current point
NUMERIC_OP(_lineToRel, "lineToRel", 2, 0, 0)
//. curveToRel(dx1, dy1, dx2, dy2, dx3, dy3): #curveTo relative to the current point
NUMERIC_OP(_curveToRel, "curveToRel", 6, 0, 0, 0, 0, 0, 0)
//. rectangle(x, y, w, h): a rectangle as a part of the path
NUMERIC_OP(_rectangle, "rectangle", 4, 0, 0, 0, 0)
//. translate(x, y): move the origin to x, y
NUMERIC_OP(_translate, "translate", 2, 0, 0)
//. rotate(angle): rotate what is drawn after this by angle (in radians) around the origin
NUMERIC_OP(_rotate, "rotate", 1, 0)
//. setLineWidth(width=2): the width of lines #stroke draws
NUMERIC_OP(_setLineWidth, "setLineWidth", 1, 2)
//. setMiterLimit(limit=10): how far a sharp corner of a line may stick out (see #setLineJoin)
NUMERIC_OP(_setMiterLimit, "setMiterLimit", 1, 10)

//. scale(x, y=x): scale what is drawn after this; scale(10) makes a unit 10 pixels
static tlHandle _scale(tlTask* task, tlArgs* args) {
    tlHandle x = tlArgsGet(args, 0);
    double defs[] = { 1, tlNumberIs(x)? tl_double(x) : 1 };
    return numericOp(task, args, tlSYM("scale"), 2, defs);
}

//. arc(x, y, r, from=0, to=2π, negative=false): a circle or a part of one, around x, y with radius
//. r, from angle from to to (radians, clockwise from the x axis); negative goes the other way
static tlHandle _arc(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    tlList* op = tlListNew(7);
    tlListSet_(op, 0, tlSYM("arc"));
    for (int i = 0; i < 5; i++) {
        tlHandle v = numArg(task, args, i, i == 4? tlFLOAT(TAU) : tlINT(0), "arc");
        if (!v) return null;
        tlListSet_(op, 1 + i, v);
    }
    tlListSet_(op, 6, tlBOOL(tl_bool(tlArgsGet(args, 5))));
    return graphicsAdd(task, g, op);
}

static tlHandle preserveOp(tlTask* task, tlArgs* args, const char* name) {
    GRAPHICS_TARGET;
    return graphicsAdd(task, g, tlListFrom(tlSYM(name), tlBOOL(tl_bool(tlArgsGet(args, 0))), null));
}
//. fill(preserve=false): fill the path with the current color, and start a new path unless preserve
static tlHandle _fill(tlTask* task, tlArgs* args) { return preserveOp(task, args, "fill"); }
//. stroke(preserve=false): draw the lines of the path with the current color and line width (see
//. #setLineWidth), and start a new path unless preserve
static tlHandle _stroke(tlTask* task, tlArgs* args) { return preserveOp(task, args, "stroke"); }
//. clip(preserve=false): from now on only draw inside the path (until #restore or #resetClip), and
//. start a new path unless preserve
static tlHandle _clip(tlTask* task, tlArgs* args) { return preserveOp(task, args, "clip"); }

//. color(r, g, b, a=1): the color to draw with, from 0 to 1; or color([r, g, b, a]), or color("#ff8800"),
//. color("#f80"), color("#ff880080") (with alpha) or a name: color("tomato")
static tlHandle _color(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    double rgba[4];
    if (!colorArg(task, args, 0, rgba, "color")) return null;
    return graphicsAdd(task, g, tlListFrom(tlSYM("color"), tlFLOAT(rgba[0]), tlFLOAT(rgba[1]),
            tlFLOAT(rgba[2]), tlFLOAT(rgba[3]), null));
}

static tlHandle nameOp(tlTask* task, tlArgs* args, const char* name, const char** names) {
    GRAPHICS_TARGET;
    tlSym v = nameArg(task, args, 0, names, name);
    if (!v) return null;
    return graphicsAdd(task, g, tlListFrom(tlSYM(name), v, null));
}
//. setOperator(op): how what is drawn mixes with what is there: Graphics.over (the default),
//. source, clear, in, out, atop, dest_over, xor, add, multiply, screen, darken, lighten, difference, ...
static tlHandle _setOperator(tlTask* task, tlArgs* args) { return nameOp(task, args, "setOperator", operatorNames); }
//. setFillRule(rule): what is inside a path that crosses itself: Graphics.winding (the default) or
//. Graphics.even_odd
static tlHandle _setFillRule(tlTask* task, tlArgs* args) { return nameOp(task, args, "setFillRule", fillRuleNames); }
//. setLineCap(cap): the ends of lines: Graphics.butt (the default), round or square
static tlHandle _setLineCap(tlTask* task, tlArgs* args) { return nameOp(task, args, "setLineCap", lineCapNames); }
//. setLineJoin(join): the corners of lines: Graphics.miter (the default), round or bevel
static tlHandle _setLineJoin(tlTask* task, tlArgs* args) { return nameOp(task, args, "setLineJoin", lineJoinNames); }

//. setFont(name, size=16, italic=false, bold=false): the font #fillText and #text use, like
//. "sans-serif", "serif", "monospace" or "Helvetica"
static tlHandle _setFont(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    tlHandle name = tlArgsGet(args, 0);
    if (missing(name)) name = tlSTR("sans-serif");
    if (!tlStringIs(name)) TL_THROW("setFont: expected a font name, not %s", tl_str(name));
    tlHandle size = numArg(task, args, 1, tlINT(16), "setFont");
    if (!size) return null;
    tlHandle italic = tlArgsGetNamed(args, tlSYM("italic"));
    tlHandle bold = tlArgsGetNamed(args, tlSYM("bold"));
    if (!italic) italic = tlArgsGet(args, 2);
    if (!bold) bold = tlArgsGet(args, 3);
    return graphicsAdd(task, g, tlListFrom(tlSYM("setFont"), name, size,
            tlBOOL(tl_bool(italic)), tlBOOL(tl_bool(bold)), null));
}

//. fillText(text): draw text at the current point (see #moveTo) with the current color and font,
//. the point is where the text starts on its baseline; the current point moves to its end
static tlHandle _fillText(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    tlString* text = textArg(task, args, 0, "fillText");
    if (!text) return null;
    return graphicsAdd(task, g, tlListFrom(tlSYM("fillText"), text, null));
}

//. text(text): text at the current point as a part of the path, to #fill or #stroke
static tlHandle _text(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    tlString* text = textArg(task, args, 0, "text");
    if (!text) return null;
    return graphicsAdd(task, g, tlListFrom(tlSYM("text"), text, null));
}

//. flush: does nothing, for gtl's Graphics
static tlHandle _flush(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    return g;
}

//. width: the width of the drawing, in pixels
static tlHandle _graphics_width(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    return tlINT(g->width);
}

//. height: the height of the drawing, in pixels
static tlHandle _graphics_height(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    return tlINT(g->height);
}

// what an image operation keeps of an Image: its pixels as they are now
static tlImage* imageSnapshot(tlImage* img) {
    tlImage* snap = tlAlloc(tlImageKind, sizeof(tlImage));
    snap->width = img->width;
    snap->height = img->height;
    snap->data = img->data;
    snap->shared = true;
    snap->epoch = tlJournalEpochNow;
    img->shared = true;
    return snap;
}

// what an image operation keeps of a Graphics: a copy of its operations now
static tlGraphics* graphicsSnapshot(tlGraphics* g) {
    tlGraphics* snap = graphicsNew(g->width, g->height);
    snap->size = snap->alloc = g->size;
    if (g->size) {
        snap->ops = malloc(g->size * sizeof(tlList*));
        memcpy(snap->ops, g->ops, g->size * sizeof(tlList*));
    }
    return snap;
}

//. image(image, x=0, y=0, w=image.width, h=image.height, ix=0, iy=0, iw, ih): draw an #Image (or
//. another Graphics) into the rectangle x, y, w, h, scaled to fit; ix, iy, iw, ih is the part of the
//. image to draw, all of it by default. It draws the image as it is now, changing it after does not
//. change this drawing.
//. [opt] smooth: when scaled, blend the pixels; by default only when it is made smaller, so pixels
//. drawn larger stay sharp squares
static tlHandle _image(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    tlHandle src = tlArgsGet(args, 0);
    tlHandle snap;
    intptr_t width, height;
    if (tlImageIs(src)) {
        tlImage* img = tlImageAs(src);
        width = img->width; height = img->height;
        snap = imageSnapshot(img);
    } else if (tlGraphicsIs(src)) {
        tlGraphics* other = tlGraphicsAs(src);
        width = other->width; height = other->height;
        snap = graphicsSnapshot(other);
    } else {
        TL_THROW("image: expected an Image or Graphics, not %s", src? tl_str(src) : "nothing");
    }
    tlList* op = tlListNew(11);
    tlListSet_(op, 0, tlSYM("image"));
    tlListSet_(op, 1, snap);
    tlHandle defs[8] = { tlINT(0), tlINT(0), tlINT(width), tlINT(height), tlINT(0), tlINT(0), null, null };
    for (int i = 0; i < 8; i++) {
        tlHandle def = defs[i];
        if (i == 6) def = tlFLOAT(width - tl_double(tlListGet(op, 6)));
        if (i == 7) def = tlFLOAT(height - tl_double(tlListGet(op, 7)));
        tlHandle v = numArg(task, args, 1 + i, def, "image");
        if (!v) return null;
        tlListSet_(op, 2 + i, v);
    }
    tlHandle smooth = tlArgsGetNamed(args, tlSYM("smooth"));
    tlListSet_(op, 10, missing(smooth)? tlNull : tlBOOL(tl_bool(smooth)));
    return graphicsAdd(task, g, op);
}

// ** writing a drawing as json, for modules/live/graphics.js **

static void writeStr(tlBuffer* buf, const char* s) {
    tlBufferWrite(buf, s, strlen(s));
}

static void writeJsonString(tlBuffer* buf, const char* s, int len) {
    tlBufferWriteByte(buf, '"');
    for (int i = 0; i < len; i++) {
        unsigned char c = s[i];
        if (c == '"' || c == '\\') { tlBufferWriteByte(buf, '\\'); tlBufferWriteByte(buf, c); }
        else if (c == '\n') writeStr(buf, "\\n");
        else if (c < 0x20 || c == 0x7f) { char e[8]; snprintf(e, sizeof(e), "\\u%04x", c); writeStr(buf, e); }
        else tlBufferWriteByte(buf, c);
    }
    tlBufferWriteByte(buf, '"');
}

static void writeNumber(tlBuffer* buf, tlHandle v) {
    char s[40];
    if (tlIntIs(v)) {
        snprintf(s, sizeof(s), "%ld", (long)tl_int(v));
    } else {
        double d = tl_double(v);
        if (!isfinite(d)) d = 0;
        snprintf(s, sizeof(s), "%.10g", d);
    }
    writeStr(buf, s);
}

static void writeBase64(tlBuffer* buf, const uint8_t* data, intptr_t len) {
    static const char* b64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    char* out = tlBufferWriteData(buf, ((len + 2) / 3) * 4);
    intptr_t j = 0;
    for (intptr_t i = 0; i < len; i += 3) {
        uint32_t n = data[i] << 16;
        if (i + 1 < len) n |= data[i + 1] << 8;
        if (i + 2 < len) n |= data[i + 2];
        out[j++] = b64[(n >> 18) & 0x3F];
        out[j++] = b64[(n >> 12) & 0x3F];
        out[j++] = i + 1 < len? b64[(n >> 6) & 0x3F] : '=';
        out[j++] = i + 2 < len? b64[n & 0x3F] : '=';
    }
    tlBufferDidWrite(buf, j);
}

typedef struct {
    tlBuffer* out;
    tlHashMap* seen;  // pixels (by address) -> index in images
    tlArray* images;  // the images the operations use, each its pixels once
} JsonWriter;

static void writeOps(JsonWriter* w, tlGraphics* g, intptr_t upto);

static void writeValue(JsonWriter* w, tlHandle v) {
    tlBuffer* out = w->out;
    if (tlNumberIs(v)) return writeNumber(out, v);
    if (v == tlTrue) return writeStr(out, "true");
    if (v == tlFalse) return writeStr(out, "false");
    if (tlSymIs_(v)) { const char* s = tlSymData(tlSymAs_(v)); return writeJsonString(out, s, strlen(s)); }
    if (tlStringIs(v)) { tlString* s = tlStringAs(v); return writeJsonString(out, tlStringData(s), tlStringSize(s)); }
    if (tlImageIs(v)) {
        tlImage* img = tlImageAs(v);
        tlHandle key = tlINT((intptr_t)img->data >> 3);
        tlHandle at = tlHashMapGet(w->seen, key);
        if (!at) {
            at = tlINT(tlArraySize(w->images));
            tlHashMapSet(w->seen, key, at);
            tlArrayAdd(w->images, img);
        }
        char s[48];
        snprintf(s, sizeof(s), "{\"image\":%ld}", (long)tl_int(at));
        return writeStr(out, s);
    }
    if (tlGraphicsIs(v)) {
        tlGraphics* g = tlGraphicsAs(v);
        char s[80];
        snprintf(s, sizeof(s), "{\"width\":%ld,\"height\":%ld,\"ops\":", (long)g->width, (long)g->height);
        writeStr(out, s);
        writeOps(w, g, g->size);
        return writeStr(out, "}");
    }
    writeStr(out, "null");
}

static void writeOps(JsonWriter* w, tlGraphics* g, intptr_t upto) {
    tlBuffer* out = w->out;
    tlBufferWriteByte(out, '[');
    for (intptr_t i = 0; i < upto && i < g->size; i++) {
        if (i) tlBufferWriteByte(out, ',');
        tlList* op = g->ops[i];
        tlBufferWriteByte(out, '[');
        for (int j = 0; j < tlListSize(op); j++) {
            if (j) tlBufferWriteByte(out, ',');
            writeValue(w, tlListGet(op, j));
        }
        tlBufferWriteByte(out, ']');
    }
    tlBufferWriteByte(out, ']');
}

// {width, height, size, ops, images: [{width, height, rgba: base64}]}; an image operation is
// ["image", {image: n}, x, y, w, h, ix, iy, iw, ih, smooth], or with {width, height, ops} for a
// Graphics drawn into it
static tlString* graphicsJson(tlGraphics* g, intptr_t upto) {
    JsonWriter w = { tlBufferNew(), tlHashMapNew(), tlArrayNew() };
    writeOps(&w, g, upto);
    tlBuffer* res = tlBufferNew();
    char s[120];
    snprintf(s, sizeof(s), "{\"width\":%ld,\"height\":%ld,\"size\":%ld,\"ops\":",
            (long)g->width, (long)g->height, (long)(upto < g->size? upto : g->size));
    writeStr(res, s);
    tlBufferWrite(res, tlBufferData(w.out), tlBufferSize(w.out));
    writeStr(res, ",\"images\":[");
    for (int i = 0; i < tlArraySize(w.images); i++) {
        tlImage* img = tlImageAs(tlArrayGet(w.images, i));
        snprintf(s, sizeof(s), "%s{\"width\":%ld,\"height\":%ld,\"rgba\":\"", i? "," : "",
                (long)img->width, (long)img->height);
        writeStr(res, s);
        writeBase64(res, img->data, img->width * img->height * 4);
        writeStr(res, "\"}");
    }
    writeStr(res, "]}");
    return tlStringFromCopy(tlBufferData(res), tlBufferSize(res));
}

//. toJSON(upto): the drawing as JSON, for drawing it in a browser (modules/live/graphics.js);
//. upto: only the first upto operations, the drawing as it was then
static tlHandle _graphics_toJSON(tlTask* task, tlArgs* args) {
    GRAPHICS_TARGET;
    tlHandle upto = tlArgsGet(args, 0);
    return graphicsJson(g, tlIntIs(upto)? tl_int(upto) : g->size);
}

//. new(width=250, height=width): a new empty drawing (transparent)
static tlHandle _Graphics_new(tlTask* task, tlArgs* args) {
    int width = tl_int_or(tlArgsGet(args, 0), 250);
    int height = tl_int_or(tlArgsGet(args, 1), width);
    if (width <= 0 || height <= 0 || width > 32768 || height > 32768) {
        TL_THROW("Graphics.new: a width and height from 1 to 32768 expected, not %d by %d", width, height);
    }
    return graphicsNew(width, height);
}

static const char* graphicstoString(tlHandle v, char* buf, int size) {
    tlGraphics* g = tlGraphicsAs(v);
    snprintf(buf, size, "<Graphics %ldx%ld>", (long)g->width, (long)g->height);
    return buf;
}

// ** Image **

#define IMAGE_TARGET TL_TARGET(tlImage, img)

static bool imageSizeOk(intptr_t w, intptr_t h) {
    return w > 0 && h > 0 && w <= 32768 && h <= 32768 && w * h <= MAX_PIXELS;
}

static void putPixel(tlImage* img, intptr_t x, intptr_t y, const double rgba[4]) {
    if (x < 0 || y < 0 || x >= img->width || y >= img->height) return;
    uint8_t* p = img->data + (y * img->width + x) * 4;
    for (int i = 0; i < 4; i++) p[i] = (uint8_t)lround(rgba[i] * 255);
}

//. object Image: pixels to set, to draw with #Graphics.image, or to write as a PNG. Coordinates start
//. at 0, 0 top left. In the live editor hovering one shows it.
//. > img = Image.new(3, 2); img.set(0, 0, "red"); img.set(2, 1, 0, 0, 1)

//. width: the width in pixels
static tlHandle _image_width(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    return tlINT(img->width);
}

//. height: the height in pixels
static tlHandle _image_height(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    return tlINT(img->height);
}

//. set(x, y, color): set the pixel at x, y to color: r, g, b, a=1 from 0 to 1, a list [r, g, b, a],
//. "#ff8800", "#f80" or a name ("tomato"), like #Graphics.color; pixels outside the image are ignored
static tlHandle _image_set(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    tlHandle x = tlArgsGet(args, 0), y = tlArgsGet(args, 1);
    if (!tlNumberIs(x) || !tlNumberIs(y)) TL_THROW("set: expected x and y, then a color");
    double rgba[4];
    if (!colorArg(task, args, 2, rgba, "set")) return null;
    if (!imageWritable(task, img)) return null;
    putPixel(img, (intptr_t)floor(tl_double(x)), (intptr_t)floor(tl_double(y)), rgba);
    return img;
}

//. clear(color=transparent): set all pixels to color (see #set)
static tlHandle _image_clear(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    double rgba[4] = { 0, 0, 0, 0 };
    if (!missing(tlArgsGet(args, 0)) && !colorArg(task, args, 0, rgba, "clear")) return null;
    if (!imageWritable(task, img)) return null;
    for (intptr_t y = 0; y < img->height; y++) {
        for (intptr_t x = 0; x < img->width; x++) putPixel(img, x, y, rgba);
    }
    return img;
}

static int formatBytes(const char* format) {
    if (!strcmp(format, "rgba")) return 4;
    if (!strcmp(format, "rgb")) return 3;
    if (!strcmp(format, "gray") || !strcmp(format, "grey")) return 1;
    return 0;
}

// copy w by h pixels in format from data to img at x, y
static void putPixels(tlImage* img, const uint8_t* data, int bpp, intptr_t x0, intptr_t y0, intptr_t w, intptr_t h) {
    for (intptr_t y = 0; y < h; y++) {
        if (y0 + y < 0 || y0 + y >= img->height) continue;
        for (intptr_t x = 0; x < w; x++) {
            if (x0 + x < 0 || x0 + x >= img->width) continue;
            const uint8_t* s = data + (y * w + x) * bpp;
            uint8_t* p = img->data + ((y0 + y) * img->width + x0 + x) * 4;
            if (bpp == 4) { p[0] = s[0]; p[1] = s[1]; p[2] = s[2]; p[3] = s[3]; }
            else if (bpp == 3) { p[0] = s[0]; p[1] = s[1]; p[2] = s[2]; p[3] = 255; }
            else { p[0] = p[1] = p[2] = s[0]; p[3] = 255; }
        }
    }
}

// the bytes of a Buffer, String or Bin argument
static bool bytesArg(tlHandle v, const uint8_t** data, intptr_t* len) {
    if (tlBufferIs(v)) { *data = (const uint8_t*)tlBufferData(tlBufferAs(v)); *len = tlBufferSize(tlBufferAs(v)); return true; }
    if (tlBinIs(v)) { *data = (const uint8_t*)tlBinData(tlBinAs(v)); *len = tlBinSize(tlBinAs(v)); return true; }
    if (tlStringIs(v)) { *data = (const uint8_t*)tlStringData(tlStringAs(v)); *len = tlStringSize(tlStringAs(v)); return true; }
    return false;
}

static const char* formatArg(tlArgs* args) {
    tlHandle f = tlArgsGetNamed(args, tlSYM("format"));
    if (tlSymIs_(f)) return tlSymData(tlSymAs_(f));
    if (tlStringIs(f)) return tlStringData(tlStringAs(f));
    return "rgba";
}

//. put(bytes, x=0, y=0, w=width-x, h): put pixels from bytes (a Buffer) at x, y: w pixels wide, h
//. rows (as many as bytes has); bytes are 8 bits a channel, rows top to bottom
//. [opt] format: "rgba" (the default, 4 bytes a pixel, not premultiplied, like the ImageData of a
//. browser canvas), "rgb" (3 bytes) or "gray" (1 byte)
static tlHandle _image_put(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    const uint8_t* data; intptr_t len;
    if (!bytesArg(tlArgsGet(args, 0), &data, &len)) TL_THROW("put: expected a Buffer");
    const char* format = formatArg(args);
    int bpp = formatBytes(format);
    if (!bpp) TL_THROW("put: format is \"rgba\", \"rgb\" or \"gray\", not \"%s\"", format);
    intptr_t x = tl_int_or(tlArgsGet(args, 1), 0);
    intptr_t y = tl_int_or(tlArgsGet(args, 2), 0);
    intptr_t w = tl_int_or(tlArgsGet(args, 3), img->width - x);
    if (w <= 0) return img;
    intptr_t h = tl_int_or(tlArgsGet(args, 4), len / (w * bpp));
    if (h * w * bpp > len) TL_THROW("put: %ld bytes is not enough for %ld by %ld pixels", (long)len, (long)w, (long)h);
    if (!imageWritable(task, img)) return null;
    putPixels(img, data, bpp, x, y, w, h);
    return img;
}

//. data: the pixels as a Buffer: 4 bytes a pixel (r, g, b, a), rows top to bottom
static tlHandle _image_data(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    tlBuffer* buf = tlBufferNew();
    tlBufferWrite(buf, (const char*)img->data, img->width * img->height * 4);
    return buf;
}

// ** png, not compressed: zlib stored blocks **

static uint32_t crcTable[256];
static void crcInit() {
    for (uint32_t n = 0; n < 256; n++) {
        uint32_t c = n;
        for (int k = 0; k < 8; k++) c = c & 1? 0xedb88320 ^ (c >> 1) : c >> 1;
        crcTable[n] = c;
    }
}
static uint32_t crc(uint32_t c, const uint8_t* data, intptr_t len) {
    c ^= 0xffffffff;
    for (intptr_t i = 0; i < len; i++) c = crcTable[(c ^ data[i]) & 0xff] ^ (c >> 8);
    return c ^ 0xffffffff;
}

static void be32(uint8_t* p, uint32_t v) { p[0] = v >> 24; p[1] = v >> 16; p[2] = v >> 8; p[3] = v; }

static void pngChunk(tlBuffer* buf, const char* type, const uint8_t* data, intptr_t len) {
    uint8_t head[8];
    be32(head, len);
    memcpy(head + 4, type, 4);
    tlBufferWrite(buf, (const char*)head, 8);
    if (len) tlBufferWrite(buf, (const char*)data, len);
    uint32_t c = crc(crc(0, head + 4, 4), data, len);
    uint8_t tail[4];
    be32(tail, c);
    tlBufferWrite(buf, (const char*)tail, 4);
}

static void imagePNG(tlImage* img, tlBuffer* buf) {
    static const uint8_t signature[] = { 137, 80, 78, 71, 13, 10, 26, 10 };
    tlBufferWrite(buf, (const char*)signature, 8);
    uint8_t ihdr[13];
    be32(ihdr, img->width);
    be32(ihdr + 4, img->height);
    ihdr[8] = 8; ihdr[9] = 6; ihdr[10] = 0; ihdr[11] = 0; ihdr[12] = 0; // 8 bit RGBA
    pngChunk(buf, "IHDR", ihdr, 13);

    // the rows, each with filter type 0, in stored deflate blocks of at most 65535 bytes
    intptr_t row = img->width * 4 + 1;
    intptr_t raw = row * img->height;
    intptr_t blocks = (raw + 65534) / 65535;
    intptr_t size = 2 + raw + blocks * 5 + 4;
    uint8_t* z = malloc_atomic(size);
    intptr_t at = 0;
    z[at++] = 0x78; z[at++] = 0x01;
    uint32_t a = 1, b = 0; // adler32
    intptr_t done = 0;
    while (done < raw) {
        intptr_t n = raw - done > 65535? 65535 : raw - done;
        z[at++] = done + n == raw? 1 : 0;
        z[at++] = n & 0xff; z[at++] = n >> 8;
        z[at++] = ~n & 0xff; z[at++] = (~n >> 8) & 0xff;
        for (intptr_t i = 0; i < n; i++) {
            intptr_t p = done + i;
            intptr_t y = p / row, x = p % row;
            uint8_t byte = x == 0? 0 : img->data[y * img->width * 4 + x - 1];
            z[at++] = byte;
            a = (a + byte) % 65521;
            b = (b + a) % 65521;
        }
        done += n;
    }
    be32(z + at, (b << 16) | a);
    at += 4;
    pngChunk(buf, "IDAT", z, at);
    pngChunk(buf, "IEND", null, 0);
}

//. writePNG(file): write the image as a PNG file (not compressed); or into a Buffer
static tlHandle _image_writePNG(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    tlHandle to = tlArgsGet(args, 0);
    if (tlBufferIs(to)) {
        imagePNG(img, tlBufferAs(to));
        return tlNull;
    }
    if (!tlStringIs(to)) TL_THROW("writePNG: expected a file name or a Buffer");
    if (tlJournalReadOnly(task)) TL_THROW("cannot do outside effects while read-only");
    tlBuffer* buf = tlBufferNew();
    imagePNG(img, buf);
    FILE* f = fopen(tlStringData(tlStringAs(to)), "wb");
    if (!f) TL_THROW("writePNG: cannot write %s: %s", tlStringData(tlStringAs(to)), strerror(errno));
    size_t len = tlBufferSize(buf);
    size_t written = fwrite(tlBufferData(buf), 1, len, f);
    fclose(f);
    if (written != len) TL_THROW("writePNG: cannot write %s", tlStringData(tlStringAs(to)));
    return tlNull;
}

//. toJSON: the image as JSON for drawing it in a browser, a drawing of just the image, sharp when
//. shown larger, blended when smaller (see
//. #Graphics.toJSON)
static tlHandle _image_toJSON(tlTask* task, tlArgs* args) {
    IMAGE_TARGET;
    tlGraphics* g = graphicsNew(img->width, img->height);
    tlList* op = tlListFrom(tlSYM("image"), imageSnapshot(img), tlINT(0), tlINT(0), tlINT(img->width),
            tlINT(img->height), tlINT(0), tlINT(0), tlINT(img->width), tlINT(img->height), tlNull, null);
    g->ops = malloc(sizeof(tlList*));
    g->ops[0] = op;
    g->size = g->alloc = 1;
    return graphicsJson(g, 1);
}

//. new(width, height): a new image, all pixels transparent
//. [opt] alpha: false for an image of black pixels instead
static tlHandle _Image_new(tlTask* task, tlArgs* args) {
    tlHandle w = tlArgsGet(args, 0), h = tlArgsGet(args, 1);
    if (!tlIntIs(w) || !tlIntIs(h) || !imageSizeOk(tl_int(w), tl_int(h))) {
        TL_THROW("Image.new: expected a width and height (at most %d pixels)", MAX_PIXELS);
    }
    tlImage* img = imageNew(tl_int(w), tl_int(h));
    tlHandle alpha = tlArgsGetNamed(args, tlSYM("alpha"));
    if (!missing(alpha) && !tl_bool(alpha)) {
        for (intptr_t i = 0; i < img->width * img->height; i++) img->data[i * 4 + 3] = 255;
    }
    return img;
}

//. fromData(bytes, width, height): a new image of the pixels in bytes (a Buffer), see #Image.put
//. [opt] format: "rgba" (the default), "rgb" or "gray"
static tlHandle _Image_fromData(tlTask* task, tlArgs* args) {
    const uint8_t* data; intptr_t len;
    if (!bytesArg(tlArgsGet(args, 0), &data, &len)) TL_THROW("Image.fromData: expected a Buffer");
    tlHandle w = tlArgsGet(args, 1), h = tlArgsGet(args, 2);
    if (!tlIntIs(w) || !tlIntIs(h) || !imageSizeOk(tl_int(w), tl_int(h))) {
        TL_THROW("Image.fromData: expected a Buffer, width and height");
    }
    const char* format = formatArg(args);
    int bpp = formatBytes(format);
    if (!bpp) TL_THROW("Image.fromData: format is \"rgba\", \"rgb\" or \"gray\", not \"%s\"", format);
    intptr_t width = tl_int(w), height = tl_int(h);
    if (width * height * bpp > len) {
        TL_THROW("Image.fromData: %ld bytes is not enough for %ld by %ld pixels", (long)len, (long)width, (long)height);
    }
    tlImage* img = imageNew(width, height);
    putPixels(img, data, bpp, 0, 0, width, height);
    return img;
}

// the color for a character of a grid: colors keyed by a String of it, or by the Char
static bool gridColor(tlHandle colors, const char* s, int len, int cp, double rgba[4]) {
    tlHandle keys[2] = { tlStringFromCopy(s, len), tlCHAR(cp) };
    for (int i = 0; i < 2; i++) {
        tlHandle v = null;
        if (tlMapIs(colors)) v = tlMapGet(tlMapAs(colors), keys[i]);
        else if (tlHashMapIs(colors)) v = tlHashMapGet(tlHashMapAs(colors), keys[i]);
        if (v) return colorFrom(v, rgba);
    }
    return false;
}

static int utf8Next(const char* s, int len, int at, int* cp) {
    unsigned char c = s[at];
    int n = c < 0x80? 1 : c < 0xe0? 2 : c < 0xf0? 3 : 4;
    if (at + n > len) n = len - at;
    int v = n == 1? c : n == 2? c & 0x1f : n == 3? c & 0x0f : c & 0x07;
    for (int i = 1; i < n; i++) v = (v << 6) | (s[at + i] & 0x3f);
    *cp = v;
    return n;
}

//. fromGrid(lines, colors): an image of a grid of characters, a pixel per character: lines a List of
//. Strings (or one String of lines), colors a Map of a character to its color (see #Image.set);
//. characters not in colors are transparent. Draw it larger with #Graphics.image.
//. > Image.fromGrid(["#.", ".#"], ["#"="black", "."="white"])
static tlHandle _Image_fromGrid(tlTask* task, tlArgs* args) {
    tlHandle lines = tlArgsGet(args, 0);
    tlHandle colors = tlArgsGet(args, 1);
    if (!tlMapIs(colors) && !tlHashMapIs(colors)) TL_THROW("Image.fromGrid: expected lines and a Map of colors");
    tlArray* rows = tlArrayNew();
    if (tlStringIs(lines)) {
        tlString* str = tlStringAs(lines);
        const char* s = tlStringData(str);
        int len = tlStringSize(str), start = 0;
        for (int i = 0; i <= len; i++) {
            if (i < len && s[i] != '\n') continue;
            if (i > start || i < len) tlArrayAdd(rows, tlStringFromCopy(s + start, i - start));
            start = i + 1;
        }
    } else if (tlListIs(lines)) {
        for (int i = 0; i < tlListSize(tlListAs(lines)); i++) tlArrayAdd(rows, tlListGet(tlListAs(lines), i));
    } else if (tlArrayIs(lines)) {
        for (int i = 0; i < tlArraySize(tlArrayAs(lines)); i++) tlArrayAdd(rows, tlArrayGet(tlArrayAs(lines), i));
    } else {
        TL_THROW("Image.fromGrid: expected a List of Strings, not %s", tl_str(lines));
    }
    intptr_t height = tlArraySize(rows), width = 0;
    for (intptr_t y = 0; y < height; y++) {
        tlHandle r = tlArrayGet(rows, y);
        if (!tlStringIs(r)) TL_THROW("Image.fromGrid: expected lines of text, not %s", tl_str(r));
        intptr_t n = tlStringSize(tlStringAs(r)); // bytes, at least the characters
        const char* s = tlStringData(tlStringAs(r));
        intptr_t chars = 0;
        for (int at = 0, cp; at < n; at += utf8Next(s, n, at, &cp)) chars++;
        if (chars > width) width = chars;
    }
    if (!imageSizeOk(width, height)) TL_THROW("Image.fromGrid: no pixels, or too many");
    tlImage* img = imageNew(width, height);
    // the colors of ascii characters, looked up once
    double ascii[128][4];
    int8_t known[128] = { 0 };
    for (intptr_t y = 0; y < height; y++) {
        tlString* str = tlStringAs(tlArrayGet(rows, y));
        const char* s = tlStringData(str);
        int len = tlStringSize(str);
        intptr_t x = 0;
        for (int at = 0, n, cp; at < len; at += n, x++) {
            n = utf8Next(s, len, at, &cp);
            double rgba[4];
            if (cp < 128) {
                if (!known[cp]) known[cp] = gridColor(colors, s + at, n, cp, ascii[cp])? 1 : -1;
                if (known[cp] > 0) putPixel(img, x, y, ascii[cp]);
            } else if (gridColor(colors, s + at, n, cp, rgba)) {
                putPixel(img, x, y, rgba);
            }
        }
    }
    return img;
}

static const char* imagetoString(tlHandle v, char* buf, int size) {
    tlImage* img = tlImageAs(v);
    snprintf(buf, size, "<Image %ldx%ld>", (long)img->width, (long)img->height);
    return buf;
}

static tlKind _tlGraphicsKind = { .name = "Graphics", .locked = true, .toString = graphicstoString };
static tlKind _tlImageKind = { .name = "Image", .locked = true, .toString = imagetoString };

void graphics_record_init() {
    crcInit();
    tlClass* gcls = tlCLASS("Graphics", null,
    tlMETHODS(
        "width", _graphics_width,
        "height", _graphics_height,
        "save", _save,
        "restore", _restore,
        "setOperator", _setOperator,
        "setFillRule", _setFillRule,
        "setLineCap", _setLineCap,
        "setLineJoin", _setLineJoin,
        "setLineWidth", _setLineWidth,
        "setMiterLimit", _setMiterLimit,
        "clip", _clip,
        "resetClip", _resetClip,
        "color", _color,
        "fill", _fill,
        "stroke", _stroke,
        "newPath", _newPath,
        "closePath", _closePath,
        "moveTo", _moveTo,
        "lineTo", _lineTo,
        "curveTo", _curveTo,
        "moveToRel", _moveToRel,
        "lineToRel", _lineToRel,
        "curveToRel", _curveToRel,
        "arc", _arc,
        "rectangle", _rectangle,
        "text", _text,
        "translate", _translate,
        "scale", _scale,
        "rotate", _rotate,
        "setFont", _setFont,
        "fillText", _fillText,
        "flush", _flush,
        "image", _image,
        "toJSON", _graphics_toJSON,
        "toHTML", null,
        "writeHTML", null,
        null
    ), tlMETHODS(
        "new", _Graphics_new,
        null
    ));
    // the names gtl's Graphics has for setOperator, setFillRule, setLineCap and setLineJoin
    const char** lists[] = { operatorNames, fillRuleNames, lineCapNames, lineJoinNames, 0 };
    for (int l = 0; lists[l]; l++) {
        for (int i = 0; lists[l][i]; i++) {
            tlSym sym = tlSYM(lists[l][i]);
            if (!tlObjectGetSym(gcls->statics, sym)) gcls->statics = tlObjectSet(gcls->statics, sym, sym);
        }
    }
    _tlGraphicsKind.cls = gcls;
    INIT_KIND(tlGraphicsKind);
    tl_register_global("Graphics", gcls);

    tlClass* icls = tlCLASS("Image", null,
    tlMETHODS(
        "width", _image_width,
        "height", _image_height,
        "set", _image_set,
        "clear", _image_clear,
        "put", _image_put,
        "data", _image_data,
        "writePNG", _image_writePNG,
        "toJSON", _image_toJSON,
        null
    ), tlMETHODS(
        "new", _Image_new,
        "fromData", _Image_fromData,
        "fromGrid", _Image_fromGrid,
        null
    ));
    _tlImageKind.cls = icls;
    INIT_KIND(tlImageKind);
    tl_register_global("Image", icls);
}
