// Paths of a canvas: the points in f64, as the methods of a CanvasRenderingContext2D and a Path2D
// add them, and as the text of an SVG path does.

use std::f64::consts::{FRAC_PI_4, PI, TAU};

use tiny_skia::{Path, PathBuilder, PathSegment, Transform};

/// x' = a x + c y + e, y' = b x + d y + f
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Matrix {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Matrix {
    pub const IDENTITY: Matrix = Matrix::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);

    pub const fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Matrix {
        Matrix { a, b, c, d, e, f }
    }
    pub fn translate(x: f64, y: f64) -> Matrix {
        Matrix::new(1.0, 0.0, 0.0, 1.0, x, y)
    }
    pub fn scale(x: f64, y: f64) -> Matrix {
        Matrix::new(x, 0.0, 0.0, y, 0.0, 0.0)
    }
    pub fn rotate(angle: f64) -> Matrix {
        let (s, c) = angle.sin_cos();
        Matrix::new(c, s, -s, c, 0.0, 0.0)
    }
    /// first m, then self
    pub fn then_in(&self, m: &Matrix) -> Matrix {
        Matrix {
            a: self.a * m.a + self.c * m.b,
            b: self.b * m.a + self.d * m.b,
            c: self.a * m.c + self.c * m.d,
            d: self.b * m.c + self.d * m.d,
            e: self.a * m.e + self.c * m.f + self.e,
            f: self.b * m.e + self.d * m.f + self.f,
        }
    }
    pub fn apply(&self, p: Pt) -> Pt {
        (self.a * p.0 + self.c * p.1 + self.e, self.b * p.0 + self.d * p.1 + self.f)
    }
    pub fn invert(&self) -> Option<Matrix> {
        let det = self.a * self.d - self.b * self.c;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        Some(Matrix {
            a: self.d / det,
            b: -self.b / det,
            c: -self.c / det,
            d: self.a / det,
            e: (self.c * self.f - self.d * self.e) / det,
            f: (self.b * self.e - self.a * self.f) / det,
        })
    }
    pub fn skia(&self) -> Transform {
        Transform::from_row(self.a as f32, self.b as f32, self.c as f32, self.d as f32, self.e as f32, self.f as f32)
    }
}

pub type Pt = (f64, f64);

#[derive(Clone, Copy, Debug)]
pub enum Seg {
    Move(Pt),
    Line(Pt),
    Quad(Pt, Pt),
    Cubic(Pt, Pt, Pt),
    Close,
}

/// a path; its points are where the matrix given with each part put them
#[derive(Clone, Default, Debug)]
pub struct Shape {
    pub segs: Vec<Seg>,
    /// where the subpath starts, and where it is
    start: Pt,
    last: Pt,
}

impl Shape {
    fn push(&mut self, s: Seg, to: Pt) {
        self.segs.push(s);
        self.last = to;
    }
    fn move_to(&mut self, p: Pt) {
        self.push(Seg::Move(p), p);
        self.start = p;
    }
    /// there is a subpath to add to: a new one from p when there was none, one from where the last
    /// started after closing it
    fn ensure(&mut self, p: Pt) {
        match self.segs.last() {
            None => self.move_to(p),
            Some(Seg::Close) => self.move_to(self.start),
            _ => {}
        }
    }
    fn line_to(&mut self, p: Pt) {
        if self.segs.is_empty() {
            return self.move_to(p);
        }
        self.ensure(p);
        self.push(Seg::Line(p), p);
    }
    fn cubic_to(&mut self, a: Pt, b: Pt, p: Pt) {
        self.ensure(a);
        self.push(Seg::Cubic(a, b, p), p);
    }
    fn close(&mut self) {
        if !matches!(self.segs.last(), None | Some(Seg::Close)) {
            self.push(Seg::Close, self.start);
        }
    }

    /// add a part, a method of a Path2D or a context, its points moved by m; Err when a browser throws
    pub fn add(&mut self, name: &str, a: &[f64], m: &Matrix) -> Result<(), String> {
        let need = match name {
            "closePath" => 0,
            "moveTo" | "lineTo" => 2,
            "quadraticCurveTo" | "rect" => 4,
            "arcTo" | "arc" => 5,
            "bezierCurveTo" => 6,
            "ellipse" => 7,
            _ => return Err(format!("a path has no '{}'", name)),
        };
        if a.len() < need {
            return Err(format!("{}: expected {} numbers", name, need));
        }
        // a part with a number that is not finite is ignored
        if a[..need].iter().any(|n| !n.is_finite()) {
            return Ok(());
        }
        let at = |i: usize| m.apply((a[i], a[i + 1]));
        match name {
            "closePath" => self.close(),
            "moveTo" => self.move_to(at(0)),
            "lineTo" => self.line_to(at(0)),
            "quadraticCurveTo" => {
                self.ensure(at(0));
                self.push(Seg::Quad(at(0), at(2)), at(2));
            }
            "bezierCurveTo" => self.cubic_to(at(0), at(2), at(4)),
            "rect" => self.rect(a[0], a[1], a[2], a[3], m),
            "arcTo" => return self.arc_to((a[0], a[1]), (a[2], a[3]), a[4], m),
            "arc" => {
                let ccw = a.get(5).is_some_and(|c| *c != 0.0);
                return self.ellipse((a[0], a[1]), (a[2], a[2]), 0.0, a[3], a[4], ccw, m);
            }
            _ => {
                let ccw = a.get(7).is_some_and(|c| *c != 0.0);
                return self.ellipse((a[0], a[1]), (a[2], a[3]), a[4], a[5], a[6], ccw, m);
            }
        }
        Ok(())
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, m: &Matrix) {
        self.move_to(m.apply((x, y)));
        self.line_to(m.apply((x + w, y)));
        self.line_to(m.apply((x + w, y + h)));
        self.line_to(m.apply((x, y + h)));
        self.close();
    }

    #[allow(clippy::too_many_arguments)]
    fn ellipse(&mut self, c: Pt, r: Pt, rotation: f64, from: f64, to: f64, ccw: bool, m: &Matrix) -> Result<(), String> {
        if r.0 < 0.0 || r.1 < 0.0 {
            return Err("a radius cannot be negative".into());
        }
        let turn = to - from;
        let sweep = if ccw {
            if turn <= -TAU { -TAU } else if turn > 0.0 { -(TAU - turn % TAU) } else { turn }
        } else if turn >= TAU {
            TAU
        } else if turn < 0.0 {
            TAU - -turn % TAU
        } else {
            turn
        };
        // a turn as a browser has it, in f32: what is a rounding error short of one is one
        let sweep = if turn != 0.0 && sweep.abs() < 1e-6 && turn.abs() > 1.0 { TAU.copysign(sweep) } else { sweep };
        let unit = m.then_in(&Matrix::translate(c.0, c.1)).then_in(&Matrix::rotate(rotation)).then_in(&Matrix::scale(r.0, r.1));
        self.line_to(unit.apply((from.cos(), from.sin())));
        self.unit_arc(&unit, from, sweep);
        Ok(())
    }

    /// an arc of the unit circle, moved by unit, from the angle `from` where the path is
    fn unit_arc(&mut self, unit: &Matrix, from: f64, sweep: f64) {
        let n = (sweep.abs() / FRAC_PI_4 - 1e-9).ceil().max(0.0) as usize;
        let step = sweep / n.max(1) as f64;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n {
            let (s0, c0) = (from + step * i as f64).sin_cos();
            let (s1, c1) = (from + step * (i + 1) as f64).sin_cos();
            self.cubic_to(
                unit.apply((c0 - k * s0, s0 + k * c0)),
                unit.apply((c1 + k * s1, s1 - k * c1)),
                unit.apply((c1, s1)),
            );
        }
    }

    fn arc_to(&mut self, p1: Pt, p2: Pt, r: f64, m: &Matrix) -> Result<(), String> {
        if r < 0.0 {
            return Err("a radius cannot be negative".into());
        }
        let Some(inv) = m.invert() else { return Ok(()) };
        self.ensure(m.apply(p1));
        let p0 = inv.apply(self.last);
        let (u, v) = ((p0.0 - p1.0, p0.1 - p1.1), (p2.0 - p1.0, p2.1 - p1.1));
        let (lu, lv) = (u.0.hypot(u.1), v.0.hypot(v.1));
        let cross = u.0 * v.1 - u.1 * v.0;
        if r == 0.0 || lu < 1e-12 || lv < 1e-12 || cross.abs() < 1e-9 * lu * lv {
            self.line_to(m.apply(p1));
            return Ok(());
        }
        let half = (((u.0 * v.0 + u.1 * v.1) / (lu * lv)).clamp(-1.0, 1.0)).acos() / 2.0;
        let (along, out) = (r / half.tan(), r / half.sin());
        let (u, v) = ((u.0 / lu, u.1 / lu), (v.0 / lv, v.1 / lv));
        let mid = (u.0 + v.0, u.1 + v.1);
        let lm = mid.0.hypot(mid.1);
        let c = (p1.0 + mid.0 / lm * out, p1.1 + mid.1 / lm * out);
        let (t0, t1) = ((p1.0 + u.0 * along, p1.1 + u.1 * along), (p1.0 + v.0 * along, p1.1 + v.1 * along));
        let from = (t0.1 - c.1).atan2(t0.0 - c.0);
        let mut sweep = (t1.1 - c.1).atan2(t1.0 - c.0) - from;
        if sweep > PI {
            sweep -= TAU;
        } else if sweep < -PI {
            sweep += TAU;
        }
        self.line_to(m.apply(t0));
        self.unit_arc(&m.then_in(&Matrix::translate(c.0, c.1)).then_in(&Matrix::scale(r, r)), from, sweep);
        Ok(())
    }

    /// radii: x and y of the top left, top right, bottom right and bottom left corner
    pub fn round_rect(&mut self, x: f64, y: f64, w: f64, h: f64, radii: [Pt; 4], m: &Matrix) -> Result<(), String> {
        if radii.iter().any(|r| r.0 < 0.0 || r.1 < 0.0) {
            return Err("a radius cannot be negative".into());
        }
        if ![x, y, w, h].iter().chain(radii.iter().flat_map(|r| [&r.0, &r.1])).all(|n| n.is_finite()) {
            return Ok(());
        }
        // radii too large for a side: all smaller, in proportion
        let [tl, tr, br, bl] = radii;
        let fit = |side: f64, sum: f64| if sum > 0.0 { side.abs() / sum } else { f64::INFINITY };
        let s = fit(w, tl.0 + tr.0).min(fit(w, bl.0 + br.0)).min(fit(h, tl.1 + bl.1)).min(fit(h, tr.1 + br.1)).min(1.0);
        let (dx, dy) = (w.signum(), h.signum());
        let [tl, tr, br, bl] = [tl, tr, br, bl].map(|r| (r.0 * s * dx, r.1 * s * dy));
        const K: f64 = 1.0 - 0.552_284_749_830_793_4;
        let p = |x: f64, y: f64| m.apply((x, y));
        let (r, b) = (x + w, y + h);
        self.move_to(p(x + tl.0, y));
        self.line_to(p(r - tr.0, y));
        self.cubic_to(p(r - tr.0 * K, y), p(r, y + tr.1 * K), p(r, y + tr.1));
        self.line_to(p(r, b - br.1));
        self.cubic_to(p(r, b - br.1 * K), p(r - br.0 * K, b), p(r - br.0, b));
        self.line_to(p(x + bl.0, b));
        self.cubic_to(p(x + bl.0 * K, b), p(x, b - bl.1 * K), p(x, b - bl.1));
        self.line_to(p(x, y + tl.1));
        self.cubic_to(p(x, y + tl.1 * K), p(x + tl.0 * K, y), p(x + tl.0, y));
        self.close();
        // what follows starts at the corner
        self.start = p(x, y);
        self.last = self.start;
        Ok(())
    }

    pub fn append(&mut self, other: &Shape, m: &Matrix) {
        for s in &other.segs {
            self.segs.push(match *s {
                Seg::Move(p) => Seg::Move(m.apply(p)),
                Seg::Line(p) => Seg::Line(m.apply(p)),
                Seg::Quad(a, p) => Seg::Quad(m.apply(a), m.apply(p)),
                Seg::Cubic(a, b, p) => Seg::Cubic(m.apply(a), m.apply(b), m.apply(p)),
                Seg::Close => Seg::Close,
            });
        }
        if !other.segs.is_empty() {
            self.start = m.apply(other.start);
            self.last = m.apply(other.last);
        }
    }

    pub fn transformed(&self, m: &Matrix) -> Shape {
        let mut s = Shape::default();
        s.append(self, m);
        s
    }

    /// for tiny-skia; None when there is nothing to draw
    pub fn skia(&self) -> Option<Path> {
        let mut b = PathBuilder::new();
        let f = |p: Pt| (p.0 as f32, p.1 as f32);
        for s in &self.segs {
            match *s {
                Seg::Move(p) => b.move_to(f(p).0, f(p).1),
                Seg::Line(p) => b.line_to(f(p).0, f(p).1),
                Seg::Quad(a, p) => b.quad_to(f(a).0, f(a).1, f(p).0, f(p).1),
                Seg::Cubic(a, c, p) => b.cubic_to(f(a).0, f(a).1, f(c).0, f(c).1, f(p).0, f(p).1),
                Seg::Close => b.close(),
            }
        }
        b.finish()
    }

    pub fn from_skia(path: &Path) -> Shape {
        let mut out = Shape::default();
        let f = |p: tiny_skia::Point| (p.x as f64, p.y as f64);
        for s in path.segments() {
            match s {
                PathSegment::MoveTo(p) => out.move_to(f(p)),
                PathSegment::LineTo(p) => out.line_to(f(p)),
                PathSegment::QuadTo(a, p) => out.push(Seg::Quad(f(a), f(p)), f(p)),
                PathSegment::CubicTo(a, b, p) => out.push(Seg::Cubic(f(a), f(b), f(p)), f(p)),
                PathSegment::Close => out.close(),
            }
        }
        out
    }

    /// whether p is in the path, or on its edge
    pub fn contains(&self, p: Pt, evenodd: bool) -> bool {
        let mut winding = 0i32;
        let mut on = false;
        let mut edge = |a: Pt, b: Pt| {
            let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
            let dot = (p.0 - a.0) * (p.0 - b.0) + (p.1 - a.1) * (p.1 - b.1);
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            on |= cross.abs() <= 1e-9 * len.max(1.0) && dot <= 0.0;
            if a.1 <= p.1 && b.1 > p.1 && cross > 0.0 {
                winding += 1;
            } else if a.1 > p.1 && b.1 <= p.1 && cross < 0.0 {
                winding -= 1;
            }
        };
        let (mut start, mut last) = ((0.0, 0.0), (0.0, 0.0));
        const STEPS: usize = 32;
        for s in &self.segs {
            match *s {
                Seg::Move(q) => {
                    edge(last, start);
                    (start, last) = (q, q);
                }
                Seg::Line(q) => {
                    edge(last, q);
                    last = q;
                }
                Seg::Quad(a, q) => {
                    let from = last;
                    for i in 1..=STEPS {
                        let t = i as f64 / STEPS as f64;
                        let u = 1.0 - t;
                        let at = |f: f64, a: f64, q: f64| u * u * f + 2.0 * u * t * a + t * t * q;
                        let next = if i == STEPS { q } else { (at(from.0, a.0, q.0), at(from.1, a.1, q.1)) };
                        edge(last, next);
                        last = next;
                    }
                }
                Seg::Cubic(a, b, q) => {
                    let from = last;
                    for i in 1..=STEPS {
                        let t = i as f64 / STEPS as f64;
                        let u = 1.0 - t;
                        let at = |f: f64, a: f64, b: f64, q: f64| {
                            u * u * u * f + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * q
                        };
                        let next = if i == STEPS { q } else { (at(from.0, a.0, b.0, q.0), at(from.1, a.1, b.1, q.1)) };
                        edge(last, next);
                        last = next;
                    }
                }
                Seg::Close => {
                    edge(last, start);
                    last = start;
                }
            }
        }
        edge(last, start);
        !self.segs.is_empty() && (on || if evenodd { winding % 2 != 0 } else { winding != 0 })
    }

    /// add the path of an SVG path ("M 0 0 L 10 10 z"), up to where it is wrong, as in a browser
    pub fn add_svg(&mut self, text: &str) {
        let mut r = Svg { b: text.as_bytes(), at: 0 };
        let id = Matrix::IDENTITY;
        let mut cmd = 0u8;
        // the control point before this, for S and T
        let mut control: Option<(u8, Pt)> = None;
        loop {
            r.space();
            match r.b.get(r.at) {
                None => return,
                Some(c) if c.is_ascii_alphabetic() => {
                    cmd = *c;
                    r.at += 1;
                }
                // more numbers: the same command again, after a move a line
                Some(_) => match cmd {
                    b'M' => cmd = b'L',
                    b'm' => cmd = b'l',
                    0 | b'Z' | b'z' => return,
                    _ => {}
                },
            }
            if self.segs.is_empty() && !matches!(cmd, b'M' | b'm') {
                return;
            }
            let from = self.last;
            let o = if cmd.is_ascii_lowercase() { from } else { (0.0, 0.0) };
            let kind = cmd.to_ascii_uppercase();
            let count = match kind {
                b'Z' => 0,
                b'H' | b'V' => 1,
                b'M' | b'L' | b'T' => 2,
                b'S' | b'Q' => 4,
                b'C' => 6,
                b'A' => 7,
                _ => return,
            };
            let mut n = [0.0; 7];
            for (i, slot) in n[..count].iter_mut().enumerate() {
                let v = if kind == b'A' && (i == 3 || i == 4) { r.flag() } else { r.number() };
                let Some(v) = v else { return };
                *slot = v;
            }
            let p = |i: usize| (n[i] + o.0, n[i + 1] + o.1);
            let mirror = |k: u8| match control {
                Some((c, q)) if c == k => (2.0 * from.0 - q.0, 2.0 * from.1 - q.1),
                _ => from,
            };
            let mut next = None;
            match kind {
                b'Z' => self.close(),
                b'M' => self.move_to(p(0)),
                b'L' => self.line_to(p(0)),
                b'H' => self.line_to((n[0] + o.0, from.1)),
                b'V' => self.line_to((from.0, n[0] + o.1)),
                b'C' | b'S' => {
                    let (a, i) = if kind == b'C' { (p(0), 2) } else { (mirror(b'C'), 0) };
                    self.cubic_to(a, p(i), p(i + 2));
                    next = Some((b'C', p(i)));
                }
                b'Q' | b'T' => {
                    let (a, i) = if kind == b'Q' { (p(0), 2) } else { (mirror(b'Q'), 0) };
                    self.ensure(a);
                    self.push(Seg::Quad(a, p(i)), p(i));
                    next = Some((b'Q', a));
                }
                _ => self.svg_arc((n[0].abs(), n[1].abs()), n[2].to_radians(), n[3] != 0.0, n[4] != 0.0, p(5), &id),
            }
            control = next;
        }
    }

    /// an arc by its end point, as SVG has it (F.6.5 of its specification)
    fn svg_arc(&mut self, r: Pt, rotation: f64, large: bool, cw: bool, to: Pt, m: &Matrix) {
        let from = self.last;
        if from == to {
            return;
        }
        if r.0 == 0.0 || r.1 == 0.0 {
            return self.line_to(to);
        }
        let (s, c) = rotation.sin_cos();
        let (hx, hy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
        let (x, y) = (c * hx + s * hy, -s * hx + c * hy);
        let over = (x / r.0).powi(2) + (y / r.1).powi(2);
        let r = if over > 1.0 { (r.0 * over.sqrt(), r.1 * over.sqrt()) } else { r };
        let d = (r.0 * y).powi(2) + (r.1 * x).powi(2);
        let k = (((r.0 * r.1).powi(2) - d) / d).max(0.0).sqrt() * if large == cw { -1.0 } else { 1.0 };
        let (cx, cy) = (k * r.0 * y / r.1, -k * r.1 * x / r.0);
        let center = (c * cx - s * cy + (from.0 + to.0) / 2.0, s * cx + c * cy + (from.1 + to.1) / 2.0);
        let start = ((y - cy) / r.1).atan2((x - cx) / r.0);
        let mut sweep = ((-y - cy) / r.1).atan2((-x - cx) / r.0) - start;
        if cw && sweep < 0.0 {
            sweep += TAU;
        } else if !cw && sweep > 0.0 {
            sweep -= TAU;
        }
        self.ensure(from);
        let unit = m.then_in(&Matrix::translate(center.0, center.1)).then_in(&Matrix::rotate(rotation)).then_in(&Matrix::scale(r.0, r.1));
        self.unit_arc(&unit, start, sweep);
    }
}

struct Svg<'a> {
    b: &'a [u8],
    at: usize,
}

impl Svg<'_> {
    fn space(&mut self) {
        while self.b.get(self.at).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.at += 1;
        }
    }
    fn flag(&mut self) -> Option<f64> {
        self.space();
        let v = match self.b.get(self.at)? {
            b'0' => 0.0,
            b'1' => 1.0,
            _ => return None,
        };
        self.at += 1;
        Some(v)
    }
    fn number(&mut self) -> Option<f64> {
        self.space();
        let start = self.at;
        let digits = |s: &mut Self| while s.b.get(s.at).is_some_and(|c| c.is_ascii_digit()) { s.at += 1 };
        if matches!(self.b.get(self.at), Some(b'+' | b'-')) {
            self.at += 1;
        }
        digits(self);
        if self.b.get(self.at) == Some(&b'.') {
            self.at += 1;
            digits(self);
        }
        if matches!(self.b.get(self.at), Some(b'e' | b'E')) {
            let before = self.at;
            self.at += 1;
            if matches!(self.b.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.b.get(self.at).is_some_and(|c| c.is_ascii_digit()) { digits(self) } else { self.at = before }
        }
        std::str::from_utf8(&self.b[start..self.at]).ok()?.parse().ok()
    }
}
