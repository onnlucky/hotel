// What a canvas paints with: colors, gradients and patterns as shaders of tiny-skia, blend modes,
// blurs and the functions of `filter`.

use std::rc::Rc;

use tiny_skia::{
    BlendMode, Color, FilterQuality, GradientStop, LinearGradient, Pattern, Pixmap, Point, PremultipliedColorU8, RadialGradient, Shader,
    SpreadMode, SweepGradient, Transform,
};

use crate::color::{self, Rgba};

use super::font::length;
use super::path::Matrix;

pub struct Gradient {
    pub kind: String,
    pub coords: Vec<f64>,
    pub stops: Vec<(f64, Rgba)>,
}

/// an image that repeats, or not, in x and y
pub struct Tile {
    pub image: Rc<Pixmap>,
    pub repeat: (bool, bool),
}

#[derive(Clone)]
pub enum Style {
    Color(Rgba),
    Gradient(Rc<Gradient>),
    Pattern(Rc<Tile>),
}

pub fn skia_color(c: Rgba, alpha: f64) -> Color {
    let f = |v: u8| v as f32 / 255.0;
    Color::from_rgba(f(c.r), f(c.g), f(c.b), (c.a * alpha as f32).clamp(0.0, 1.0)).unwrap_or(Color::TRANSPARENT)
}

impl Style {
    /// in the space of the path it paints; None when it paints nothing
    pub fn shader(&self, alpha: f64, quality: FilterQuality) -> Option<Shader<'_>> {
        Some(match self {
            Style::Color(c) => Shader::SolidColor(skia_color(*c, alpha)),
            Style::Gradient(g) => {
                let mut stops = g.stops.clone();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                let stops: Vec<_> = stops.iter().map(|(at, c)| GradientStop::new(*at as f32, skia_color(*c, alpha))).collect();
                let c: Vec<f32> = g.coords.iter().map(|c| *c as f32).collect();
                let p = |i: usize| Point::from_xy(c[i], c[i + 1]);
                let id = Transform::identity();
                match (g.kind.as_str(), c.len()) {
                    ("linear", 4) if p(0) != p(2) => LinearGradient::new(p(0), p(2), stops, SpreadMode::Pad, id)?,
                    ("radial", 6) if p(0) != p(3) || c[2] != c[5] => {
                        RadialGradient::new(p(0), c[2], p(3), c[5], stops, SpreadMode::Pad, id)?
                    }
                    ("conic", 3) => {
                        let turn = Transform::from_rotate_at(c[0].to_degrees(), c[1], c[2]);
                        SweepGradient::new(p(1), 0.0, 360.0, stops, SpreadMode::Pad, turn)?
                    }
                    _ => return None,
                }
            }
            Style::Pattern(t) => Pattern::new((*t.image).as_ref(), SpreadMode::Repeat, quality, alpha as f32, Transform::identity()),
        })
    }
}

pub const BLENDS: &[(&str, BlendMode)] = &[
    ("source-over", BlendMode::SourceOver), ("source-in", BlendMode::SourceIn), ("source-out", BlendMode::SourceOut),
    ("source-atop", BlendMode::SourceAtop), ("destination-over", BlendMode::DestinationOver),
    ("destination-in", BlendMode::DestinationIn), ("destination-out", BlendMode::DestinationOut),
    ("destination-atop", BlendMode::DestinationAtop), ("lighter", BlendMode::Plus), ("copy", BlendMode::Source),
    ("xor", BlendMode::Xor), ("multiply", BlendMode::Multiply), ("screen", BlendMode::Screen), ("overlay", BlendMode::Overlay),
    ("darken", BlendMode::Darken), ("lighten", BlendMode::Lighten), ("color-dodge", BlendMode::ColorDodge),
    ("color-burn", BlendMode::ColorBurn), ("hard-light", BlendMode::HardLight), ("soft-light", BlendMode::SoftLight),
    ("difference", BlendMode::Difference), ("exclusion", BlendMode::Exclusion), ("hue", BlendMode::Hue),
    ("saturation", BlendMode::Saturation), ("color", BlendMode::Color), ("luminosity", BlendMode::Luminosity),
];

/// whether drawing nothing somewhere changes what is there: then all of the canvas is blended
pub fn unbounded(b: BlendMode) -> bool {
    matches!(b, BlendMode::Source | BlendMode::SourceIn | BlendMode::SourceOut | BlendMode::DestinationIn | BlendMode::DestinationAtop)
}

/// whether less of the source is the same as less of the change: no source, no change
pub fn scales(b: BlendMode) -> bool {
    matches!(b, BlendMode::SourceOver | BlendMode::DestinationOver | BlendMode::DestinationOut | BlendMode::SourceAtop | BlendMode::Xor | BlendMode::Plus)
}

// ---- pixels ----

/// 4 bytes a pixel, not premultiplied, as a Pixmap
pub fn premultiply(width: u32, height: u32, rgba: &[u8]) -> Option<Pixmap> {
    let mut p = Pixmap::new(width, height)?;
    for (to, c) in p.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
        let a = c[3] as u32;
        for i in 0..3 {
            to[i] = ((c[i] as u32 * a + 127) / 255) as u8;
        }
        to[3] = c[3];
    }
    Some(p)
}

/// a premultiplied pixel, not premultiplied
pub fn unmultiply(c: &[u8]) -> [u8; 4] {
    let a = c[3] as u32;
    if a == 0 {
        return [0; 4];
    }
    let f = |v: u8| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}

/// half the size, each pixel the mean of four
fn half(p: &Pixmap) -> Option<Pixmap> {
    let (w, h) = (p.width(), p.height());
    let mut out = Pixmap::new(w.div_ceil(2), h.div_ceil(2))?;
    let (ow, data) = (out.width(), p.data());
    for (i, to) in out.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % ow * 2, i as u32 / ow * 2);
        let at = |x: u32, y: u32| ((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize;
        let from = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
        for (c, v) in to.iter_mut().enumerate() {
            *v = ((from.iter().map(|f| data[f + c] as u32).sum::<u32>() + 2) / 4) as u8;
        }
    }
    Some(out)
}

/// an image made smaller, by halves, while it is drawn at less than half its size
pub fn shrink(image: Rc<Pixmap>, scale: (f64, f64)) -> Rc<Pixmap> {
    let mut s = scale.0.max(scale.1);
    let mut image = image;
    while s <= 0.5 && s > 0.0 && image.width().max(image.height()) > 1 {
        let Some(h) = half(&image) else { break };
        image = Rc::new(h);
        s *= 2.0;
    }
    image
}

/// a gaussian blur; what is outside the pixmap is transparent
pub fn blur(p: &mut Pixmap, sigma: f64) {
    if !sigma.is_finite() || sigma < 0.01 {
        return;
    }
    let (w, h) = (p.width() as usize, p.height() as usize);
    if w == 0 || h == 0 {
        return;
    }
    let sigma = sigma.min(256.0);
    let r = (sigma * 3.0).ceil() as usize;
    let mut kernel: Vec<f32> = (0..=2 * r).map(|i| (-(i as f64 - r as f64).powi(2) / (2.0 * sigma * sigma)).exp() as f32).collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let from: Vec<[f32; 4]> = p.data().as_chunks::<4>().0.iter().map(|c| c.map(f32::from)).collect();
    // each row, then each column
    let pass = |from: &[[f32; 4]], lines: usize, len: usize, step: usize, next: usize| {
        let mut to = vec![[0f32; 4]; from.len()];
        for line in 0..lines {
            // from the first to the last pixel that is not transparent
            let at = |i: usize| line * next + i * step;
            let Some(first) = (0..len).find(|i| from[at(*i)][3] > 0.0) else { continue };
            let last = (0..len).rev().find(|i| from[at(*i)][3] > 0.0).unwrap();
            for i in first.saturating_sub(r)..=(last + r).min(len - 1) {
                let mut sum = [0f32; 4];
                for j in i.saturating_sub(r).max(first)..=(i + r).min(last) {
                    let (c, k) = (from[at(j)], kernel[j + r - i]);
                    (0..4).for_each(|n| sum[n] += c[n] * k);
                }
                to[at(i)] = sum;
            }
        }
        to
    };
    let rows = pass(&from, h, w, 1, w);
    let done = pass(&rows, w, h, w, 1);
    for (to, c) in p.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(done) {
        let a = c[3].round().min(255.0);
        (0..4).for_each(|i| to[i] = c[i].round().min(a) as u8);
    }
}

/// the shape of p in one color
pub fn tint(p: &mut Pixmap, c: Rgba) {
    let c = skia_color(c, 1.0);
    let alpha = c.alpha();
    for px in p.pixels_mut() {
        let a = px.alpha() as f32 * alpha;
        let f = |v: f32| (v * a).round() as u8;
        *px = PremultipliedColorU8::from_rgba(f(c.red()), f(c.green()), f(c.blue()), a.round() as u8).unwrap_or(PremultipliedColorU8::TRANSPARENT);
    }
}

// ---- filter ----

pub struct Shadow {
    pub color: Rgba,
    pub sigma: f64,
    pub offset: (f64, f64),
}

pub enum Filter {
    Blur(f64),
    Shadow(Shadow),
    /// rows of r, g, b and a constant
    Matrix([[f64; 4]; 3]),
    Opacity(f64),
}

/// "blur(4px) contrast(120%)"; None when it is not a filter
pub fn filters(text: &str) -> Option<Vec<Filter>> {
    let mut rest = text.trim();
    let mut out = vec![];
    if rest == "none" {
        return Some(out);
    }
    while !rest.is_empty() {
        let (name, after) = rest.split_once('(')?;
        // up to its closing bracket, past those inside
        let mut depth = 1;
        let end = after.find(|c| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            depth == 0
        })?;
        let arg = after[..end].trim();
        rest = after[end + 1..].trim_start();
        let amount = || -> Option<f64> {
            let v = match arg.strip_suffix('%') {
                _ if arg.is_empty() => 1.0,
                Some(n) => n.parse::<f64>().ok()? / 100.0,
                None => arg.parse::<f64>().ok()?,
            };
            (v >= 0.0).then_some(v)
        };
        let gray = |k: f64| luma(|i, j| if i == j { k } else { 0.0 }, 1.0 - k);
        out.push(match name.trim() {
            "blur" => Filter::Blur(if arg.is_empty() || arg == "0" { 0.0 } else { length(arg, 10.0).filter(|v| v.is_finite() && *v >= 0.0)? }),
            "brightness" => scaled(amount()?, 0.0),
            "contrast" => scaled(amount()?, 0.5 - 0.5 * amount()?),
            "invert" => {
                let v = amount()?.min(1.0);
                scaled(1.0 - 2.0 * v, v)
            }
            "opacity" => Filter::Opacity(amount()?.min(1.0)),
            "grayscale" => gray(1.0 - amount()?.min(1.0)),
            "saturate" => gray(amount()?),
            "sepia" => {
                let k = 1.0 - amount()?.min(1.0);
                const S: [[f64; 3]; 3] = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
                let at = |i: usize, j: usize| S[i][j] * (1.0 - k) + if i == j { k } else { 0.0 };
                Filter::Matrix(std::array::from_fn(|i| [at(i, 0), at(i, 1), at(i, 2), 0.0]))
            }
            "hue-rotate" => {
                let (s, c) = if arg.is_empty() { (0.0, 1.0) } else { color::angle(arg)?.sin_cos() };
                const S: [[f64; 3]; 3] = [[-0.213, -0.715, 0.928], [0.143, 0.140, -0.283], [-0.787, 0.715, 0.072]];
                luma(|i, j| (if i == j { c } else { 0.0 }) + s * S[i][j], 1.0 - c)
            }
            "drop-shadow" => {
                // lengths, and a color before or after them
                let (mut lengths, mut color, mut word) = (vec![], Rgba::BLACK, String::new());
                let mut depth = 0;
                for c in arg.chars().chain([' ']) {
                    depth += (c == '(') as i32 - (c == ')') as i32;
                    if !c.is_whitespace() || depth > 0 {
                        word.push(c);
                    } else if !word.is_empty() {
                        match if word == "0" { Some(0.0) } else { length(&word, 10.0) } {
                            Some(l) => lengths.push(l),
                            None => color = color::parse(&word)?,
                        }
                        word.clear();
                    }
                }
                if !(2..=3).contains(&lengths.len()) || !lengths.iter().all(|v| v.is_finite()) {
                    return None;
                }
                let sigma = lengths.get(2).copied().unwrap_or(0.0);
                if sigma < 0.0 {
                    return None;
                }
                Filter::Shadow(Shadow { color, sigma, offset: (lengths[0], lengths[1]) })
            }
            _ => return None,
        });
    }
    Some(out)
}

fn scaled(k: f64, add: f64) -> Filter {
    Filter::Matrix(std::array::from_fn(|i| std::array::from_fn(|j| if i == j { k } else if j == 3 { add } else { 0.0 })))
}

/// `part` and a share of how light a color is
fn luma(part: impl Fn(usize, usize) -> f64, share: f64) -> Filter {
    const L: [f64; 3] = [0.213, 0.715, 0.072];
    let at = |i: usize, j: usize| part(i, j) + share * L[j];
    Filter::Matrix(std::array::from_fn(|i| [at(i, 0), at(i, 1), at(i, 2), 0.0]))
}

impl Filter {
    /// how far around what is drawn it draws
    pub fn margin(&self) -> f64 {
        match self {
            Filter::Blur(s) => s * 3.0,
            Filter::Shadow(s) => s.sigma * 3.0 + s.offset.0.abs().max(s.offset.1.abs()),
            _ => 0.0,
        }
    }

    pub fn apply(&self, p: &mut Pixmap) {
        match self {
            Filter::Blur(s) => blur(p, *s),
            Filter::Opacity(o) => p.data_mut().iter_mut().for_each(|v| *v = (*v as f64 * o).round() as u8),
            Filter::Shadow(s) => {
                let mut shadow = p.clone();
                blur(&mut shadow, s.sigma);
                tint(&mut shadow, s.color);
                let paint = tiny_skia::PixmapPaint { blend_mode: BlendMode::DestinationOver, quality: FilterQuality::Bilinear, ..Default::default() };
                let at = Matrix::translate(s.offset.0, s.offset.1).skia();
                p.draw_pixmap(0, 0, shadow.as_ref(), &paint, at, None);
            }
            Filter::Matrix(m) => {
                for c in p.data_mut().as_chunks_mut::<4>().0.iter_mut().filter(|c| c[3] != 0) {
                    let a = c[3] as f64;
                    let v: [f64; 3] = std::array::from_fn(|i| c[i] as f64 / a);
                    for i in 0..3 {
                        let n = m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2] + m[i][3];
                        c[i] = (n.clamp(0.0, 1.0) * a).round() as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_handles_huge_and_non_finite_sigma_without_panicking() {
        let mut p = Pixmap::new(4, 4).unwrap();
        p.data_mut()[0..4].copy_from_slice(&[255, 0, 0, 255]);
        blur(&mut p, f64::NAN);
        blur(&mut p, f64::INFINITY);
        blur(&mut p, -5.0);
        blur(&mut p, 1e30);
    }
}
