// Image: pixels to set, to draw on a Canvas, or to write as a PNG; also what a Canvas
// gives for getImageData, as ImageData is in a browser. 4 bytes a pixel (r, g, b, a, not
// premultiplied), rows top to bottom; coordinates start at 0, 0 top left. The pixels are a
// MutableBytes, so an undo journal records and undoes changes to them.

use crate::args::Args;
use crate::collections::Table;
use crate::heap::Gc;
use crate::number;
use crate::value::Value;
use crate::vm::{downcast_opaque, Flow, Opaque, Vm};

use super::buffers::{bytes_data, MutableBytes};
use super::kinds::Buffer;

const MAX_PIXELS: i64 = 64 * 1024 * 1024;

pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Gc<MutableBytes>,
}

impl Opaque for Image {
    fn kind_name(&self) -> &'static str {
        "Image"
    }
    fn to_text(&self, _v: &Value) -> String {
        format!("<Image {}x{}>", self.width, self.height)
    }
}

impl crate::heap::Trace for Image {
    const MAY_CYCLE: bool = false;
}

impl Image {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Image {
        Image { width, height, pixels: Gc::new(MutableBytes::new(data)) }
    }
    pub fn rgba(&self) -> Vec<u8> {
        self.pixels.data.borrow().clone()
    }
}

pub fn image_value(width: usize, height: usize, data: Vec<u8>) -> Value {
    Value::Opaque(crate::heap::gc_opaque(Image::new(width, height, data)))
}

pub fn image_of(v: &Value) -> Option<Gc<Image>> {
    match v {
        Value::Opaque(o) => downcast_opaque::<Image>(o),
        _ => None,
    }
}

pub fn size_ok(w: i64, h: i64) -> bool {
    w > 0 && h > 0 && w <= 32768 && h <= 32768 && w * h <= MAX_PIXELS
}

// ---- colors ----

/// a color as text, as CSS writes it: "#rgb", "#rrggbb", a name, "rgb(...)" (parseColorText)
fn color_text(s: &str) -> Option<[f64; 4]> {
    let c = crate::color::parse(s)?;
    Some([c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0, c.a as f64])
}

/// one value as a color: a String, or a List [r, g, b, a=1] from 0 to 1 (colorFrom)
fn color_from(v: &Value) -> Option<[f64; 4]> {
    match v {
        Value::Str(s) => color_text(s.as_str()),
        Value::List(l) if (3..=4).contains(&l.len()) => {
            let mut c = [1.0; 4];
            for (i, e) in l.items.iter().enumerate() {
                if !e.is_number() {
                    return None;
                }
                c[i] = number::to_f64(e).clamp(0.0, 1.0);
            }
            Some(c)
        }
        _ => None,
    }
}

/// the color in the arguments from at: r, g, b, a=1, [r, g, b, a], "#rrggbb" or a name (colorArg)
fn color_arg(vm: &Vm, args: &Args, at: usize, method: &str) -> Result<[f64; 4], Flow> {
    let missing = |v: Option<&Value>| v.is_none_or(|v| v.is_undef() || v.is_null());
    if let Some(v) = args.get(at).filter(|v| !missing(Some(v)) && !v.is_number()) {
        return color_from(v).ok_or_else(|| vm.fail(format!("{}: not a color: {}", method, crate::print::tl_str(v))));
    }
    let mut c = [0.0, 0.0, 0.0, 1.0];
    for (i, slot) in c.iter_mut().enumerate() {
        match args.get(at + i) {
            v if missing(v) => {}
            Some(v) if v.is_number() => *slot = number::to_f64(v).clamp(0.0, 1.0),
            Some(v) => return Err(vm.fail(format!("{}: expected a number, not {}", method, crate::print::tl_str(v)))),
            None => {}
        }
    }
    Ok(c)
}

fn rgba_bytes(c: [f64; 4]) -> [u8; 4] {
    c.map(|v| (v * 255.0).round() as u8)
}

// ---- the methods ----

fn target(vm: &Vm, args: &Args) -> Result<Gc<Image>, Flow> {
    args.target.as_ref().and_then(image_of).ok_or_else(|| vm.fail("expected an Image"))
}

macro_rules! img {
    ($vm:expr, $args:expr) => {
        match target($vm, $args) {
            Ok(i) => i,
            Err(f) => return f,
        }
    };
}

/// change the pixels: recorded by the journal first
fn writable(vm: &mut Vm, img: &Image) -> Option<Flow> {
    vm.change(&img.pixels)
}

//. Image.width: the width in pixels
pub fn image_width(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(img!(vm, args).width as i64).into()
}

//. Image.height: the height in pixels
pub fn image_height(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    Value::Int(img!(vm, args).height as i64).into()
}

fn int_at(args: &Args, at: usize) -> Option<i64> {
    args.get(at).filter(|v| v.is_number()).map(|v| number::to_f64(v).floor() as i64)
}

//. Image.set(x, y, color): change the color of one pixel; outside the image nothing happens; returns the image
//. [x] [y] count from 0, from the top left
//. [color] a name ("tomato"), "#ff8800", "#f80", or red, green, blue and optionally alpha, each from 0 to 1
//. > img.set(0, 0, "red"); img.set(1, 0, 1, 0.5, 0)
pub fn image_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let img = img!(vm, args);
    let (Some(x), Some(y)) = (int_at(args, 0), int_at(args, 1)) else {
        return vm.fail("set: expected x and y, then a color");
    };
    let c = match color_arg(vm, args, 2, "set") {
        Ok(c) => rgba_bytes(c),
        Err(f) => return f,
    };
    if let Some(f) = writable(vm, &img) {
        return f;
    }
    if x >= 0 && y >= 0 && (x as usize) < img.width && (y as usize) < img.height {
        let at = (y as usize * img.width + x as usize) * 4;
        img.pixels.data.borrow_mut()[at..at + 4].copy_from_slice(&c);
    }
    args.target.clone().unwrap().into()
}

//. Image.clear(color): give all pixels one color, or make them transparent without `color`; returns the image
pub fn image_clear(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let img = img!(vm, args);
    let c = match args.get(0).filter(|v| !v.is_undef()) {
        None => [0; 4],
        Some(_) => match color_arg(vm, args, 0, "clear") {
            Ok(c) => rgba_bytes(c),
            Err(f) => return f,
        },
    };
    if let Some(f) = writable(vm, &img) {
        return f;
    }
    for p in img.pixels.data.borrow_mut().chunks_mut(4) {
        p.copy_from_slice(&c);
    }
    args.target.clone().unwrap().into()
}

fn format_bytes(args: &Args, method: &str, vm: &Vm) -> Result<usize, Flow> {
    let format = match args.named("format") {
        Some(Value::Str(s)) => s.as_str().to_string(),
        _ => "rgba".into(),
    };
    match format.as_str() {
        "rgba" => Ok(4),
        "rgb" => Ok(3),
        "gray" | "grey" => Ok(1),
        f => Err(vm.fail(format!("{}: format is \"rgba\", \"rgb\" or \"gray\", not \"{}\"", method, f))),
    }
}

/// the bytes of a Buffer, String, Bytes or MutableBytes
fn bytes_arg(v: Option<&Value>) -> Option<Vec<u8>> {
    match v? {
        Value::Opaque(o) if downcast_opaque::<Buffer>(o).is_some() => Some(downcast_opaque::<Buffer>(o)?.bytes()),
        Value::Str(s) => Some(s.as_str().as_bytes().to_vec()),
        v => bytes_data(v),
    }
}

fn put_pixels(img: &Image, data: &[u8], bpp: usize, x0: i64, y0: i64, w: i64, h: i64) {
    let mut pixels = img.pixels.data.borrow_mut();
    for y in 0..h {
        let Some(py) = y0.checked_add(y) else { continue };
        if py < 0 || py >= img.height as i64 {
            continue;
        }
        for x in 0..w {
            let Some(px) = x0.checked_add(x) else { continue };
            if px < 0 || px >= img.width as i64 {
                continue;
            }
            let s = &data[((y * w + x) as usize) * bpp..];
            let p = &mut pixels[(py as usize * img.width + px as usize) * 4..];
            match bpp {
                4 => p[..4].copy_from_slice(&s[..4]),
                3 => {
                    p[..3].copy_from_slice(&s[..3]);
                    p[3] = 255;
                }
                _ => p[..4].copy_from_slice(&[s[0], s[0], s[0], 255]),
            }
        }
    }
}

//. Image.put(bytes, x=0, y=0, w, h, format="rgba"): copy pixels from a buffer into the image; returns the image
//. [x] [y] [w] [h] where to put them, by default all of the image; the rows go from top to bottom
//. [format] "rgba" (4 bytes a pixel), "rgb" (3 bytes) or "gray" (1 byte)
pub fn image_put(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let img = img!(vm, args);
    let Some(data) = bytes_arg(args.get(0)) else { return vm.fail("put: expected a Buffer") };
    let bpp = match format_bytes(args, "put", vm) {
        Ok(b) => b,
        Err(f) => return f,
    };
    let x = int_at(args, 1).unwrap_or(0);
    let y = int_at(args, 2).unwrap_or(0);
    let w = int_at(args, 3).unwrap_or_else(|| (img.width as i64).saturating_sub(x));
    if w <= 0 {
        return args.target.clone().unwrap().into();
    }
    let len = data.len() as i64;
    let Some(row_bytes) = w.checked_mul(bpp as i64) else {
        return vm.fail(format!("put: {} bytes is not enough for width {}", len, w));
    };
    let h = int_at(args, 4).unwrap_or(len / row_bytes);
    if h <= 0 {
        return args.target.clone().unwrap().into();
    }
    let Some(need) = h.checked_mul(row_bytes) else {
        return vm.fail(format!("put: {} bytes is not enough for {} by {} pixels", len, w, h));
    };
    if need > len {
        return vm.fail(format!("put: {} bytes is not enough for {} by {} pixels", len, w, h));
    }
    if let Some(f) = writable(vm, &img) {
        return f;
    }
    put_pixels(&img, &data, bpp, x, y, w, h);
    args.target.clone().unwrap().into()
}

//. Image.data: the pixels as a buffer: 4 bytes each (red, green, blue, alpha), rows from top to bottom
pub fn image_data(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let img = img!(vm, args);
    super::buffers::buffer_value(Buffer::from_bytes(img.rgba())).into()
}

// ---- png ----

fn crc32(data: &[&[u8]]) -> u32 {
    let mut c = 0xffffffffu32;
    for part in data {
        for &b in part.iter() {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb88320 ^ (c >> 1) } else { c >> 1 };
            }
        }
    }
    c ^ 0xffffffff
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

pub fn png(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let mut raw = Vec::with_capacity((width * 4 + 1) * height);
    for row in rgba.chunks(width * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    std::io::Write::write_all(&mut z, &raw).expect("writing to memory");
    let z = z.finish().expect("writing to memory");
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

//. Image.writePNG(file): write the image to a PNG file
//. [file] a path, or a buffer to write into
pub fn image_write_png(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let img = img!(vm, args);
    match args.get(0) {
        Some(Value::Opaque(o)) if downcast_opaque::<Buffer>(o).is_some() => {
            downcast_opaque::<Buffer>(o).unwrap().write(&png(img.width, img.height, &img.rgba()));
            Value::Null.into()
        }
        Some(Value::Str(s)) => {
            if let Some(stop) = super::journals::outside(vm, || format!("write {}", s.as_str())) {
                return stop;
            }
            let path = vm.host_path(s.as_str());
            let bytes = png(img.width, img.height, &img.rgba());
            vm.host_request(crate::host::Op::WriteFile { path, bytes }, |vm, reply| match reply {
                crate::host::Reply::Done => Ok(Value::Null),
                crate::host::Reply::Error(e) => Err(vm.error(format!("writePNG: {}", e))),
                _ => Err(vm.error("writePNG: not supported on this platform")),
            })
        }
        _ => vm.fail("writePNG: expected a file name or a Buffer"),
    }
}

//. Image.toJSON: the image as json, for the live editor to draw: its size, and its pixels in base64
pub fn image_to_json(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let img = img!(vm, args);
    let (w, h) = (img.width, img.height);
    Value::string(format!(
        "{{\"width\":{w},\"height\":{h},\"rgba\":\"{}\"}}",
        super::core::base64(&img.rgba())
    ))
    .into()
}

// ---- making one ----

//. Image.new(width, height, alpha=true): a new image, all pixels transparent
//. [alpha] false for an image of black pixels, without transparency
pub fn image_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let (Some(w), Some(h)) = (args.get(0).and_then(|v| v.as_int()), args.get(1).and_then(|v| v.as_int())) else {
        return vm.fail(format!("Image.new: expected a width and height (at most {} pixels)", MAX_PIXELS));
    };
    if !size_ok(w, h) {
        return vm.fail(format!("Image.new: expected a width and height (at most {} pixels)", MAX_PIXELS));
    }
    let mut data = vec![0u8; (w * h * 4) as usize];
    if args.named("alpha").is_some_and(|a| !a.truthy()) {
        data.chunks_mut(4).for_each(|p| p[3] = 255);
    }
    image_value(w as usize, h as usize, data).into()
}

//. Image.fromData(bytes, width, height, format="rgba"): a new image from the pixels in a buffer, see `Image.put`
pub fn image_from_data(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(data) = bytes_arg(args.get(0)) else { return vm.fail("Image.fromData: expected a Buffer") };
    let (Some(w), Some(h)) = (args.get(1).and_then(|v| v.as_int()), args.get(2).and_then(|v| v.as_int())) else {
        return vm.fail("Image.fromData: expected a Buffer, width and height");
    };
    if !size_ok(w, h) {
        return vm.fail("Image.fromData: expected a Buffer, width and height");
    }
    let bpp = match format_bytes(args, "Image.fromData", vm) {
        Ok(b) => b,
        Err(f) => return f,
    };
    if w * h * bpp as i64 > data.len() as i64 {
        return vm.fail(format!("Image.fromData: {} bytes is not enough for {} by {} pixels", data.len(), w, h));
    }
    let img = Image::new(w as usize, h as usize, vec![0; (w * h * 4) as usize]);
    put_pixels(&img, &data, bpp, 0, 0, w, h);
    Value::Opaque(crate::heap::gc_opaque(img)).into()
}

//. Image.fromGrid(lines, colors): a new image with one pixel for each character
//. [lines] a list of strings, or one string of several lines
//. [colors] a map from character to color, see `Image.set`; characters not in it are transparent
//. > Image.fromGrid(["#.", ".#"], ["#"="black", "."="white"])
pub fn image_from_grid(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let colors: Table = match args.get(1) {
        Some(Value::Map(m)) => m.table.clone(),
        Some(Value::MMap(m)) => m.table.borrow().clone(),
        _ => return vm.fail("Image.fromGrid: expected lines and a Map of colors"),
    };
    let rows: Vec<Value> = match args.get(0) {
        Some(Value::Str(s)) => {
            let s = s.as_str();
            let mut rows: Vec<&str> = s.split('\n').collect();
            if s.ends_with('\n') {
                rows.pop();
            }
            rows.into_iter().map(Value::str).collect()
        }
        Some(Value::List(l)) => l.items.to_vec(),
        Some(Value::MList(l)) => l.items.borrow().clone(),
        Some(v) => return vm.fail(format!("Image.fromGrid: expected a List of Strings, not {}", crate::print::tl_str(v))),
        None => return vm.fail("Image.fromGrid: expected a List of Strings"),
    };
    let mut lines = vec![];
    for r in &rows {
        match r {
            Value::Str(s) => lines.push(s.as_str().chars().collect::<Vec<char>>()),
            v => return vm.fail(format!("Image.fromGrid: expected lines of text, not {}", crate::print::tl_str(v))),
        }
    }
    let height = lines.len();
    let width = lines.iter().map(|l| l.len()).max().unwrap_or(0);
    if !size_ok(width as i64, height as i64) {
        return vm.fail("Image.fromGrid: no pixels, or too many");
    }
    let mut data = vec![0u8; width * height * 4];
    let mut known: std::collections::HashMap<char, Option<[u8; 4]>> = Default::default();
    for (y, line) in lines.iter().enumerate() {
        for (x, ch) in line.iter().enumerate() {
            let c = *known.entry(*ch).or_insert_with(|| {
                colors.get(&Value::string(ch.to_string())).and_then(color_from).map(rgba_bytes)
            });
            if let Some(c) = c {
                data[(y * width + x) * 4..][..4].copy_from_slice(&c);
            }
        }
    }
    image_value(width, height, data).into()
}
