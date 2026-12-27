// Canvases drawn by the VM itself, for `tl` outside a browser: a CanvasHost (natives/canvas.rs has the
// API, and how its commands are written) that does what a browser's CanvasRenderingContext2D does,
// on pixels in memory. tiny-skia fills and strokes the paths, ttf-parser reads the fonts of the system.
//
// It aims to give the pixels a browser gives: test/canvas compares the two, `test/canvas/run.tl`
// against pictures made in a browser, and `./tl test/canvas/serve.tl` in one, side by side.
// As in a browser a property set to a value it cannot be keeps the one it has, and drawing with
// numbers that are not finite does nothing.
//
// What a browser does and this does not: fonts as in font.rs says, fontStretch, fontVariantCaps and
// textRendering (kept, but they change nothing), and colors as lab() or oklch().

mod cover;
mod font;
mod paint;
mod path;

use std::collections::HashMap;
use std::rc::Rc;

use tiny_skia::{
    BlendMode, FillRule, FilterQuality, IntRect, LineCap, LineJoin, Mask, Paint, Path, Pixmap, Shader, Stroke, StrokeDash, Transform,
};

use crate::color::{self, Rgba};
use crate::natives::canvas::{enc, CanvasHost, Reader, Writer};

use font::{length, Font, Fonts, Line, Spacing};
use paint::{Filter, Gradient, Style, Tile, BLENDS};
use path::{Matrix, Shape};

/// a value of a command
enum Val {
    Null,
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<Val>),
    Image(Rc<Pixmap>),
    Path(Shape),
    Gradient(Rc<Gradient>),
    Pattern(Rc<Tile>),
    Object(Vec<(String, Val)>),
}

impl Val {
    /// as JavaScript makes a number of it
    fn num(&self) -> f64 {
        match self {
            Val::Null => 0.0,
            Val::Num(n) => *n,
            Val::Bool(b) => *b as u8 as f64,
            Val::Str(s) if s.trim().is_empty() => 0.0,
            Val::Str(s) => s.trim().parse().unwrap_or(f64::NAN),
            _ => f64::NAN,
        }
    }
    fn field(&self, name: &str) -> Option<f64> {
        match self {
            Val::Object(f) => f.iter().find(|(n, _)| n == name).map(|(_, v)| v.num()),
            _ => None,
        }
    }
    /// {a, b, c, d, e, f}, what getTransform gives
    fn matrix(&self) -> Matrix {
        let f = |n: &str, d: f64| self.field(n).unwrap_or(d);
        Matrix::new(f("a", 1.0), f("b", 0.0), f("c", 0.0), f("d", 1.0), f("e", 0.0), f("f", 0.0))
    }
}

/// what a read gives
enum Out {
    Null,
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<f64>),
    Object(Vec<(&'static str, f64)>),
    Image(u32, u32, Vec<u8>),
}

impl Out {
    fn write(&self, w: &mut Writer) {
        match self {
            Out::Null => w.u8(enc::NULL),
            Out::Num(n) => w.num(*n),
            Out::Str(s) => {
                w.u8(enc::STR);
                w.str(s);
            }
            Out::Bool(b) => {
                w.u8(enc::BOOL);
                w.u8(*b as u8);
            }
            Out::List(l) => {
                w.u8(enc::LIST);
                w.u32(l.len() as u32);
                l.iter().for_each(|n| w.num(*n));
            }
            Out::Object(f) => {
                w.u8(enc::OBJECT);
                w.u32(f.len() as u32);
                for (n, v) in f {
                    w.str(n);
                    w.num(*v);
                }
            }
            Out::Image(width, height, data) => {
                w.u8(enc::IMAGE);
                w.u32(*width);
                w.u32(*height);
                w.0.extend_from_slice(data);
            }
        }
    }
}

/// what save() saves
#[derive(Clone)]
struct State {
    matrix: Matrix,
    /// what may be drawn on, None for all
    clip: Option<Rc<Mask>>,
    fill: Style,
    stroke: Style,
    line_width: f64,
    cap: LineCap,
    join: LineJoin,
    miter_limit: f64,
    dash: Vec<f64>,
    dash_offset: f64,
    font: Font,
    align: String,
    baseline: String,
    direction: String,
    letter_spacing: String,
    word_spacing: String,
    kerning: String,
    alpha: f64,
    blend: (&'static str, BlendMode),
    smoothing: bool,
    quality: String,
    shadow_blur: f64,
    shadow_color: Rgba,
    shadow_offset: (f64, f64),
    filter: String,
    filters: Rc<Vec<Filter>>,
    /// properties kept that change nothing
    other: Vec<(String, String)>,
}

impl Default for State {
    fn default() -> State {
        State {
            matrix: Matrix::IDENTITY,
            clip: None,
            fill: Style::Color(Rgba::BLACK),
            stroke: Style::Color(Rgba::BLACK),
            line_width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.0,
            dash: vec![],
            dash_offset: 0.0,
            font: Font::default(),
            align: "start".into(),
            baseline: "alphabetic".into(),
            direction: "inherit".into(),
            letter_spacing: "0px".into(),
            word_spacing: "0px".into(),
            kerning: "auto".into(),
            alpha: 1.0,
            blend: BLENDS[0],
            smoothing: true,
            quality: "low".into(),
            shadow_blur: 0.0,
            shadow_color: Rgba::TRANSPARENT,
            shadow_offset: (0.0, 0.0),
            filter: "none".into(),
            filters: Rc::new(vec![]),
            other: [("fontStretch", "normal"), ("fontVariantCaps", "normal"), ("textRendering", "auto")]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .to_vec(),
        }
    }
}

struct Surface {
    pixels: Pixmap,
    state: State,
    saved: Vec<State>,
    /// the current path, in pixels of the canvas
    path: Shape,
}

/// something to draw: a path in pixels, None when there is nothing to draw
struct Geometry(Option<Path>, FillRule);

impl Geometry {
    /// the outline of a line along a path; both in the space of m
    fn stroke(path: Option<Path>, line: &Stroke, m: Transform) -> Geometry {
        let scale = tiny_skia::PathStroker::compute_resolution_scale(&m);
        let path = path.and_then(|p| match &line.dash {
            Some(d) => p.dash(d, scale),
            None => Some(p),
        });
        let line = Stroke { dash: None, ..line.clone() };
        Geometry(path.and_then(|p| p.stroke(&line, scale)).and_then(|p| p.transform(m)), FillRule::Winding)
    }

    /// blend it on `to`, moved by `by`, where the clip lets it
    fn draw(&self, to: &mut Pixmap, shader: &Shader, blend: BlendMode, by: (f32, f32), clip: Option<&Mask>) {
        let Some(path) = &self.0 else { return };
        let Some(area) = cover::area(path, by, to.width(), to.height()) else { return };
        let mut mask = cover::cover(path, self.1, by, area);
        if let Some(c) = clip {
            mask = cover::clipped(mask, area, c);
        }
        let mut shader = shader.clone();
        shader.transform(Transform::from_translate(by.0, by.1));
        blend_in(to, area, shader, blend, mask.as_ref());
    }
}

/// blend area of the shader on `to`, as much as mask, of the size of area, has it
fn blend_in(to: &mut Pixmap, area: IntRect, shader: Shader, blend: BlendMode, mask: Option<&Mask>) {
    /// rows blended at a time
    const BAND: u32 = 32;
    let Some(mask) = mask.filter(|_| area.height() > BAND) else { return blend_part(to, area, shader, blend, mask) };
    // the area of a long line is mostly empty, and what the mask has nothing of stays as it is: blend
    // only the columns a band is on
    let w = area.width() as usize;
    for (i, rows) in mask.data().chunks(w * BAND as usize).enumerate() {
        let ends = rows.chunks_exact(w).filter_map(cover::ends);
        let Some((l, r)) = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) else { continue };
        let (wide, high) = ((r - l + 1) as u32, (rows.len() / w) as u32);
        let part: Vec<u8> = rows.chunks_exact(w).flat_map(|row| &row[l..=r]).copied().collect();
        let at = IntRect::from_xywh(area.x() + l as i32, area.y() + (i as u32 * BAND) as i32, wide, high);
        if let Some((at, part)) = at.and_then(|at| Some((at, Mask::from_vec(part, at.size())?))) {
            blend_part(to, at, shader.clone(), blend, Some(&part));
        }
    }
}

fn blend_part(to: &mut Pixmap, area: IntRect, mut shader: Shader, blend: BlendMode, mask: Option<&Mask>) {
    let all = area.to_rect();
    let Some(mask) = mask else {
        let paint = Paint { shader, blend_mode: blend, anti_alias: false, ..Default::default() };
        return to.fill_rect(all, &paint, Transform::identity(), None);
    };
    // on a copy of just its area, a mask has to be the size of what is drawn on
    let Some(mut part) = to.clone_rect(area) else { return };
    let Some(whole) = tiny_skia::Rect::from_xywh(0.0, 0.0, all.width(), all.height()) else { return };
    shader.transform(Transform::from_translate(-all.x(), -all.y()));
    let paint = Paint { shader, blend_mode: blend, anti_alias: false, ..Default::default() };
    if paint::scales(blend) {
        part.fill_rect(whole, &paint, Transform::identity(), Some(mask));
    } else {
        // tiny-skia has less of the source where the mask has less; these modes change what is there
        // also without a source: blend all of it, and take as much of that as the mask has
        let before = part.clone();
        part.fill_rect(whole, &paint, Transform::identity(), None);
        for ((to, from), m) in part.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(before.data().as_chunks::<4>().0).zip(mask.data()) {
            let m = *m as u32;
            to.iter_mut().zip(from).for_each(|(a, b)| *a = ((*a as u32 * m + *b as u32 * (255 - m) + 127) / 255) as u8);
        }
    }
    let (row, wide) = (area.width() as usize * 4, to.width() as usize * 4);
    let at = area.y() as usize * wide + area.x() as usize * 4;
    for (y, from) in part.data().chunks_exact(row).enumerate() {
        to.data_mut()[at + y * wide..][..row].copy_from_slice(from);
    }
}

/// blend a layer, m pixels larger on each side, on `to`
fn blend_layer(to: &mut Pixmap, layer: &Pixmap, m: i32, blend: BlendMode, clip: Option<&Mask>) {
    let at = Transform::from_translate(-m as f32, -m as f32);
    let shader = tiny_skia::Pattern::new(layer.as_ref(), tiny_skia::SpreadMode::Pad, FilterQuality::Nearest, 1.0, at);
    if let Some(all) = IntRect::from_xywh(0, 0, to.width(), to.height()) {
        blend_in(to, all, shader, blend, clip);
    }
}

const NO_MEMORY: &str = "there is no memory for that";

impl Surface {
    fn new(width: u32, height: u32) -> Result<Surface, String> {
        let max = crate::natives::canvas::MAX_CANVAS_PIXELS as u64;
        if width == 0 || height == 0 || (width as u64).saturating_mul(height as u64) > max {
            return Err(NO_MEMORY.into());
        }
        let pixels = Pixmap::new(width, height).ok_or(NO_MEMORY)?;
        Ok(Surface { pixels, state: State::default(), saved: vec![], path: Shape::default() })
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        *self = Surface::new(width, height)?;
        Ok(())
    }

    fn smooth(&self) -> FilterQuality {
        if self.state.smoothing { FilterQuality::Bilinear } else { FilterQuality::Nearest }
    }

    // ---- drawing ----

    /// draw what, with the shadow, filter and globalCompositeOperation there are
    fn draw(&mut self, what: &Geometry, shader: &Shader) -> Result<(), String> {
        let st = &self.state;
        let (blend, clip) = (st.blend.1, st.clip.as_deref());
        let shadow = st.shadow_color.a > 0.0 && (st.shadow_blur > 0.0 || st.shadow_offset != (0.0, 0.0)) && blend != BlendMode::Source;
        if !shadow && st.filters.is_empty() && !paint::unbounded(blend) {
            what.draw(&mut self.pixels, shader, blend, (0.0, 0.0), clip);
            return Ok(());
        }
        // on a layer of its own, with room around the canvas for what is blurred into it
        let around: f64 = st.filters.iter().map(|f| f.margin()).sum();
        let (width, height) = (self.pixels.width(), self.pixels.height());
        let layer = |by: (f64, f64), around: f64| -> Result<(Pixmap, i32), String> {
            let m = around.ceil().min(4096.0) as i32;
            let lw = (width as u64).saturating_add(2 * m as u64);
            let lh = (height as u64).saturating_add(2 * m as u64);
            let max = crate::natives::canvas::MAX_CANVAS_PIXELS as u64;
            if lw > u32::MAX as u64 || lh > u32::MAX as u64 || lw.saturating_mul(lh) > max {
                return Err(NO_MEMORY.into());
            }
            let mut l = Pixmap::new(lw as u32, lh as u32).ok_or(NO_MEMORY)?;
            what.draw(&mut l, shader, BlendMode::SourceOver, ((by.0 + m as f64) as f32, (by.1 + m as f64) as f32), None);
            st.filters.iter().for_each(|f| f.apply(&mut l));
            Ok((l, m))
        };
        if shadow {
            let sigma = st.shadow_blur / 2.0;
            let (mut l, m) = layer(st.shadow_offset, around + sigma * 3.0)?;
            paint::blur(&mut l, sigma);
            paint::tint(&mut l, st.shadow_color);
            blend_layer(&mut self.pixels, &l, m, blend, clip);
        }
        let (l, m) = layer((0.0, 0.0), around)?;
        blend_layer(&mut self.pixels, &l, m, blend, clip);
        Ok(())
    }

    /// fill a path in pixels
    fn fill(&mut self, shape: &Shape, rule: FillRule) -> Result<(), String> {
        let style = self.state.fill.clone();
        self.painted(Geometry(shape.skia(), rule), &style)
    }

    /// stroke a path in the space of the matrix
    fn stroke(&mut self, shape: &Shape) -> Result<(), String> {
        let style = self.state.stroke.clone();
        self.painted(Geometry::stroke(shape.skia(), &self.line(), self.state.matrix.skia()), &style)
    }

    fn painted(&mut self, what: Geometry, style: &Style) -> Result<(), String> {
        let m = self.state.matrix;
        if m.invert().is_none() {
            return Ok(());
        }
        let Some(mut shader) = style.shader(self.state.alpha, self.smooth()) else { return Ok(()) };
        shader.transform(m.skia());
        // a pattern that does not repeat paints where its image is
        let clip = self.state.clip.clone();
        if let Style::Pattern(t) = style {
            if t.repeat != (true, true) {
                const FAR: f64 = 1e5;
                let (x, w) = if t.repeat.0 { (-FAR, 2.0 * FAR) } else { (0.0, t.image.width() as f64) };
                let (y, h) = if t.repeat.1 { (-FAR, 2.0 * FAR) } else { (0.0, t.image.height() as f64) };
                let mut area = Shape::default();
                area.rect(x, y, w, h, &m);
                self.clip_to(&area, FillRule::Winding)?;
            }
        }
        let res = self.draw(&what, &shader);
        self.state.clip = clip;
        res
    }

    fn line(&self) -> Stroke {
        let st = &self.state;
        let mut dash: Vec<f32> = st.dash.iter().map(|d| *d as f32).collect();
        if dash.len() % 2 == 1 {
            dash.extend_from_within(..);
        }
        Stroke {
            width: st.line_width as f32,
            miter_limit: st.miter_limit as f32,
            line_cap: st.cap,
            line_join: st.join,
            dash: StrokeDash::new(dash, st.dash_offset as f32),
        }
    }

    fn clip_to(&mut self, shape: &Shape, rule: FillRule) -> Result<(), String> {
        let (width, height) = (self.pixels.width(), self.pixels.height());
        let mut mask = Mask::new(width, height).ok_or(NO_MEMORY)?;
        if let Some((p, area)) = shape.skia().and_then(|p| cover::area(&p, (0.0, 0.0), width, height).map(|a| (p, a))) {
            let part = cover::cover(&p, rule, (0.0, 0.0), area);
            let row = area.width() as usize;
            for y in 0..area.height() as usize {
                let to = &mut mask.data_mut()[(area.y() as usize + y) * width as usize + area.x() as usize..][..row];
                match &part {
                    Some(m) => to.copy_from_slice(&m.data()[y * row..][..row]),
                    None => to.fill(255),
                }
            }
        }
        if let Some(old) = &self.state.clip {
            for (a, b) in mask.data_mut().iter_mut().zip(old.data()) {
                *a = ((*a as u32 * *b as u32 + 127) / 255) as u8;
            }
        }
        self.state.clip = Some(Rc::new(mask));
        Ok(())
    }

    // ---- the methods ----

    fn call(&mut self, name: &str, args: &[Val], fonts: &mut Fonts) -> Result<Out, String> {
        let n: Vec<f64> = args.iter().map(Val::num).collect();
        let finite = |from: usize, to: usize| n.get(from..to).is_some_and(|n| n.iter().all(|n| n.is_finite()));
        let m = self.state.matrix;
        match name {
            "save" => self.saved.push(self.state.clone()),
            "restore" => {
                if let Some(s) = self.saved.pop() {
                    self.state = s;
                }
            }
            "reset" => self.resize(self.pixels.width(), self.pixels.height())?,
            "beginPath" => self.path = Shape::default(),
            "scale" if finite(0, 2) => self.state.matrix = m.then_in(&Matrix::scale(n[0], n[1])),
            "rotate" if finite(0, 1) => self.state.matrix = m.then_in(&Matrix::rotate(n[0])),
            "translate" if finite(0, 2) => self.state.matrix = m.then_in(&Matrix::translate(n[0], n[1])),
            "transform" if finite(0, 6) => self.state.matrix = m.then_in(&Matrix::new(n[0], n[1], n[2], n[3], n[4], n[5])),
            "setTransform" if finite(0, 6) => self.state.matrix = Matrix::new(n[0], n[1], n[2], n[3], n[4], n[5]),
            "setTransform" => match args {
                [] => self.state.matrix = Matrix::IDENTITY,
                [o @ Val::Object(_), ..] => self.state.matrix = o.matrix(),
                _ => {}
            },
            "resetTransform" => self.state.matrix = Matrix::IDENTITY,
            "scale" | "rotate" | "translate" | "transform" => {}
            "clearRect" | "fillRect" | "strokeRect" if !finite(0, 4) => {}
            "clearRect" => {
                let mut s = Shape::default();
                if m.b == 0.0 && m.c == 0.0 {
                    // whole pixels, as Chrome has it
                    let ((l, t), (r, b)) = (m.apply((n[0], n[1])), m.apply((n[0] + n[2], n[1] + n[3])));
                    let [l, t, r, b] = [l, t, r, b].map(|v| (v + 0.5).floor());
                    s.rect(l, t, r - l, b - t, &Matrix::IDENTITY);
                } else {
                    s.rect(n[0], n[1], n[2], n[3], &m);
                }
                let clear = Shader::SolidColor(tiny_skia::Color::BLACK);
                Geometry(s.skia(), FillRule::Winding).draw(&mut self.pixels, &clear, BlendMode::Clear, (0.0, 0.0), self.state.clip.as_deref());
            }
            "fillRect" => {
                let mut s = Shape::default();
                s.rect(n[0], n[1], n[2], n[3], &m);
                self.fill(&s, FillRule::Winding)?;
            }
            "strokeRect" => {
                let mut s = Shape::default();
                match (n[2] == 0.0, n[3] == 0.0) {
                    (true, true) => return Ok(Out::Null),
                    (false, false) => s.rect(n[0], n[1], n[2], n[3], &Matrix::IDENTITY),
                    _ => {
                        s.add("moveTo", &n[..2], &Matrix::IDENTITY)?;
                        s.add("lineTo", &[n[0] + n[2], n[1] + n[3]], &Matrix::IDENTITY)?;
                    }
                }
                self.stroke(&s)?;
            }
            "roundRect" => round_rect(&mut self.path, args, &m)?,
            "fill" | "clip" => {
                let (path, rest) = self.given_path(args);
                let rule = rule(rest.first())?;
                if name == "fill" { self.fill(&path, rule)? } else { self.clip_to(&path, rule)? }
            }
            "stroke" => {
                if let Some(inv) = m.invert() {
                    let path = match args {
                        [Val::Path(p), ..] => p.clone(),
                        _ => self.path.transformed(&inv),
                    };
                    self.stroke(&path)?;
                }
            }
            "isPointInPath" => {
                let (path, rest) = self.given_path(args);
                let (x, y) = point(rest)?;
                return Ok(Out::Bool(path.contains((x, y), rule(rest.get(2))? == FillRule::EvenOdd)));
            }
            "isPointInStroke" => {
                let (path, rest) = self.given_path(args);
                let p = point(rest)?;
                let Some(inv) = m.invert() else { return Ok(Out::Bool(false)) };
                let line = Geometry::stroke(path.transformed(&inv).skia(), &self.line(), m.skia());
                let edge = line.0.map(|p| Shape::from_skia(&p));
                return Ok(Out::Bool(edge.is_some_and(|e| e.contains(p, false))));
            }
            "fillText" | "strokeText" => {
                let text = match args.first() {
                    Some(Val::Str(s)) => s.clone(),
                    Some(Val::Num(n)) => n.to_string(),
                    _ => return Err(format!("{}: expected text", name)),
                };
                if !finite(1, 3) {
                    return Ok(Out::Null);
                }
                let line = self.text(&text, fonts)?;
                let widest = n.get(3).copied().unwrap_or(f64::INFINITY);
                if widest.is_nan() || widest <= 0.0 {
                    return Ok(Out::Null);
                }
                let narrow = if line.width > widest { widest / line.width } else { 1.0 };
                let (dx, dy) = self.text_origin(&line);
                let at = Matrix::translate(n[1], n[2]).then_in(&Matrix::scale(narrow, 1.0)).then_in(&Matrix::translate(dx, dy));
                if name == "fillText" {
                    self.fill(&line.placed(&m.then_in(&at)), FillRule::Winding)?;
                } else {
                    self.stroke(&line.shape().transformed(&at))?;
                }
            }
            "measureText" => {
                let text = match args.first() {
                    Some(Val::Str(s)) => s.clone(),
                    Some(Val::Num(n)) => n.to_string(),
                    _ => String::new(),
                };
                return self.measure(&text, fonts);
            }
            "drawImage" => self.draw_image(args, &n)?,
            "putImageData" => {
                let Some(Val::Image(img)) = args.first() else { return Err("putImageData: expected an Image".into()) };
                if finite(1, 3) {
                    self.put_image(img, &n);
                }
            }
            "getImageData" => {
                if !finite(0, 4) || n[2].trunc() == 0.0 || n[3].trunc() == 0.0 {
                    return Err("getImageData: expected a width and height".into());
                }
                return self.get_image(&n);
            }
            "setLineDash" => match args.first() {
                Some(Val::List(l)) => {
                    let mut d: Vec<f64> = l.iter().map(Val::num).collect();
                    if d.iter().all(|d| d.is_finite() && *d >= 0.0) {
                        if d.len() % 2 == 1 {
                            d.extend_from_within(..);
                        }
                        self.state.dash = d;
                    }
                }
                _ => return Err("setLineDash: expected a List".into()),
            },
            "getLineDash" => return Ok(Out::List(self.state.dash.clone())),
            "getTransform" => {
                return Ok(Out::Object(vec![("a", m.a), ("b", m.b), ("c", m.c), ("d", m.d), ("e", m.e), ("f", m.f)]));
            }
            _ => self.path.add(name, &n, &m)?,
        }
        Ok(Out::Null)
    }

    /// the path in the arguments, or the current one, in pixels; and the arguments after it
    fn given_path<'a>(&self, args: &'a [Val]) -> (Shape, &'a [Val]) {
        match args {
            [Val::Path(p), rest @ ..] => (p.transformed(&self.state.matrix), rest),
            _ => (self.path.clone(), args),
        }
    }

    // ---- text ----

    fn text(&self, text: &str, fonts: &mut Fonts) -> Result<Line, String> {
        let st = &self.state;
        let px = |s: &str| length(s, st.font.size).unwrap_or(0.0);
        let spacing = Spacing { letter: px(&st.letter_spacing), word: px(&st.word_spacing), kerning: st.kerning != "none" };
        fonts.line(text, &st.font, &spacing).ok_or_else(|| "there are no fonts to draw text with on this system".into())
    }

    /// where the text starts, from the point it is drawn at: by textAlign and textBaseline
    fn text_origin(&self, line: &Line) -> (f64, f64) {
        let rtl = self.state.direction == "rtl";
        let dx = match self.state.align.as_str() {
            "center" => -line.width / 2.0,
            "right" => -line.width,
            "end" if !rtl => -line.width,
            "start" if rtl => -line.width,
            _ => 0.0,
        };
        (dx, self.baseline(line))
    }

    fn baseline(&self, line: &Line) -> f64 {
        let (ascent, descent) = line.ascent_descent();
        let (above, below) = self.em_square(ascent, descent);
        match self.state.baseline.as_str() {
            "top" => above,
            "hanging" => ascent * 0.8,
            "middle" => (above - below) / 2.0,
            "bottom" => -below,
            "ideographic" => -descent,
            _ => 0.0,
        }
    }

    /// the ascent and descent, made to fit the size of the font
    fn em_square(&self, ascent: f64, descent: f64) -> (f64, f64) {
        let above = self.state.font.size * ascent / (ascent + descent).max(1e-9);
        (above, self.state.font.size - above)
    }

    fn measure(&self, text: &str, fonts: &mut Fonts) -> Result<Out, String> {
        let line = self.text(text, fonts)?;
        let (dx, dy) = self.text_origin(&line);
        let (ascent, descent) = line.ascent_descent();
        let (above, below) = self.em_square(ascent, descent);
        let ink = line.shape().skia().and_then(|p| p.compute_tight_bounds());
        let (l, t, r, b) = ink.map_or((0.0, 0.0, 0.0, 0.0), |r| (r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64));
        Ok(Out::Object(vec![
            ("width", line.width),
            ("actualBoundingBoxLeft", -l - dx),
            ("actualBoundingBoxRight", r + dx),
            ("actualBoundingBoxAscent", -t - dy),
            ("actualBoundingBoxDescent", b + dy),
            ("fontBoundingBoxAscent", ascent - dy),
            ("fontBoundingBoxDescent", descent + dy),
            ("emHeightAscent", above - dy),
            ("emHeightDescent", below + dy),
            ("hangingBaseline", ascent * 0.8 - dy),
            ("alphabeticBaseline", -dy),
            ("ideographicBaseline", -descent - dy),
        ]))
    }

    // ---- images ----

    fn draw_image(&mut self, args: &[Val], n: &[f64]) -> Result<(), String> {
        let Some(Val::Image(img)) = args.first() else { return Err("drawImage: expected an Image or a Canvas".into()) };
        let (w, h) = (img.width() as f64, img.height() as f64);
        let (mut s, mut d) = match n.len() {
            0..=4 if n.len() >= 3 => ([0.0, 0.0, w, h], [n[1], n[2], w, h]),
            5..=8 => ([0.0, 0.0, w, h], [n[1], n[2], n[3], n[4]]),
            9.. => ([n[1], n[2], n[3], n[4]], [n[5], n[6], n[7], n[8]]),
            _ => return Err("drawImage: expected x and y".into()),
        };
        if s.iter().chain(&d).any(|n| !n.is_finite()) {
            return Ok(());
        }
        // a negative size goes to the other side, it does not mirror
        for r in [&mut s, &mut d] {
            for i in 0..2 {
                if r[i + 2] < 0.0 {
                    r[i] += r[i + 2];
                    r[i + 2] = -r[i + 2];
                }
            }
        }
        if s[2] == 0.0 || s[3] == 0.0 || d[2] == 0.0 || d[3] == 0.0 {
            return Ok(());
        }
        // the part of the source there is an image at
        for (i, size) in [(0, w), (1, h)] {
            let scale = d[i + 2] / s[i + 2];
            let (from, to) = (s[i].max(0.0), (s[i] + s[i + 2]).min(size));
            if from >= to {
                return Ok(());
            }
            d[i] += (from - s[i]) * scale;
            d[i + 2] = (to - from) * scale;
            s[i] = from;
            s[i + 2] = to - from;
        }
        let m = self.state.matrix;
        if m.invert().is_none() {
            return Ok(());
        }
        let mut part = img.clone();
        let scale = (d[2] / s[2], d[3] / s[3]);
        let shown = (scale.0 * m.a.hypot(m.b), scale.1 * m.c.hypot(m.d));
        let mut quality = self.smooth();
        if self.state.smoothing && self.state.quality != "low" {
            if shown.0 < 1.0 || shown.1 < 1.0 {
                part = paint::shrink(part, shown);
            } else if self.state.quality == "high" {
                quality = FilterQuality::Bicubic;
            }
        }
        let place = m
            .then_in(&Matrix::translate(d[0] - s[0] * scale.0, d[1] - s[1] * scale.1))
            .then_in(&Matrix::scale(scale.0 * w / part.width() as f64, scale.1 * h / part.height() as f64));
        let mut shape = Shape::default();
        shape.rect(d[0], d[1], d[2], d[3], &m);
        let shader = tiny_skia::Pattern::new((*part).as_ref(), tiny_skia::SpreadMode::Pad, quality, self.state.alpha as f32, place.skia());
        self.draw(&Geometry(shape.skia(), FillRule::Winding), &shader)
    }

    /// putImageData(image, x, y, and the part of it: x, y, width, height)
    fn put_image(&mut self, img: &Pixmap, n: &[f64]) {
        let (x, y) = (n[1].trunc() as i64, n[2].trunc() as i64);
        let (w, h) = (img.width() as i64, img.height() as i64);
        let (mut l, mut t, mut r, mut b) = (0, 0, w, h);
        if n.len() >= 7 {
            (l, t) = (n[3] as i64, n[4] as i64);
            (r, b) = (l.saturating_add(n[5] as i64), t.saturating_add(n[6] as i64));
            (l, t, r, b) = (l.min(r).max(0), t.min(b).max(0), l.max(r).min(w), t.max(b).min(h));
        }
        let (cw, ch) = (self.pixels.width() as i64, self.pixels.height() as i64);
        (l, r) = (l.max(-x), r.min(cw - x));
        (t, b) = (t.max(-y), b.min(ch - y));
        if l >= r {
            return;
        }
        for row in t..b {
            let from = ((row * w + l) * 4) as usize;
            let to = (((row + y) * cw + l + x) * 4) as usize;
            let len = ((r - l) * 4) as usize;
            self.pixels.data_mut()[to..to + len].copy_from_slice(&img.data()[from..from + len]);
        }
    }

    fn get_image(&self, n: &[f64]) -> Result<Out, String> {
        let [mut x, mut y, mut w, mut h] = [n[0], n[1], n[2], n[3]].map(|n| n.trunc() as i64);
        if w < 0 {
            (x, w) = (x.saturating_add(w), w.saturating_neg());
        }
        if h < 0 {
            (y, h) = (y.saturating_add(h), h.saturating_neg());
        }
        if !crate::natives::image::size_ok(w, h) {
            return Err("getImageData: too large".into());
        }
        let mut out = vec![0; (w * h * 4) as usize];
        let (cw, ch) = (self.pixels.width() as i64, self.pixels.height() as i64);
        let data = self.pixels.data();
        for (i, to) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (px, py) = (x.saturating_add(i as i64 % w), y.saturating_add(i as i64 / w));
            if (0..cw).contains(&px) && (0..ch).contains(&py) {
                let at = ((py * cw + px) * 4) as usize;
                *to = paint::unmultiply(&data[at..at + 4]);
            }
        }
        Ok(Out::Image(w as u32, h as u32, out))
    }

    // ---- the properties ----

    fn set(&mut self, name: &str, v: &Val) -> Result<(), String> {
        let n = v.num();
        let text = match v {
            Val::Str(s) => s.as_str(),
            _ => "",
        };
        // one of the words a property may be, else what it was
        let word = |slot: &mut String, words: &[&str]| {
            if words.contains(&text) {
                *slot = text.into();
            }
        };
        let st = &mut self.state;
        match name {
            "width" | "height" => {
                let size = n as u32;
                let (w, h) = (self.pixels.width(), self.pixels.height());
                return if name == "width" { self.resize(size, h) } else { self.resize(w, size) };
            }
            "fillStyle" | "strokeStyle" => {
                let slot = if name == "fillStyle" { &mut st.fill } else { &mut st.stroke };
                match v {
                    Val::Gradient(g) => *slot = Style::Gradient(g.clone()),
                    Val::Pattern(p) => *slot = Style::Pattern(p.clone()),
                    _ => {
                        if let Some(c) = color::parse(text) {
                            *slot = Style::Color(c);
                        }
                    }
                }
            }
            "lineWidth" if n.is_finite() && n > 0.0 => st.line_width = n,
            "miterLimit" if n.is_finite() && n > 0.0 => st.miter_limit = n,
            "lineDashOffset" if n.is_finite() => st.dash_offset = n,
            "globalAlpha" if (0.0..=1.0).contains(&n) => st.alpha = n,
            "shadowBlur" if n.is_finite() && n >= 0.0 => st.shadow_blur = n,
            "shadowOffsetX" if n.is_finite() => st.shadow_offset.0 = n,
            "shadowOffsetY" if n.is_finite() => st.shadow_offset.1 = n,
            "shadowColor" => st.shadow_color = color::parse(text).unwrap_or(st.shadow_color),
            "lineCap" => {
                st.cap = match text {
                    "butt" => LineCap::Butt,
                    "round" => LineCap::Round,
                    "square" => LineCap::Square,
                    _ => st.cap,
                }
            }
            "lineJoin" => {
                st.join = match text {
                    "miter" => LineJoin::Miter,
                    "round" => LineJoin::Round,
                    "bevel" => LineJoin::Bevel,
                    _ => st.join,
                }
            }
            "globalCompositeOperation" => st.blend = BLENDS.iter().find(|(n, _)| *n == text).copied().unwrap_or(st.blend),
            "font" => {
                if let Some(f) = Font::parse(text) {
                    st.font = f;
                }
            }
            "textAlign" => word(&mut st.align, &["start", "end", "left", "right", "center"]),
            "textBaseline" => word(&mut st.baseline, &["top", "hanging", "middle", "alphabetic", "ideographic", "bottom"]),
            "direction" => word(&mut st.direction, &["ltr", "rtl", "inherit"]),
            "fontKerning" => word(&mut st.kerning, &["auto", "normal", "none"]),
            "letterSpacing" if length(text, 10.0).is_some() => st.letter_spacing = text.into(),
            "wordSpacing" if length(text, 10.0).is_some() => st.word_spacing = text.into(),
            "imageSmoothingEnabled" => {
                st.smoothing = match v {
                    Val::Str(s) => !s.is_empty(),
                    Val::List(_) | Val::Object(_) => true,
                    _ => n != 0.0 && !n.is_nan(),
                }
            }
            "imageSmoothingQuality" => word(&mut st.quality, &["low", "medium", "high"]),
            "filter" => {
                if let Some(f) = paint::filters(text) {
                    st.filters = Rc::new(f);
                    st.filter = text.into();
                }
            }
            _ => {
                if let Some(slot) = st.other.iter_mut().find(|(k, _)| k == name).filter(|_| !text.is_empty()) {
                    slot.1 = text.into();
                }
            }
        }
        Ok(())
    }

    fn get(&self, name: &str) -> Out {
        let st = &self.state;
        let style = |s: &Style| match s {
            Style::Color(c) => Out::Str(c.css()),
            _ => Out::Null,
        };
        match name {
            "width" => Out::Num(self.pixels.width() as f64),
            "height" => Out::Num(self.pixels.height() as f64),
            "fillStyle" => style(&st.fill),
            "strokeStyle" => style(&st.stroke),
            "lineWidth" => Out::Num(st.line_width),
            "miterLimit" => Out::Num(st.miter_limit),
            "lineDashOffset" => Out::Num(st.dash_offset),
            "globalAlpha" => Out::Num(st.alpha),
            "shadowBlur" => Out::Num(st.shadow_blur),
            "shadowOffsetX" => Out::Num(st.shadow_offset.0),
            "shadowOffsetY" => Out::Num(st.shadow_offset.1),
            "imageSmoothingEnabled" => Out::Bool(st.smoothing),
            _ => Out::Str(match name {
                "shadowColor" => st.shadow_color.css(),
                "lineCap" => match st.cap {
                    LineCap::Butt => "butt",
                    LineCap::Round => "round",
                    LineCap::Square => "square",
                }
                .into(),
                "lineJoin" => match st.join {
                    LineJoin::Round => "round",
                    LineJoin::Bevel => "bevel",
                    _ => "miter",
                }
                .into(),
                "globalCompositeOperation" => st.blend.0.into(),
                "font" => st.font.css(),
                "textAlign" => st.align.clone(),
                "textBaseline" => st.baseline.clone(),
                "direction" => st.direction.clone(),
                "fontKerning" => st.kerning.clone(),
                "letterSpacing" => st.letter_spacing.clone(),
                "wordSpacing" => st.word_spacing.clone(),
                "imageSmoothingQuality" => st.quality.clone(),
                "filter" => st.filter.clone(),
                _ => match st.other.iter().find(|(k, _)| k == name) {
                    Some((_, v)) => v.clone(),
                    None => return Out::Null,
                },
            }),
        }
    }
}

/// "nonzero" or "evenodd", as an argument
fn rule(v: Option<&Val>) -> Result<FillRule, String> {
    match v {
        None | Some(Val::Null) => Ok(FillRule::Winding),
        Some(Val::Str(s)) if s == "nonzero" => Ok(FillRule::Winding),
        Some(Val::Str(s)) if s == "evenodd" => Ok(FillRule::EvenOdd),
        _ => Err("the rule to fill by is \"nonzero\" or \"evenodd\"".into()),
    }
}

fn point(args: &[Val]) -> Result<(f64, f64), String> {
    match args {
        [x, y, ..] => Ok((x.num(), y.num())),
        _ => Err("expected x and y".into()),
    }
}

/// roundRect(x, y, width, height, radii): a number, {x, y}, or a list of 1 to 4 of them
fn round_rect(to: &mut Shape, args: &[Val], m: &Matrix) -> Result<(), String> {
    let [x, y, w, h, rest @ ..] = args else { return Err("roundRect: expected x, y, width and height".into()) };
    let one = |v: &Val| match v {
        Val::Object(_) => (v.field("x").unwrap_or(0.0), v.field("y").unwrap_or(0.0)),
        v => (v.num(), v.num()),
    };
    let r: Vec<_> = match rest.first() {
        None => vec![(0.0, 0.0)],
        Some(Val::List(l)) => l.iter().map(one).collect(),
        Some(v) => vec![one(v)],
    };
    let radii = match r[..] {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return Err("roundRect: expected 1 to 4 radii".into()),
    };
    to.round_rect(x.num(), y.num(), w.num(), h.num(), radii, m)
}

// ---- the host ----

#[derive(Default)]
pub struct Raster {
    next: u32,
    surfaces: HashMap<u32, Surface>,
    fonts: Fonts,
}

impl Raster {
    fn value_from(surfaces: &HashMap<u32, Surface>, r: &mut Reader) -> Result<Val, String> {
        Ok(match r.u8()? {
            enc::NULL => Val::Null,
            enc::NUM => Val::Num(r.f64()?),
            enc::STR => Val::Str(r.str()?),
            enc::BOOL => Val::Bool(r.u8()? != 0),
            enc::LIST => {
                let n = r.u32()?;
                Val::List((0..n).map(|_| Self::value_from(surfaces, r)).collect::<Result<_, _>>()?)
            }
            enc::OBJECT => {
                let n = r.u32()?;
                Val::Object((0..n).map(|_| Ok((r.str()?, Self::value_from(surfaces, r)?))).collect::<Result<_, String>>()?)
            }
            enc::IMAGE => {
                let (w, h) = (r.u32()?, r.u32()?);
                Val::Image(Rc::new(paint::premultiply(w, h, r.take(w as usize * h as usize * 4)?).ok_or(NO_MEMORY)?))
            }
            enc::CANVAS => {
                let s = surfaces.get(&r.u32()?).ok_or("the canvas is gone")?;
                Val::Image(Rc::new(s.pixels.clone()))
            }
            enc::PATH => {
                let n = r.u32()?;
                let mut p = Shape::default();
                for _ in 0..n {
                    let (name, argc) = (r.str()?, r.u8()?);
                    let args = (0..argc).map(|_| Self::value_from(surfaces, r)).collect::<Result<Vec<_>, _>>()?;
                    match (name.as_str(), &args[..]) {
                        ("svg", [Val::Str(s), ..]) => p.add_svg(s),
                        ("roundRect", a) => round_rect(&mut p, a, &Matrix::IDENTITY)?,
                        ("addPath", [Val::Path(o), rest @ ..]) => {
                            p.append(o, &rest.first().map_or(Matrix::IDENTITY, |m| m.matrix()));
                        }
                        (name, a) => p.add(name, &a.iter().map(Val::num).collect::<Vec<_>>(), &Matrix::IDENTITY)?,
                    }
                }
                Val::Path(p)
            }
            enc::GRADIENT => {
                let kind = r.str()?;
                let n = r.u8()?;
                let coords = (0..n).map(|_| r.f64()).collect::<Result<Vec<_>, _>>()?;
                let mut stops = vec![];
                for _ in 0..r.u32()? {
                    let (at, color) = (r.f64()?, r.str()?);
                    match color::parse(&color) {
                        Some(c) => stops.push((at, c)),
                        None => eprintln!("canvas: addColorStop: not a color: {}", color),
                    }
                }
                if kind == "radial" && coords.len() == 6 && (coords[2] < 0.0 || coords[5] < 0.0) {
                    return Err("createRadialGradient: a radius cannot be negative".into());
                }
                Val::Gradient(Rc::new(Gradient { kind, coords, stops }))
            }
            enc::PATTERN => {
                let (source, repetition) = (Self::value_from(surfaces, r)?, Self::value_from(surfaces, r)?);
                let Val::Image(image) = source else { return Ok(Val::Null) };
                let repeat = match &repetition {
                    Val::Str(s) => match s.as_str() {
                        "" | "repeat" => (true, true),
                        "repeat-x" => (true, false),
                        "repeat-y" => (false, true),
                        "no-repeat" => (false, false),
                        s => return Err(format!("createPattern: not a repetition: \"{}\"", s)),
                    },
                    _ => (true, true),
                };
                Val::Pattern(Rc::new(Tile { image, repeat }))
            }
            _ => return Err("a canvas command of an unknown kind".into()),
        })
    }

    fn run_on(surfaces: &mut HashMap<u32, Surface>, fonts: &mut Fonts, handle: u32, cmd: &[u8]) -> Result<Out, String> {
        let mut r = Reader::new(cmd);
        let (kind, name, argc) = (r.u8()?, r.str()?, r.u8()?);
        let args = (0..argc).map(|_| Self::value_from(surfaces, &mut r)).collect::<Result<Vec<_>, _>>()?;
        let s = surfaces.get_mut(&handle).ok_or("the canvas is gone")?;
        match (kind, &args[..]) {
            (enc::CALL, _) => return s.call(&name, &args, fonts),
            (enc::SET, [v, ..]) => s.set(&name, v)?,
            (enc::GET, _) => return Ok(s.get(&name)),
            (enc::RESET, [w, h, ..]) => s.resize(w.num() as u32, h.num() as u32)?,
            (enc::COPY, [Val::Image(img), ..]) => {
                s.resize(img.width(), img.height())?;
                s.pixels.data_mut().copy_from_slice(img.data());
            }
            _ => return Err("a canvas command of an unknown kind".into()),
        }
        Ok(Out::Null)
    }
}

/// Removes a surface handle from `surfaces` if dropped during a panic unwind so a half-mutated
/// canvas cannot be observed by surviving tasks after `catch_native` converts the panic to a hotel Error.
struct DropSurfaceOnPanic<'a> {
    surfaces: &'a mut HashMap<u32, Surface>,
    handle: u32,
    ok: bool,
}
impl Drop for DropSurfaceOnPanic<'_> {
    fn drop(&mut self) {
        if !self.ok {
            self.surfaces.remove(&self.handle);
        }
    }
}

impl CanvasHost for Raster {
    fn create(&mut self, width: u32, height: u32) -> Result<u32, String> {
        self.next += 1;
        self.surfaces.insert(self.next, Surface::new(width, height)?);
        Ok(self.next)
    }
    fn draw(&mut self, handle: u32, cmd: &[u8]) {
        // as hotel.js does, a command that throws in a browser is a warning, it may be drawn later than
        // the script gave it; a Rust panic drops the corrupted surface and unwinds to Vm::invoke
        let res = {
            let mut guard = DropSurfaceOnPanic { surfaces: &mut self.surfaces, handle, ok: false };
            let r = Self::run_on(guard.surfaces, &mut self.fonts, handle, cmd);
            guard.ok = true;
            r
        };
        if let Err(e) = res {
            eprintln!("canvas: {}", e);
        }
    }
    fn read(&mut self, handle: u32, cmd: &[u8]) -> Vec<u8> {
        let res = {
            let mut guard = DropSurfaceOnPanic { surfaces: &mut self.surfaces, handle, ok: false };
            let r = Self::run_on(guard.surfaces, &mut self.fonts, handle, cmd);
            guard.ok = true;
            r
        };
        let mut w = Writer::default();
        match res {
            Ok(v) => v.write(&mut w),
            Err(e) => {
                w.u8(enc::ERROR);
                w.str(&e);
            }
        }
        w.0
    }
    fn release(&mut self, handle: u32) {
        self.surfaces.remove(&handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_surface_on_panic_discards_only_corrupted_handle() {
        let mut r = Raster::default();
        let h1 = r.create(8, 8).unwrap();
        let h2 = r.create(8, 8).unwrap();
        let res = crate::vm::catch_native(|| {
            let _guard = DropSurfaceOnPanic { surfaces: &mut r.surfaces, handle: h1, ok: false };
            panic!("simulated tiny-skia panic");
        });
        assert!(res.is_err());
        assert!(!r.surfaces.contains_key(&h1), "panicking surface must be discarded");
        assert!(r.surfaces.contains_key(&h2), "other surfaces must remain intact");
    }
}
