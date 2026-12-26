// Text on a canvas: finds the fonts of the system, and gives text as a path. Characters become
// glyphs one by one, with kerning: no ligatures, no scripts that need shaping (Arabic, Devanagari),
// no right to left order, no color emoji.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ttf_parser::{Face, GlyphId, OutlineBuilder, Tag};

use super::path::{Matrix, Shape};

/// what `font` was set to: "italic bold 12px/1.5 Arial, sans-serif"
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub italic: bool,
    pub small_caps: bool,
    pub weight: u16,
    pub size: f64,
    pub families: Vec<String>,
}

impl Default for Font {
    fn default() -> Font {
        Font { italic: false, small_caps: false, weight: 400, size: 10.0, families: vec!["sans-serif".into()] }
    }
}

/// a length of CSS in pixels: "12px", "9pt"; em is the size of the font it is relative to
pub fn length(s: &str, em: f64) -> Option<f64> {
    let units = [("px", 1.0), ("pt", 96.0 / 72.0), ("pc", 16.0), ("in", 96.0), ("cm", 96.0 / 2.54), ("mm", 9.6 / 2.54),
        ("rem", 16.0), ("em", em), ("ex", em / 2.0), ("ch", em / 2.0), ("%", em / 100.0)];
    let (n, f) = units.iter().find_map(|(u, f)| s.strip_suffix(u).map(|n| (n, *f)))?;
    n.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n * f)
}

impl Font {
    /// None when it is not a font: then the canvas keeps the one it has
    pub fn parse(text: &str) -> Option<Font> {
        let mut f = Font::default();
        let mut rest = text.trim();
        loop {
            // "12px/1.5" or "12px / 1.5", then the families
            let end = rest.find(char::is_whitespace)?;
            let word = rest[..end].to_ascii_lowercase();
            rest = rest[end..].trim_start();
            match word.as_str() {
                "normal" => continue,
                "italic" | "oblique" => f.italic = true,
                "small-caps" => f.small_caps = true,
                "bold" | "bolder" => f.weight = 700,
                "lighter" => f.weight = 100,
                w if w.ends_with("condensed") || w.ends_with("expanded") => {}
                w => {
                    if let Ok(n) = w.parse::<u16>() {
                        if !(1..=1000).contains(&n) {
                            return None;
                        }
                        f.weight = n;
                        continue;
                    }
                    let size = w.split('/').next().unwrap_or(w);
                    f.size = match size {
                        "xx-small" => 9.0,
                        "x-small" => 10.0,
                        "small" => 13.0,
                        "medium" => 16.0,
                        "large" => 18.0,
                        "x-large" => 24.0,
                        "xx-large" => 32.0,
                        s => length(s, 10.0).filter(|n| *n >= 0.0)?,
                    };
                    if w.ends_with('/') || rest.starts_with('/') {
                        let after = rest.trim_start_matches('/').trim_start();
                        rest = after[after.find(char::is_whitespace)?..].trim_start();
                    }
                    break;
                }
            }
        }
        f.families = rest
            .split(',')
            .map(|n| n.trim().trim_matches(|c| c == '"' || c == '\'').split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        if f.families.iter().any(|n| n.is_empty()) {
            return None;
        }
        Some(f)
    }

    /// as a canvas gives it back
    pub fn css(&self) -> String {
        let mut s = String::new();
        if self.italic {
            s += "italic ";
        }
        if self.small_caps {
            s += "small-caps ";
        }
        match self.weight {
            400 => {}
            700 => s += "bold ",
            w => s += &format!("{} ", w),
        }
        let quote = |n: &String| if n.contains(|c: char| !(c.is_alphanumeric() || c == '-')) { format!("\"{}\"", n) } else { n.clone() };
        s + &format!("{}px {}", self.size, self.families.iter().map(quote).collect::<Vec<_>>().join(", "))
    }
}

// ---- the fonts there are ----

struct Found {
    path: PathBuf,
    index: u32,
    weight: u16,
    /// the weights a variable font has
    weights: Option<(f32, f32)>,
    italic: bool,
    /// not condensed or expanded
    normal: bool,
}

/// a font in use
pub struct Loaded {
    data: Rc<[u8]>,
    index: u32,
    variation: Option<f32>,
    em: f64,
    ascender: i16,
    descender: i16,
    /// bold or italic the font does not have, made from its glyphs
    bolder: bool,
    slant: bool,
    /// one of the fonts browsers on a mac give more room above, to look as the fonts of Microsoft do
    taller: bool,
    kerning: Vec<u16>,
}

#[derive(Default)]
pub struct Fonts {
    /// by the name of the family in lower case, once looked for
    found: Option<HashMap<String, Vec<Found>>>,
    loaded: HashMap<(PathBuf, u32, u16, bool), Option<Rc<Loaded>>>,
    /// the bytes of the font files in use (freed when Fonts is dropped)
    files: HashMap<PathBuf, Option<Rc<[u8]>>>,
}

fn dirs() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts".into(), "/Library/Fonts".into(), home.join("Library/Fonts")]
    } else if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or("C:\\Windows".into());
        vec![root.join("Fonts"), home.join("Microsoft\\Windows\\Fonts")]
    } else {
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), home.join(".fonts"), home.join(".local/share/fonts")]
    }
}

/// what the generic families of CSS are, the first the system has
fn generic(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "sans-serif" | "ui-sans-serif" => &["Helvetica", "Arial", "DejaVu Sans", "Liberation Sans", "Noto Sans"],
        "serif" | "ui-serif" => &["Times", "Times New Roman", "DejaVu Serif", "Liberation Serif", "Noto Serif"],
        "monospace" | "ui-monospace" => &["Menlo", "Courier New", "Consolas", "DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono"],
        "system-ui" | "-apple-system" | "blinkmacsystemfont" => &["System Font", ".SF NS", "Segoe UI", "Cantarell", "Ubuntu", "Noto Sans", "DejaVu Sans", "Helvetica Neue", "Helvetica"],
        "cursive" => &["Apple Chancery", "Comic Sans MS", "Snell Roundhand"],
        "fantasy" => &["Papyrus", "Impact"],
        _ => return None,
    })
}

/// where to look for a character the font does not have
const FALLBACK: &[&str] = &["Helvetica", "Lucida Grande", "Arial Unicode MS", "Apple Symbols", "Menlo", "PingFang SC", "Hiragino Sans GB",
    "Zapf Dingbats", "Segoe UI", "Segoe UI Symbol", "Microsoft YaHei", "DejaVu Sans", "Noto Sans", "Noto Sans Symbols",
    "Noto Sans Symbols2", "Noto Sans CJK SC"];

/// where the tables of the font at `offset` in a file are
fn tables(f: &mut std::fs::File, offset: u64) -> Option<Vec<u8>> {
    let mut head = [0; 12];
    f.seek(SeekFrom::Start(offset)).ok()?;
    f.read_exact(&mut head).ok()?;
    let mut records = vec![0; u16::from_be_bytes([head[4], head[5]]) as usize * 16];
    f.read_exact(&mut records).ok()?;
    Some(records)
}

/// one of them
fn table(f: &mut std::fs::File, records: &[u8], tag: &[u8; 4]) -> Option<Vec<u8>> {
    let r = records.chunks(16).find(|r| &r[..4] == tag)?;
    let u32_at = |i: usize| u32::from_be_bytes(r[i..i + 4].try_into().unwrap());
    let (at, len) = (u32_at(8) as u64, u32_at(12) as usize);
    if len > 4 << 20 {
        return None;
    }
    let mut data = vec![0; len];
    f.seek(SeekFrom::Start(at)).ok()?;
    f.read_exact(&mut data).ok()?;
    Some(data)
}

/// the fonts in a file, with the names of their families
fn look(path: &Path, out: &mut HashMap<String, Vec<Found>>) -> Option<()> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0; 12];
    f.read_exact(&mut head).ok()?;
    let mut offsets = vec![0u64];
    if &head[..4] == b"ttcf" {
        let n = u32::from_be_bytes(head[8..12].try_into().unwrap()).min(256) as usize;
        let mut b = vec![0; n * 4];
        f.read_exact(&mut b).ok()?;
        offsets = b.chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap()) as u64).collect();
    }
    for (index, offset) in offsets.into_iter().enumerate() {
        let Some(at) = tables(&mut f, offset) else { continue };
        // bitmaps, and the outlines of Apple's own fonts (hvgl: San Francisco, PingFang), are not read
        if !at.chunks(16).any(|r| [b"glyf", b"CFF ", b"CFF2"].iter().any(|t| r[..4] == t[..])) {
            continue;
        }
        let Some(data) = table(&mut f, &at, b"name") else { continue };
        let Some(names) = ttf_parser::name::Table::parse(&data) else { continue };
        let mut families: Vec<String> = vec![];
        for n in names.names {
            if n.name_id == 1 || n.name_id == 16 {
                // names in Mac Roman are plain ascii mostly
                let s = n.to_string().or_else(|| n.name.is_ascii().then(|| String::from_utf8_lossy(n.name).into_owned()));
                let s = s.unwrap_or_default().to_lowercase();
                if !s.is_empty() && !families.contains(&s) {
                    families.push(s);
                }
            }
        }
        // from OS/2, from head when it has none
        let mac = table(&mut f, &at, b"head").and_then(|h| h.get(45).copied()).unwrap_or(0);
        let (mut weight, mut italic, mut normal) = (if mac & 1 != 0 { 700 } else { 400 }, mac & 2 != 0, mac & 0x60 == 0);
        if let Some(t) = table(&mut f, &at, b"OS/2").filter(|t| t.len() >= 64) {
            weight = u16::from_be_bytes([t[4], t[5]]).clamp(1, 1000);
            // some fonts count from 1 to 9
            weight = if weight < 10 { weight * 100 } else { weight };
            normal = t[7] == 5;
            italic |= t[63] & 1 != 0 || t[62] & 2 != 0;
        }
        let weights = table(&mut f, &at, b"fvar").and_then(|t| {
            let axes = ttf_parser::fvar::Table::parse(&t)?.axes;
            axes.into_iter().find(|a| a.tag == Tag::from_bytes(b"wght")).map(|a| (a.min_value, a.max_value))
        });
        for family in families {
            out.entry(family).or_default().push(Found { path: path.into(), index: index as u32, weight, weights, italic, normal });
        }
    }
    Some(())
}

fn walk(dir: &Path, depth: usize, out: &mut HashMap<String, Vec<Found>>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            if depth < 6 {
                walk(&p, depth + 1, out);
            }
        } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["ttf", "ttc", "otf", "otc"].contains(&e.to_ascii_lowercase().as_str())) {
            look(&p, out);
        }
    }
}

/// how far weight w of a font is from the one asked, as CSS chooses: the lowest is taken
fn distance(want: u16, f: &Found) -> i32 {
    let (want, mut w) = (want as i32, f.weight as i32);
    if let Some((lo, hi)) = f.weights {
        w = want.clamp(lo as i32, hi as i32);
    }
    if w == want {
        0
    } else if (400..=500).contains(&want) {
        if w > want && w <= 500 { w - want } else if w < want { 1000 + want - w } else { 2000 + w - want }
    } else if want < 400 {
        if w < want { want - w } else { 1000 + w - want }
    } else if w > want {
        w - want
    } else {
        1000 + want - w
    }
}

impl Fonts {
    fn load(&mut self, family: &str, font: &Font) -> Option<Rc<Loaded>> {
        let found = self.found.get_or_insert_with(|| {
            let mut all = HashMap::new();
            for d in dirs() {
                walk(&d, 0, &mut all);
            }
            all
        });
        let best = found.get(&family.to_lowercase())?.iter().min_by_key(|f| (!f.normal, f.italic != font.italic, distance(font.weight, f)))?;
        let taller = cfg!(target_os = "macos") && ["times", "helvetica", "courier"].contains(&family.to_lowercase().as_str());
        let slant = font.italic && !best.italic;
        let bolder = best.weights.is_none() && font.weight >= 600 && best.weight < 600;
        let weight = if best.weights.is_some() { font.weight } else { bolder as u16 };
        let key = (best.path.clone(), best.index, weight, slant);
        if let Some(l) = self.loaded.get(&key) {
            return l.clone();
        }
        let data = self
            .files
            .entry(best.path.clone())
            .or_insert_with(|| std::fs::read(&best.path).ok().map(|b| Rc::from(b.into_boxed_slice())))
            .clone();
        let loaded = data.and_then(|data| {
            let mut face = Face::parse(&data, best.index).ok()?;
            let variation = best.weights.is_some().then_some(weight as f32);
            if let Some(w) = variation {
                face.set_variation(Tag::from_bytes(b"wght"), w);
            }
            let em = face.units_per_em() as f64;
            let ascender = face.ascender();
            let descender = face.descender();
            let kerning = kerning_lookups(&face);
            Some(Rc::new(Loaded { data, index: best.index, variation, em, ascender, descender, bolder, slant, taller, kerning }))
        });
        self.loaded.insert(key, loaded.clone());
        loaded
    }

    fn family(&mut self, name: &str, font: &Font) -> Option<Rc<Loaded>> {
        match generic(&name.to_lowercase()) {
            Some(names) => names.iter().find_map(|n| self.load(n, font)),
            None => self.load(name, font),
        }
    }

    /// the first of the families of font there is, else any
    pub fn first(&mut self, font: &Font) -> Option<Rc<Loaded>> {
        let own = font.families.iter().find_map(|n| self.family(n, font));
        own.or_else(|| self.family("serif", font)).or_else(|| self.family("sans-serif", font))
    }

    /// the glyphs of text, each from the first font that has it
    pub fn line(&mut self, text: &str, font: &Font, spacing: &Spacing) -> Option<Line> {
        let first = self.first(font)?;
        let mut line = Line { font: first.clone(), size: font.size, glyphs: vec![], width: 0.0 };
        let mut before: Option<(Rc<Loaded>, GlyphId)> = None;
        // as Chrome shapes text: word by word, a space is not kerned
        let mut space = false;
        for c in text.chars() {
            // white space is a space; what only tells how to shape text is nothing
            let c = if matches!(c, '\t' | '\n' | '\r' | '\x0b' | '\x0c') { ' ' } else { c };
            if matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}') {
                continue;
            }
            let (f, g) = self.glyph(c, font, &first);
            let scale = font.size / f.em;
            if let Some((bf, bg)) = before.as_ref().filter(|(bf, _)| spacing.kerning && Rc::ptr_eq(bf, &f) && c != ' ' && !space) {
                line.width += bf.kern(*bg, g) as f64 * scale;
            }
            let at = line.width;
            line.width += f.face().glyph_hor_advance(g).unwrap_or(0) as f64 * scale + spacing.letter;
            if c == ' ' || c == '\u{a0}' {
                line.width += spacing.word;
            }
            line.glyphs.push((f.clone(), g, at));
            before = Some((f, g));
            space = c == ' ';
        }
        Some(line)
    }

    fn glyph(&mut self, c: char, font: &Font, first: &Rc<Loaded>) -> (Rc<Loaded>, GlyphId) {
        if let Some(g) = first.face().glyph_index(c) {
            return (first.clone(), g);
        }
        for n in &font.families {
            if let Some((f, g)) = self.family(n, font).and_then(|f| f.face().glyph_index(c).map(|g| (f.clone(), g))) {
                return (f, g);
            }
        }
        for n in FALLBACK {
            if let Some((f, g)) = self.load(n, font).and_then(|f| f.face().glyph_index(c).map(|g| (f.clone(), g))) {
                return (f, g);
            }
        }
        (first.clone(), GlyphId(0))
    }
}

pub struct Spacing {
    pub letter: f64,
    pub word: f64,
    pub kerning: bool,
}

// ---- kerning ----

/// the lookups of GPOS that kern latin text
fn kerning_lookups(face: &Face) -> Vec<u16> {
    let Some(gpos) = face.tables().gpos else { return vec![] };
    let script = [b"latn", b"DFLT"].iter().find_map(|t| gpos.scripts.find(Tag::from_bytes(t)));
    let Some(lang) = script.and_then(|s| s.default_language) else { return vec![] };
    let mut out = vec![];
    for i in lang.feature_indices {
        if let Some(f) = gpos.features.get(i).filter(|f| f.tag == Tag::from_bytes(b"kern")) {
            out.extend(f.lookup_indices);
        }
    }
    out
}

impl Loaded {
    fn face(&self) -> Face<'_> {
        let mut face = Face::parse(&self.data, self.index).expect("validated font");
        if let Some(w) = self.variation {
            face.set_variation(Tag::from_bytes(b"wght"), w);
        }
        face
    }

    fn kern(&self, a: GlyphId, b: GlyphId) -> i16 {
        use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
        let face = self.face();
        let t = face.tables();
        if let Some(gpos) = t.gpos.filter(|_| !self.kerning.is_empty()) {
            let mut sum = 0;
            for l in self.kerning.iter().filter_map(|i| gpos.lookups.get(*i)) {
                for s in l.subtables.into_iter::<PositioningSubtable>() {
                    let PositioningSubtable::Pair(p) = s else { continue };
                    let Some(at) = p.coverage().get(a) else { continue };
                    let v = match p {
                        PairAdjustment::Format1 { sets, .. } => sets.get(at).and_then(|s| s.get(b)),
                        PairAdjustment::Format2 { classes, matrix, .. } => matrix.get((classes.0.get(a), classes.1.get(b))),
                    };
                    // the first subtable that has the pair is the one
                    if let Some((v, _)) = v {
                        sum += v.x_advance;
                        break;
                    }
                }
            }
            return sum;
        }
        if let Some(kerx) = t.kerx {
            return kerx.subtables.into_iter().filter(|s| s.horizontal && !s.variable && !s.has_state_machine && !s.has_cross_stream)
                .filter_map(|s| s.glyphs_kerning(a, b)).sum();
        }
        if let Some(kern) = t.kern {
            return kern.subtables.into_iter().filter(|s| s.horizontal && !s.variable && !s.has_state_machine && !s.has_cross_stream)
                .filter_map(|s| s.glyphs_kerning(a, b)).sum();
        }
        0
    }
}

// ---- a line of text ----

pub struct Line {
    font: Rc<Loaded>,
    size: f64,
    /// a font, a glyph and where it is
    glyphs: Vec<(Rc<Loaded>, GlyphId, f64)>,
    pub width: f64,
}

struct Outline<'a> {
    out: &'a mut Shape,
    m: Matrix,
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = self.out.add("moveTo", &[x as f64, y as f64], &self.m);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let _ = self.out.add("lineTo", &[x as f64, y as f64], &self.m);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let _ = self.out.add("quadraticCurveTo", &[a, b, x, y].map(|n| n as f64), &self.m);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let _ = self.out.add("bezierCurveTo", &[a, b, c, d, x, y].map(|n| n as f64), &self.m);
    }
    fn close(&mut self) {
        let _ = self.out.add("closePath", &[], &self.m);
    }
}

impl Line {
    /// the outlines of the glyphs, from 0, 0 on the baseline
    pub fn shape(&self) -> Shape {
        self.glyphs_at(false, |x| Matrix::translate(x, 0.0))
    }

    /// the outlines of the glyphs in pixels. As browsers do, when m does not turn them each starts at a
    /// quarter of a pixel, on a baseline of whole pixels
    pub fn placed(&self, m: &Matrix) -> Shape {
        let straight = m.b == 0.0 && m.c == 0.0;
        self.glyphs_at(true, |x| {
            let mut at = m.then_in(&Matrix::translate(x, 0.0));
            if straight {
                at.e = (at.e * 4.0).round() / 4.0;
                at.f = at.f.round();
            }
            at
        })
    }

    fn glyphs_at(&self, smooth: bool, at: impl Fn(f64) -> Matrix) -> Shape {
        let mut out = Shape::default();
        for (f, g, x) in &self.glyphs {
            let s = self.size / f.em;
            let slant = if f.slant { s * 0.25 } else { 0.0 };
            let mut glyph = Shape::default();
            f.face().outline_glyph(*g, &mut Outline { out: &mut glyph, m: Matrix::new(s, 0.0, slant, -s, 0.0, 0.0) });
            let at = at(*x);
            if f.bolder {
                // as Skia makes a font bold: wider by a 24th of its size, a 32nd for large ones
                let t = ((self.size - 9.0) / 27.0).clamp(0.0, 1.0);
                let width = (self.size * (1.0 / 24.0 + t * (1.0 / 32.0 - 1.0 / 24.0))) as f32;
                let stroke = tiny_skia::Stroke { width, ..Default::default() };
                if let Some(edge) = glyph.skia().and_then(|p| p.stroke(&stroke, 1.0)) {
                    out.append(&Shape::from_skia(&edge), &at);
                }
            }
            out.append(&glyph, &at);
            if smooth && cfg!(target_os = "macos") {
                // macOS draws text a little heavier than its outline ("font smoothing"); this much
                // comes closest to what Chrome shows there, over fonts from 10 to 40 pixels
                for (x, y) in [(-0.1, 0.0), (0.1, 0.0), (0.0, 0.05), (0.0, -0.05)] {
                    out.append(&glyph, &Matrix::translate(x, y).then_in(&at));
                }
            }
        }
        out
    }

    /// how far the font goes above and below the baseline, in whole pixels as browsers have it
    pub fn ascent_descent(&self) -> (f64, f64) {
        let s = self.size / self.font.em;
        let (above, below) = ((self.font.ascender as f64 * s).round(), (-self.font.descender as f64 * s).round());
        (if self.font.taller { above + ((above + below) * 0.15 + 0.5).floor() } else { above }, below)
    }
}
