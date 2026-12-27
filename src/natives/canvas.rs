// Canvas: drawing with the API of a browser's canvas, in hotel. `c = Canvas.new(300, 150)`, then
// `c.fillStyle = "tomato"`, `c.fillRect(10, 10, 50, 50)`, `c.beginPath`, `c.arc(50, 50, 20, 0, 2 *
// PI)`, `c.fill`, `c.measureText("hi").width`: the methods and properties of a
// CanvasRenderingContext2D, the canvas and its context in one. Path2D, gradients and patterns are
// values as in a browser; an Image is what ImageData is there. Methods that draw return the Canvas,
// so the live editor shows a statement that draws as the drawing it made.
//
// The API draws nothing itself: a CanvasHost does, a real canvas in the browser (wasm, web/hotel.js)
// and src/raster in the native tl, which gives the same pictures (test/canvas). Commands go to it encoded (see enc below) and may wait in a batch until something
// reads back (measureText, getImageData, a property), which asks the canvas and waits for it.
//
// The live editor runs statements again after undoing what they did (journal.rs), but what a
// canvas shows cannot be undone. So a canvas keeps the commands it was given, its history (at most
// HISTORY of them), and the position the script is at in it, which a journal rewinds. A command the
// same as the one in the history at the position was drawn before: it moves the position on, it is
// not drawn again; a read there gives what it gave then. A command that differs forks the history:
// the canvas is cleared, the history up to the position drawn again, and the rest dropped, then the
// script draws on from there. A run that ends before the end of the history (the editor calls
// _canvas_settle) forks there too. A canvas given more commands than HISTORY drops its history and
// draws straight away; statements that run again then draw again, until a new canvas is made.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::args::Args;
use crate::collections::{List, MList, Object};
use crate::heap::{gc, Gc};
use crate::number;
use crate::print::tl_str;
use crate::value::{Str, Value};
use crate::vm::{downcast_opaque, Flow, NativeFn, Opaque, Vm};

use super::image::{image_of, image_value, Image};

/// the commands a canvas keeps to undo by drawing again
pub const HISTORY: usize = 1000;

const NO_CANVAS: &str = "Canvas: nothing here can draw one";

/// what draws: a real canvas in the browser, src/raster in the native tl
pub trait CanvasHost {
    /// a new canvas of width by height pixels: its handle, or why there is none
    fn create(&mut self, width: u32, height: u32) -> Result<u32, String>;
    /// do a command (see enc); it may wait in a batch until the next read or flush
    fn draw(&mut self, handle: u32, cmd: &[u8]);
    /// do a command that reads back: its result, encoded (enc::ERROR when it threw)
    fn read(&mut self, handle: u32, cmd: &[u8]) -> Vec<u8>;
    /// the canvas is no longer used
    fn release(&mut self, handle: u32);
    /// do the commands waiting in a batch
    fn flush(&mut self) {}
    /// what was drawn on a canvas, as text (a host for tests, see Recorder)
    fn log(&self, _handle: u32) -> Option<Vec<String>> {
        None
    }
}

/// how commands and values are written for the host: little endian
pub mod enc {
    // commands: kind, name, the number of arguments, the arguments
    pub const CALL: u8 = 0; // a method of the context: name(args...)
    pub const SET: u8 = 1; // a property: name = arg (width and height are the canvas's)
    pub const RESET: u8 = 2; // clear the canvas and its state, at the size of the args (width, height)
    pub const COPY: u8 = 3; // become a copy of the canvas in the arg
    pub const GET: u8 = 4; // read a property

    // values: a tag, then what it holds
    pub const NULL: u8 = 0;
    pub const NUM: u8 = 1; // f64
    pub const STR: u8 = 2; // u32 length, utf8
    pub const BOOL: u8 = 3; // u8
    pub const LIST: u8 = 4; // u32 count, values
    pub const IMAGE: u8 = 5; // u32 width, u32 height, rgba bytes (ImageData)
    pub const PATH: u8 = 6; // u32 count, per part a name, u8 count, values (Path2D)
    pub const GRADIENT: u8 = 7; // kind ("linear", "radial", "conic"), u8 count, f64s, u32 count, per stop f64 offset, color
    pub const PATTERN: u8 = 8; // a value (IMAGE or CANVAS), a value (the repetition: STR or NULL)
    pub const CANVAS: u8 = 9; // u32 handle
    pub const OBJECT: u8 = 10; // u32 count, per field a name, a value
    pub const ERROR: u8 = 11; // a message
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);
impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.0.push(v)
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    pub fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    pub fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes())
    }
    pub fn num(&mut self, v: f64) {
        self.u8(enc::NUM);
        self.f64(v)
    }
}

pub struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    pub fn new(b: &'a [u8]) -> Reader<'a> {
        Reader { b, at: 0 }
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self.b.get(self.at..self.at + n).ok_or("a canvas result is cut short")?;
        self.at += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    pub fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    pub fn str(&mut self) -> Result<String, String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

/// a number as hotel has it: a whole number an Int, else a Float
fn number_value(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9007199254740992.0 {
        Value::Int(v as i64)
    } else {
        Value::Float(v)
    }
}

/// a value the host gave back (a result of a read)
pub fn decode(r: &mut Reader) -> Result<Value, String> {
    Ok(match r.u8()? {
        enc::NULL => Value::Null,
        enc::NUM => number_value(r.f64()?),
        enc::STR => Value::string(r.str()?),
        enc::BOOL => Value::Bool(r.u8()? != 0),
        enc::LIST => {
            let n = r.u32()?;
            let items = (0..n).map(|_| decode(r)).collect::<Result<Vec<_>, _>>()?;
            Value::List(gc(List::new(items)))
        }
        enc::IMAGE => {
            let (w, h) = (r.u32()? as usize, r.u32()? as usize);
            image_value(w, h, r.take(w * h * 4)?.to_vec())
        }
        enc::OBJECT => {
            let n = r.u32()?;
            let mut pairs = vec![];
            for _ in 0..n {
                let k = r.str()?;
                pairs.push((Str::sym(&k), decode(r)?));
            }
            Value::Object(Object::from_pairs(pairs))
        }
        enc::ERROR => return Err(r.str()?),
        t => return Err(format!("a canvas result of an unknown kind ({})", t)),
    })
}

/// write v as a value for the host; Err with what it is when the host cannot take it
fn encode(w: &mut Writer, v: &Value) -> Result<(), String> {
    match v {
        Value::Null => w.u8(enc::NULL),
        Value::Bool(b) => {
            w.u8(enc::BOOL);
            w.u8(*b as u8)
        }
        v if v.is_number() => w.num(number::to_f64(v)),
        Value::Str(s) => {
            w.u8(enc::STR);
            w.str(s.as_str())
        }
        Value::List(l) => encode_list(w, &l.items)?,
        Value::MList(l) => encode_list(w, &l.items.borrow())?,
        Value::Object(o) => {
            w.u8(enc::OBJECT);
            let pairs = o.pairs();
            w.u32(pairs.len() as u32);
            for (k, v) in pairs.iter() {
                w.str(k.as_str());
                encode(w, v)?;
            }
        }
        Value::Opaque(o) => {
            if let Some(img) = downcast_opaque::<Image>(o) {
                w.u8(enc::IMAGE);
                w.u32(img.width as u32);
                w.u32(img.height as u32);
                w.0.extend_from_slice(&img.pixels.data.borrow());
            } else if let Some(c) = downcast_opaque::<Canvas>(o) {
                w.u8(enc::CANVAS);
                w.u32(c.state.handle);
            } else if let Some(p) = downcast_opaque::<Path>(o) {
                let ops = p.ops.items.borrow();
                w.u8(enc::PATH);
                w.u32(ops.len() as u32);
                for op in ops.iter() {
                    let Value::List(op) = op else { continue };
                    w.str(op.items[0].as_str().map(|s| s.as_str()).unwrap_or(""));
                    w.u8((op.len() - 1) as u8);
                    for a in op.items[1..].iter() {
                        encode(w, a)?;
                    }
                }
            } else if let Some(g) = downcast_opaque::<Gradient>(o) {
                w.u8(enc::GRADIENT);
                w.str(g.kind);
                w.u8(g.coords.len() as u8);
                g.coords.iter().for_each(|c| w.f64(*c));
                let stops = g.stops.items.borrow();
                w.u32(stops.len() as u32);
                for s in stops.iter() {
                    let Value::List(s) = s else { continue };
                    w.f64(number::to_f64(&s.items[0]));
                    w.str(s.items[1].as_str().map(|s| s.as_str()).unwrap_or(""));
                }
            } else if let Some(p) = downcast_opaque::<Pattern>(o) {
                w.u8(enc::PATTERN);
                encode(w, &p.source)?;
                encode(w, &p.repetition)?;
            } else {
                return Err(tl_str(v));
            }
        }
        v => return Err(tl_str(v)),
    }
    Ok(())
}

fn encode_list(w: &mut Writer, items: &[Value]) -> Result<(), String> {
    w.u8(enc::LIST);
    w.u32(items.len() as u32);
    for v in items {
        encode(w, v)?;
    }
    Ok(())
}

/// a command for the host
fn command(vm: &Vm, kind: u8, name: &str, args: &[Value]) -> Result<Vec<u8>, Flow> {
    let mut w = Writer::default();
    w.u8(kind);
    w.str(name);
    w.u8(args.len() as u8);
    for a in args {
        if let Err(what) = encode(&mut w, a) {
            return Err(vm.fail(format!("{}: a canvas cannot take {}", name, what)));
        }
    }
    Ok(w.0)
}

/// a command as text: `fillRect(0, 0, 10, 10)`, `fillStyle = "red"`, for tests and debugging
pub fn describe(cmd: &[u8]) -> String {
    fn value(r: &mut Reader) -> Result<String, String> {
        Ok(match r.u8()? {
            enc::NULL => "null".into(),
            enc::NUM => {
                let v = r.f64()?;
                if v.fract() == 0.0 && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{}", v) }
            }
            enc::STR => format!("{:?}", r.str()?),
            enc::BOOL => (r.u8()? != 0).to_string(),
            enc::LIST => {
                let n = r.u32()?;
                format!("[{}]", (0..n).map(|_| value(r)).collect::<Result<Vec<_>, _>>()?.join(", "))
            }
            enc::IMAGE => {
                let (w, h) = (r.u32()?, r.u32()?);
                r.take((w * h * 4) as usize)?;
                format!("<Image {}x{}>", w, h)
            }
            enc::PATH => {
                let n = r.u32()?;
                let mut parts = vec![];
                for _ in 0..n {
                    let name = r.str()?;
                    let argc = r.u8()?;
                    let args = (0..argc).map(|_| value(r)).collect::<Result<Vec<_>, _>>()?;
                    parts.push(format!("{}({})", name, args.join(", ")));
                }
                format!("Path2D({})", parts.join(" "))
            }
            enc::GRADIENT => {
                let kind = r.str()?;
                let n = r.u8()?;
                let coords = (0..n).map(|_| r.f64().map(|c| c.to_string())).collect::<Result<Vec<_>, _>>()?;
                let stops = r.u32()?;
                let mut s = vec![];
                for _ in 0..stops {
                    s.push(format!("{} {:?}", r.f64()?, r.str()?));
                }
                format!("{}Gradient({}; {})", kind, coords.join(", "), s.join(", "))
            }
            enc::PATTERN => format!("Pattern({}, {})", value(r)?, value(r)?),
            enc::CANVAS => format!("<Canvas #{}>", r.u32()?),
            enc::OBJECT => {
                let n = r.u32()?;
                let mut fields = vec![];
                for _ in 0..n {
                    let k = r.str()?;
                    fields.push(format!("{}={}", k, value(r)?));
                }
                format!("{{{}}}", fields.join(", "))
            }
            t => return Err(format!("tag {}", t)),
        })
    }
    let mut r = Reader::new(cmd);
    let text = (|| -> Result<String, String> {
        let kind = r.u8()?;
        let name = r.str()?;
        let argc = r.u8()?;
        let args = (0..argc).map(|_| value(&mut r)).collect::<Result<Vec<_>, _>>()?;
        Ok(match kind {
            enc::SET => format!("{} = {}", name, args.join(", ")),
            enc::GET => name,
            enc::RESET => format!("reset({})", args.join(", ")),
            enc::COPY => format!("copy({})", args.join(", ")),
            _ => format!("{}({})", name, args.join(", ")),
        })
    })();
    text.unwrap_or_else(|e| format!("<bad command: {}>", e))
}

// ---- the canvases ----

enum Entry {
    Draw(Vec<u8>),
    Read(Vec<u8>, Value),
}

struct State {
    handle: u32,
    width0: u32,
    height0: u32,
    /// [the position in the history (commands given so far), width, height]: a MutableList, so a
    /// journal rewinds it
    at: Gc<MList>,
    /// the commands given, until there are more than HISTORY
    history: RefCell<Option<Vec<Entry>>>,
}

impl State {
    fn get(&self, i: usize) -> i64 {
        self.at.items.borrow()[i].as_int().unwrap_or(0)
    }
    fn set(&self, i: usize, v: i64) {
        self.at.items.borrow_mut()[i] = Value::Int(v);
    }
}

thread_local! {
    /// the canvases there are, by handle, to settle them (see _canvas_settle) and to show them
    static LIVE: RefCell<HashMap<u32, Weak<State>>> = RefCell::new(HashMap::new());
    /// canvases no longer used, for the host to release
    static RELEASED: RefCell<Vec<u32>> = const { RefCell::new(vec![]) };
}

pub struct Canvas {
    state: Rc<State>,
}

impl Canvas {
    /// how many commands it was given: the version of what it shows (_mutable_version)
    pub fn version(&self) -> i64 {
        self.state.get(0)
    }
    pub fn handle(&self) -> u32 {
        self.state.handle
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        let h = self.state.handle;
        LIVE.with(|l| l.borrow_mut().remove(&h));
        RELEASED.with(|r| r.borrow_mut().push(h));
    }
}

impl Opaque for Canvas {
    fn kind_name(&self) -> &'static str {
        "Canvas"
    }
    fn to_text(&self, _v: &Value) -> String {
        format!("<Canvas {}x{}>", self.state.get(1), self.state.get(2))
    }
}

impl crate::heap::Trace for Canvas {
    const MAY_CYCLE: bool = false;
}

/// the host, after it released the canvases no longer used
fn host(vm: &mut Vm) -> Option<&mut Box<dyn CanvasHost>> {
    let h = vm.canvas.as_mut()?;
    for id in RELEASED.with(|r| std::mem::take(&mut *r.borrow_mut())) {
        h.release(id);
    }
    Some(h)
}

/// do the commands waiting in a batch (the wasm host calls it after running)
pub fn flush(vm: &mut Vm) {
    if let Some(h) = host(vm) {
        h.flush();
    }
}

/// tell the canvas host to free any surfaces whose Canvas handle was dropped
pub fn release_dropped(vm: &mut Vm) {
    if vm.canvas.is_none() || RELEASED.with(|r| r.borrow().is_empty()) {
        return;
    }
    let _ = host(vm);
}

fn reset_command(width: u32, height: u32) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(enc::RESET);
    w.str("");
    w.u8(2);
    w.num(width as f64);
    w.num(height as f64);
    w.0
}

/// clear the canvas, draw the history up to `upto` again, and drop the rest
fn fork(host: &mut dyn CanvasHost, st: &State, history: &mut Vec<Entry>, upto: usize) {
    host.draw(st.handle, &reset_command(st.width0, st.height0));
    for e in &history[..upto] {
        if let Entry::Draw(cmd) = e {
            host.draw(st.handle, cmd);
        }
    }
    history.truncate(upto);
}

/// a value given again for a read as it was: an Image as a new one, it may have been changed
fn fresh(v: &Value) -> Value {
    match image_of(v) {
        Some(img) => image_value(img.width, img.height, img.rgba()),
        None => v.clone(),
    }
}

/// give the canvas a command that draws (see the top)
fn draw(vm: &mut Vm, st: &State, cmd: Vec<u8>) -> Result<(), Flow> {
    if let Some(f) = vm.change(&st.at) {
        return Err(f);
    }
    let pos = st.get(0) as usize;
    let Some(host) = host(vm) else { return Err(vm.fail(NO_CANVAS)) };
    let mut history = st.history.borrow_mut();
    match history.as_mut() {
        Some(h) => {
            if pos < h.len() {
                if matches!(&h[pos], Entry::Draw(c) if *c == cmd) {
                    st.set(0, pos as i64 + 1);
                    return Ok(());
                }
                fork(host.as_mut(), st, h, pos);
            }
            host.draw(st.handle, &cmd);
            h.push(Entry::Draw(cmd));
            if h.len() > HISTORY {
                *history = None;
            }
        }
        None => host.draw(st.handle, &cmd),
    }
    st.set(0, pos as i64 + 1);
    Ok(())
}

/// give the canvas a command that reads back, its result (see the top)
fn read(vm: &mut Vm, st: &State, name: &str, cmd: Vec<u8>) -> Result<Value, Flow> {
    // a preview of the live editor only looks: at the canvas as it is now
    if vm.readonly() {
        let Some(host) = host(vm) else { return Err(vm.fail(NO_CANVAS)) };
        let res = host.read(st.handle, &cmd);
        return decode(&mut Reader::new(&res)).map_err(|e| vm.fail(format!("{}: {}", name, e)));
    }
    if let Some(f) = vm.change(&st.at) {
        return Err(f);
    }
    let pos = st.get(0) as usize;
    let Some(host) = host(vm) else { return Err(vm.fail(NO_CANVAS)) };
    let mut history = st.history.borrow_mut();
    if let Some(h) = history.as_mut() {
        if pos < h.len() {
            if let Entry::Read(c, v) = &h[pos] {
                if *c == cmd {
                    let v = fresh(v);
                    st.set(0, pos as i64 + 1);
                    return Ok(v);
                }
            }
            fork(host.as_mut(), st, h, pos);
        }
    }
    let res = host.read(st.handle, &cmd);
    let v = decode(&mut Reader::new(&res));
    drop(history);
    let v = v.map_err(|e| vm.fail(format!("{}: {}", name, e)))?;
    let mut history = st.history.borrow_mut();
    if let Some(h) = history.as_mut() {
        h.push(Entry::Read(cmd, fresh(&v)));
        if h.len() > HISTORY {
            *history = None;
        }
    }
    st.set(0, pos as i64 + 1);
    Ok(v)
}

pub const MAX_CANVAS_PIXELS: i64 = 64 * 1024 * 1024;

/// make a canvas
fn make(vm: &mut Vm, width: i64, height: i64) -> Result<Value, Flow> {
    if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) || width * height > MAX_CANVAS_PIXELS {
        return Err(vm.fail(format!(
            "Canvas.new: a width and height from 1 to 16384 (at most {} pixels) expected, not {} by {}",
            MAX_CANVAS_PIXELS, width, height
        )));
    }
    let Some(host) = host(vm) else {
        return Err(vm.fail(NO_CANVAS));
    };
    let handle = host.create(width as u32, height as u32).map_err(|e| vm.fail(format!("Canvas: {}", e)))?;
    let state = Rc::new(State {
        handle,
        width0: width as u32,
        height0: height as u32,
        at: Gc::new(MList::new(vec![Value::Int(0), Value::Int(width), Value::Int(height)])),
        history: RefCell::new(Some(vec![])),
    });
    LIVE.with(|l| l.borrow_mut().insert(handle, Rc::downgrade(&state)));
    Ok(Value::Opaque(crate::heap::gc_opaque(Canvas { state })))
}

fn canvas_of(v: &Value) -> Option<Gc<Canvas>> {
    match v {
        Value::Opaque(o) => downcast_opaque::<Canvas>(o),
        _ => None,
    }
}

// ---- the API: CanvasRenderingContext2D ----

//. object Canvas: draw shapes, text and images; works like the canvas of a browser, so anything written about that applies
//. 0, 0 is the top left, x goes right and y down; angles are in radians; methods that draw return the canvas
//. a color is a name ("tomato"), "#ff8800", "rgb(255, 136, 0)" or "rgba(255, 136, 0, 0.5)"
//. > c = Canvas.new(300, 150); c.fillStyle = "tomato"; c.fillRect(10, 10, 100, 50)
//. > c.getImageData(0, 0, 300, 150).writePNG("picture.png")
//. Canvas.fillRect(x, y, width, height): fill a rectangle with `fillStyle`
//. Canvas.strokeRect(x, y, width, height): draw the outline of a rectangle with `strokeStyle`
//. Canvas.clearRect(x, y, width, height): make a rectangle transparent again
//. Canvas.fillText(text, x, y, maxWidth): write text in `fillStyle` and `font`; `y` is the line it stands on
//. [maxWidth] squeeze the text when it is wider than this
//. Canvas.strokeText(text, x, y, maxWidth): like `fillText`, but only the outline of the letters, in `strokeStyle`
//. Canvas.beginPath(): start a new shape, forgetting the last one
//. > c.beginPath; c.moveTo(10, 10); c.lineTo(50, 10); c.lineTo(30, 40); c.closePath; c.fill
//. Canvas.moveTo(x, y): put the pen at a point, without drawing a line to it
//. Canvas.lineTo(x, y): add a straight line to a point
//. Canvas.closePath(): add a straight line back to where this part of the shape started
//. Canvas.arc(x, y, radius, start, end, counterclockwise=false): add a part of a circle around `x`, `y`
//. [start] [end] angles in radians, 0 is to the right; a whole circle is from 0 to `2 * 3.141593`
//. Canvas.arcTo(x1, y1, x2, y2, radius): add a line towards the first point, rounded off towards the second
//. Canvas.ellipse(x, y, radiusX, radiusY, rotation, start, end, counterclockwise): add a part of an ellipse, see `arc`
//. Canvas.quadraticCurveTo(cx, cy, x, y): add a curve to `x`, `y`, pulled towards the control point `cx`, `cy`
//. Canvas.bezierCurveTo(cx1, cy1, cx2, cy2, x, y): add a curve to `x`, `y`, pulled towards two control points in turn
//. Canvas.rect(x, y, width, height): add a rectangle to the shape
//. Canvas.roundRect(x, y, width, height, radii): add a rectangle with round corners
//. [radii] the radius of the corners, or a list of one for each, from the top left clockwise
//. Canvas.fill(path, rule="nonzero"): fill the shape with `fillStyle`
//. [path] a `Path2D` to fill instead
//. [rule] "evenodd" leaves a hole where the shape overlaps itself
//. Canvas.stroke(path): draw the outline of the shape with `strokeStyle` and `lineWidth`
//. [path] a `Path2D` to draw instead
//. Canvas.clip(path, rule="nonzero"): draw only inside the shape after this, until a `restore`
//. Canvas.drawImage(image, x, y, width, height): draw an `Image` or another canvas, scaled when a size is given
//. to draw a part of it: `drawImage(image, sx, sy, swidth, sheight, x, y, width, height)`
//. Canvas.putImageData(image, x, y): copy the pixels of an `Image`, as they are: without scaling, blending or `clip`
//. Canvas.save(): remember the colors, styles, `clip` and transformation, for `restore`
//. Canvas.restore(): go back to what the last `save` remembered
//. Canvas.reset(): clear the canvas and set everything back to how it started
//. Canvas.translate(x, y): move 0, 0 for all drawing after this
//. Canvas.scale(x, y): make all drawing after this larger (above 1) or smaller, from 0, 0
//. Canvas.rotate(angle): turn all drawing after this clockwise around 0, 0, by an angle in radians
//. Canvas.transform(a, b, c, d, e, f): apply a matrix to all drawing after this: x is `a*x + c*y + e`, y `b*x + d*y + f`
//. Canvas.setTransform(a, b, c, d, e, f): like `transform`, but replacing what `translate`, `scale` and `rotate` did
//. Canvas.resetTransform(): undo all `translate`, `scale`, `rotate` and `transform`
//. Canvas.setLineDash(lengths): the lengths of dashes and gaps in turn, as a list; `[]` for a solid line
/// the methods that draw, with the least arguments they take
const DRAWS: &[(&str, usize)] = &[
    ("save", 0), ("restore", 0), ("reset", 0), ("scale", 2), ("rotate", 1), ("translate", 2),
    ("transform", 6), ("setTransform", 0), ("resetTransform", 0), ("clearRect", 4), ("fillRect", 4),
    ("strokeRect", 4), ("beginPath", 0), ("closePath", 0), ("moveTo", 2), ("lineTo", 2),
    ("quadraticCurveTo", 4), ("bezierCurveTo", 6), ("arcTo", 5), ("rect", 4), ("roundRect", 4),
    ("arc", 5), ("ellipse", 7), ("fill", 0), ("stroke", 0), ("clip", 0), ("fillText", 3),
    ("strokeText", 3), ("drawImage", 3), ("putImageData", 3), ("setLineDash", 1),
];

//. Canvas.measureText(text): the size `text` would have in this `font`, as an object with `width` and others
//. Canvas.getImageData(x, y, width, height): a copy of a part of the canvas, as an `Image`
//. Canvas.isPointInPath(x, y): true if the point is inside the shape; a `Path2D` to test can go first
//. Canvas.isPointInStroke(x, y): true if the point is on the outline of the shape; a `Path2D` to test can go first
//. Canvas.getTransform(): the current transformation as an object `{a, b, c, d, e, f}`, see `transform`
//. Canvas.getLineDash(): the lengths of the dashes and gaps, see `setLineDash`
/// the methods that read back
const READS: &[(&str, usize)] = &[
    ("measureText", 1), ("getImageData", 4), ("isPointInPath", 2), ("isPointInStroke", 2),
    ("getTransform", 0), ("getLineDash", 0),
];

//. Canvas.width: the width in pixels; setting it clears the canvas
//. Canvas.height: the height in pixels; setting it clears the canvas
//. Canvas.fillStyle: what to fill with: a color, gradient or pattern; "#000000" at first
//. Canvas.strokeStyle: what to draw lines with: a color, gradient or pattern; "#000000" at first
//. Canvas.lineWidth: how thick lines are, in pixels; 1 at first
//. Canvas.lineCap: how lines end: "butt" (at first), "round" or "square"
//. Canvas.lineJoin: how corners look: "miter" (sharp, at first), "round" or "bevel" (cut off)
//. Canvas.miterLimit: how far a sharp corner may stick out before it is cut off, in half line widths; 10 at first
//. Canvas.lineDashOffset: how far into the dashes a line starts, see `setLineDash`; 0 at first
//. Canvas.font: the font as in css, like "bold 20px Georgia"; "10px sans-serif" at first
//. Canvas.textAlign: where `x` is in a text: "start" (at first), "end", "left", "right" or "center"
//. Canvas.textBaseline: where `y` is in a text: "alphabetic" (under the letters, at first), "top", "middle", "bottom"
//. Canvas.direction: which way text goes: "ltr", "rtl" or "inherit"
//. Canvas.letterSpacing: extra space between letters, like "2px"
//. Canvas.wordSpacing: extra space between words, like "5px"
//. Canvas.fontKerning: move letter pairs like AV closer together: "auto", "normal" or "none"
//. Canvas.fontStretch: how wide the letters are, like "condensed" or "expanded", if the font has that
//. Canvas.fontVariantCaps: small capitals: "normal" or "small-caps", if the font has them
//. Canvas.textRendering: what matters most for text: "auto", "optimizeSpeed", "optimizeLegibility" ...
//. Canvas.globalAlpha: how opaque all drawing is, from 0 (invisible) to 1 (at first)
//. Canvas.globalCompositeOperation: how to mix with what is there: "source-over" (on top, at first), "multiply", ...
//. Canvas.imageSmoothingEnabled: true (at first) to blend the pixels of a scaled image, false for sharp blocks
//. Canvas.imageSmoothingQuality: how well to blend a scaled image: "low" (at first), "medium" or "high"
//. Canvas.shadowBlur: how soft shadows are; 0 (sharp) at first
//. Canvas.shadowColor: the color of shadows; transparent at first, so there are none
//. Canvas.shadowOffsetX: how far to the right shadows fall, in pixels
//. Canvas.shadowOffsetY: how far down shadows fall, in pixels
//. Canvas.filter: an effect on all drawing, like "blur(4px)" or "grayscale(1)"; "none" at first
/// the properties: `c.name` reads one, `c.name = v` (or `c.name(v)`) sets it
const PROPS: &[&str] = &[
    "fillStyle", "strokeStyle", "lineWidth", "lineCap", "lineJoin", "miterLimit", "lineDashOffset",
    "font", "textAlign", "textBaseline", "direction", "letterSpacing", "wordSpacing", "fontKerning",
    "fontStretch", "fontVariantCaps", "textRendering", "globalAlpha", "globalCompositeOperation",
    "imageSmoothingEnabled", "imageSmoothingQuality", "shadowBlur", "shadowColor", "shadowOffsetX",
    "shadowOffsetY", "filter",
];

fn this(vm: &Vm, args: &Args) -> Result<Gc<Canvas>, Flow> {
    args.target.as_ref().and_then(canvas_of).ok_or_else(|| vm.fail("expected a Canvas"))
}

fn method_name(args: &Args) -> String {
    args.method.as_ref().map(|m| m.as_str().to_string()).unwrap_or_default()
}

fn check_args(vm: &Vm, name: &str, args: &[Value], least: usize) -> Result<(), Flow> {
    if args.len() < least {
        return Err(vm.fail(format!("{}: expected {} arguments, not {}", name, least, args.len())));
    }
    if let Some(u) = args.iter().find(|a| a.is_undef()) {
        return Err(vm.fail(format!("{}: a canvas cannot take {}", name, tl_str(u))));
    }
    Ok(())
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(f) => return f,
        }
    };
}

/// a method that draws, reads, or a property; which one is the name it was called by
fn canvas_method(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let c = tri!(this(vm, args));
    let name = method_name(args);
    let a = args.positional();
    if let Some((_, least)) = DRAWS.iter().find(|(n, _)| *n == name) {
        tri!(check_args(vm, &name, &a, *least));
        let cmd = tri!(command(vm, enc::CALL, &name, &a));
        tri!(draw(vm, &c.state, cmd));
        return args.target.clone().unwrap().into();
    }
    if let Some((_, least)) = READS.iter().find(|(n, _)| *n == name) {
        tri!(check_args(vm, &name, &a, *least));
        let cmd = tri!(command(vm, enc::CALL, &name, &a));
        return tri!(read(vm, &c.state, &name, cmd)).into();
    }
    if name == "width" || name == "height" {
        if a.is_empty() {
            return Value::Int(c.state.get(if name == "width" { 1 } else { 2 })).into();
        }
        tri!(set_property(vm, &c, &name, &a[0]));
        return args.target.clone().unwrap().into();
    }
    if PROPS.contains(&name.as_str()) {
        if a.is_empty() {
            let cmd = tri!(command(vm, enc::GET, &name, &[]));
            return tri!(read(vm, &c.state, &name, cmd)).into();
        }
        tri!(set_property(vm, &c, &name, &a[0]));
        return args.target.clone().unwrap().into();
    }
    vm.fail(format!("a Canvas has no '{}'", name))
}

fn set_property(vm: &mut Vm, c: &Canvas, name: &str, v: &Value) -> Result<(), Flow> {
    if v.is_undef() {
        return Err(vm.fail(format!("{}: a canvas cannot take {}", name, tl_str(v))));
    }
    if name == "width" || name == "height" {
        let n = v.as_int().filter(|n| (1..=16384).contains(n));
        let Some(n) = n else { return Err(vm.fail(format!("{}: a whole number from 1 to 16384 expected, not {}", name, tl_str(v)))) };
        let (w, h) = if name == "width" { (n, c.state.get(2)) } else { (c.state.get(1), n) };
        if w * h > MAX_CANVAS_PIXELS {
            return Err(vm.fail(format!("{}: canvas of {} by {} exceeds {} pixels", name, w, h, MAX_CANVAS_PIXELS)));
        }
        let cmd = command(vm, enc::SET, name, &[Value::Int(n)])?;
        draw(vm, &c.state, cmd)?;
        // after draw recorded the list in the journal
        c.state.set(if name == "width" { 1 } else { 2 }, n);
        return Ok(());
    }
    let cmd = command(vm, enc::SET, name, std::slice::from_ref(v))?;
    draw(vm, &c.state, cmd)
}

/// c.name = v
fn canvas_set(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let c = tri!(this(vm, args));
    let Some(Value::Str(name)) = args.get(0) else { return vm.fail("_set: expected a name") };
    let name = name.as_str().to_string();
    let v = args.get(1).cloned().unwrap_or(Value::Null);
    if !(PROPS.contains(&name.as_str()) || name == "width" || name == "height") {
        return vm.fail(format!("a Canvas has no property '{}'", name));
    }
    tri!(set_property(vm, &c, &name, &v));
    v.into()
}

fn numbers(vm: &Vm, name: &str, args: &[Value], n: usize) -> Result<Vec<f64>, Flow> {
    if args.len() < n {
        return Err(vm.fail(format!("{}: expected {} numbers, not {} arguments", name, n, args.len())));
    }
    args[..n]
        .iter()
        .map(|a| match a.is_number() {
            true => Ok(number::to_f64(a)),
            false => Err(vm.fail(format!("{}: expected a number, not {}", name, tl_str(a)))),
        })
        .collect()
}

//. Canvas.createLinearGradient(x0, y0, x1, y1): colors that change along a line, to use as `fillStyle` or `strokeStyle`
//. > g = c.createLinearGradient(0, 0, 100, 0); g.addColorStop(0, "red"); g.addColorStop(1, "blue"); c.fillStyle = g
//. Canvas.createRadialGradient(x0, y0, r0, x1, y1, r1): colors that change from one circle to another
//. Canvas.createConicGradient(angle, x, y): colors that change going around a point, starting at `angle`
/// createLinearGradient(x0, y0, x1, y1), createRadialGradient(x0, y0, r0, x1, y1, r1),
/// createConicGradient(angle, x, y): a gradient to set as fillStyle or strokeStyle
fn canvas_gradient(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    tri!(this(vm, args));
    let name = method_name(args);
    let (kind, n) = match name.as_str() {
        "createLinearGradient" => ("linear", 4),
        "createRadialGradient" => ("radial", 6),
        _ => ("conic", 3),
    };
    let coords = tri!(numbers(vm, &name, &args.positional(), n));
    let g = Gradient { kind, coords, stops: Gc::new(MList::new(vec![])) };
    Value::Opaque(crate::heap::gc_opaque(g)).into()
}

//. Canvas.createPattern(image, repetition="repeat"): an `Image` or canvas repeated, to use as `fillStyle` or `strokeStyle`
//. [repetition] "repeat", "repeat-x", "repeat-y" or "no-repeat"
/// createPattern(image or canvas, repetition): a pattern to set as fillStyle or strokeStyle
fn canvas_pattern(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    tri!(this(vm, args));
    let source = match args.get(0) {
        // as the image is now: changing it after does not change the pattern
        Some(v) if image_of(v).is_some() => fresh(v),
        Some(v) if canvas_of(v).is_some() => v.clone(),
        v => return vm.fail(format!("createPattern: expected an Image or Canvas, not {}", v.map(tl_str).unwrap_or_default())),
    };
    let repetition = match args.get(1) {
        Some(Value::Str(s)) => Value::Str(s.clone()),
        _ => Value::Null,
    };
    Value::Opaque(crate::heap::gc_opaque(Pattern { source, repetition })).into()
}

//. Canvas.createImageData(width, height): a new transparent `Image`; or of the same size as another, given instead
/// createImageData(width, height) or createImageData(image): a new Image of transparent pixels
fn canvas_image_data(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    tri!(this(vm, args));
    let (w, h) = match (args.get(0), args.get(1)) {
        (Some(v), _) if image_of(v).is_some() => {
            let i = image_of(v).unwrap();
            (i.width as i64, i.height as i64)
        }
        (Some(w), Some(h)) => (w.as_int().unwrap_or(0), h.as_int().unwrap_or(0)),
        _ => (0, 0),
    };
    if !super::image::size_ok(w, h) {
        return vm.fail("createImageData: expected a width and height, or an Image");
    }
    image_value(w as usize, h as usize, vec![0; (w * h * 4) as usize]).into()
}

//. Canvas.new(width=300, height=150): a new transparent canvas, sizes in pixels
/// Canvas.new(width=300, height=150), also Canvas(width, height)
fn canvas_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let size = |v: Option<&Value>, d: i64| match v {
        None => Some(d),
        Some(v) if v.is_undef() || v.is_null() => Some(d),
        Some(v) => v.as_int(),
    };
    let (Some(w), Some(h)) = (size(args.get(0), 300), size(args.get(1), 150)) else {
        return vm.fail("Canvas.new: expected a width and height");
    };
    tri!(make(vm, w, h)).into()
}

// ---- Path2D ----

//. object Path2D: a shape to keep and draw more than once, with `canvas.fill(path)`, `stroke` or `clip`
//. it has the methods of `Canvas` that make a shape: `moveTo`, `lineTo`, `arc`, `rect`, ...
/// a path to fill, stroke or clip: its parts (each a List [name, args...]) in a MutableList, so a
/// journal undoes adding to it
pub struct Path {
    ops: Gc<MList>,
}

impl Opaque for Path {
    fn kind_name(&self) -> &'static str {
        "Path2D"
    }
    fn to_text(&self, _v: &Value) -> String {
        format!("<Path2D {}>", self.ops.items.borrow().len())
    }
}
impl crate::heap::Trace for Path {
    const MAY_CYCLE: bool = false;
}

const PATH_PARTS: &[(&str, usize)] = &[
    ("moveTo", 2), ("lineTo", 2), ("closePath", 0), ("quadraticCurveTo", 4), ("bezierCurveTo", 6),
    ("arcTo", 5), ("rect", 4), ("roundRect", 4), ("arc", 5), ("ellipse", 7), ("addPath", 1),
];

//. Path2D.new(path): a new empty shape, or a copy of another
//. [path] a `Path2D` to copy, or an SVG path in a string, like "M 0 0 L 10 10"
//. Path2D.toString: the shape as text, like `<Path2D 3>`, with how many parts it has
//. Path2D.addPath(path): add the shape of another `Path2D`
/// Path2D.new, Path2D(path) a copy, Path2D(svg) the path of an SVG path ("M 0 0 L 10 10")
fn path_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let ops = match args.get(0) {
        None => vec![],
        Some(v) if v.is_undef() || v.is_null() => vec![],
        Some(Value::Str(s)) => vec![Value::List(gc(List::new(vec![Value::str("svg"), Value::Str(s.clone())])))],
        Some(Value::Opaque(o)) if downcast_opaque::<Path>(o).is_some() => {
            downcast_opaque::<Path>(o).unwrap().ops.items.borrow().clone()
        }
        Some(v) => return vm.fail(format!("Path2D: expected a Path2D or the text of an SVG path, not {}", tl_str(v))),
    };
    Value::Opaque(crate::heap::gc_opaque(Path { ops: Gc::new(MList::new(ops)) })).into()
}

fn path_method(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let p = match args.target.as_ref() {
        Some(Value::Opaque(o)) => downcast_opaque::<Path>(o),
        _ => None,
    };
    let Some(p) = p else { return vm.fail("expected a Path2D") };
    let name = method_name(args);
    let a = args.positional();
    let Some((_, least)) = PATH_PARTS.iter().find(|(n, _)| *n == name) else {
        return vm.fail(format!("a Path2D has no '{}'", name));
    };
    tri!(check_args(vm, &name, &a, *least));
    // it must be something a canvas takes
    tri!(command(vm, enc::CALL, &name, &a));
    if let Some(f) = vm.change(&p.ops) {
        return f;
    }
    let mut op = vec![Value::str(&name)];
    // a path added as it is now
    op.extend(a.into_iter().map(|v| match &v {
        Value::Opaque(o) if downcast_opaque::<Path>(o).is_some() => {
            let ops = downcast_opaque::<Path>(o).unwrap().ops.items.borrow().clone();
            Value::Opaque(crate::heap::gc_opaque(Path { ops: Gc::new(MList::new(ops)) }))
        }
        _ => v,
    }));
    p.ops.items.borrow_mut().push(Value::List(gc(List::new(op))));
    args.target.clone().unwrap().into()
}

// ---- gradients and patterns ----

pub struct Gradient {
    kind: &'static str,
    coords: Vec<f64>,
    /// [offset, color] Lists, in a MutableList a journal can undo
    stops: Gc<MList>,
}

impl Opaque for Gradient {
    fn kind_name(&self) -> &'static str {
        "CanvasGradient"
    }
    fn to_text(&self, _v: &Value) -> String {
        format!("<CanvasGradient {}>", self.kind)
    }
}
impl crate::heap::Trace for Gradient {
    const MAY_CYCLE: bool = false;
}

//. CanvasGradient.addColorStop(offset, color): set the color at a place in the gradient, from 0 (start) to 1 (end)
/// addColorStop(offset, color): the color at offset, from 0 to 1
fn gradient_add_stop(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let g = match args.target.as_ref() {
        Some(Value::Opaque(o)) => downcast_opaque::<Gradient>(o),
        _ => None,
    };
    let Some(g) = g else { return vm.fail("expected a CanvasGradient") };
    let offset = match args.get(0) {
        Some(v) if v.is_number() && (0.0..=1.0).contains(&number::to_f64(v)) => v.clone(),
        v => return vm.fail(format!("addColorStop: an offset from 0 to 1 expected, not {}", v.map(tl_str).unwrap_or_default())),
    };
    let Some(Value::Str(color)) = args.get(1) else { return vm.fail("addColorStop: expected a color") };
    if let Some(f) = vm.change(&g.stops) {
        return f;
    }
    g.stops.items.borrow_mut().push(Value::List(gc(List::new(vec![offset, Value::Str(color.clone())]))));
    args.target.clone().unwrap().into()
}

pub struct Pattern {
    source: Value,
    repetition: Value,
}

impl Opaque for Pattern {
    fn kind_name(&self) -> &'static str {
        "CanvasPattern"
    }
}
impl crate::heap::Trace for Pattern {
    const MAY_CYCLE: bool = false;
}

// ---- for the live editor ----

/// _canvas_settle(): a canvas the script is not at the end of the history of (statements were
/// undone, or ran again and drew less) is drawn again up to where the script is
fn canvas_settle(vm: &mut Vm, _args: &Gc<Args>) -> Flow {
    let states: Vec<Rc<State>> = LIVE.with(|l| l.borrow().values().filter_map(|w| w.upgrade()).collect());
    for st in states {
        let pos = st.get(0) as usize;
        let mut history = st.history.borrow_mut();
        if let Some(h) = history.as_mut().filter(|h| pos < h.len()) {
            if let Some(host) = host(vm) {
                fork(host.as_mut(), &st, h, pos);
            }
        }
    }
    flush(vm);
    Value::Null.into()
}

/// _canvas_handle(canvas): the handle the host knows the canvas by
fn canvas_handle(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.get(0).and_then(canvas_of) {
        Some(c) => Value::Int(c.handle() as i64).into(),
        None => vm.fail("expected a Canvas"),
    }
}

/// _canvas_history(canvas): how many commands it keeps to draw again, null when it has given up
fn canvas_history(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match args.get(0).and_then(canvas_of) {
        Some(c) => c.state.history.borrow().as_ref().map_or(Value::Null, |h| Value::Int(h.len() as i64)).into(),
        None => vm.fail("expected a Canvas"),
    }
}

/// _canvas_log(canvas): what the host drew on it, as text (only a host for tests keeps that)
fn canvas_log(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(c) = args.get(0).and_then(canvas_of) else { return vm.fail("expected a Canvas") };
    let log = vm.canvas.as_ref().and_then(|h| h.log(c.handle()));
    match log {
        Some(l) => Value::List(gc(List::new(l.into_iter().map(Value::string).collect()))).into(),
        None => Value::Null.into(),
    }
}

/// _canvas_image(canvas, upto): an Image of the canvas as it was after its first upto commands (see
/// show; as it is now without), for a page that cannot reach the canvas itself
fn canvas_image(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(c) = args.get(0).and_then(canvas_of) else { return vm.fail("expected a Canvas") };
    let upto = args.get(1).and_then(|v| v.as_int()).map(|n| n.max(0) as usize);
    let st = c.state.clone();
    let Some(h) = host(vm) else { return vm.fail(NO_CANVAS) };
    let dst = match h.create(st.width0, st.height0) {
        Ok(dst) => dst,
        Err(e) => return vm.fail(format!("Canvas: {}", e)),
    };
    show(vm, st.handle, upto, dst);
    let Some(h) = host(vm) else { return vm.fail(NO_CANVAS) };
    let mut w = Writer::default();
    w.u8(enc::CALL);
    w.str("getImageData");
    w.u8(4);
    for v in [0, 0, st.get(1), st.get(2)] {
        w.num(v as f64);
    }
    let res = h.read(dst, &w.0);
    h.release(dst);
    match decode(&mut Reader::new(&res)) {
        Ok(v) => v.into(),
        Err(e) => vm.fail(format!("Canvas: {}", e)),
    }
}

/// how many commands canvas src was given (its version), None when it is gone
pub fn version_of(src: u32) -> Option<i64> {
    LIVE.with(|l| l.borrow().get(&src).and_then(|w| w.upgrade())).map(|st| st.get(0))
}

/// draw canvas src on canvas dst (of the host, the page) as it was after its first `upto`
/// commands, or as it is now when it no longer has them; false when there is no canvas src
pub fn show(vm: &mut Vm, src: u32, upto: Option<usize>, dst: u32) -> bool {
    let Some(st) = LIVE.with(|l| l.borrow().get(&src).and_then(|w| w.upgrade())) else { return false };
    let history = st.history.borrow();
    let Some(host) = host(vm) else { return false };
    match history.as_ref() {
        Some(h) if upto.unwrap_or(h.len()) <= h.len() => {
            host.draw(dst, &reset_command(st.width0, st.height0));
            for e in &h[..upto.unwrap_or(h.len())] {
                if let Entry::Draw(cmd) = e {
                    host.draw(dst, cmd);
                }
            }
        }
        _ => {
            let mut w = Writer::default();
            w.u8(enc::COPY);
            w.str("");
            w.u8(1);
            w.u8(enc::CANVAS);
            w.u32(src);
            host.draw(dst, &w.0);
        }
    }
    host.flush();
    true
}

pub fn install(vm: &mut Vm) {
    let mut methods: Vec<(&str, Option<NativeFn>)> = vec![];
    for (n, _) in DRAWS.iter().chain(READS.iter()) {
        methods.push((n, Some(canvas_method)));
    }
    for n in PROPS.iter().chain(["width", "height"].iter()) {
        methods.push((n, Some(canvas_method)));
    }
    methods.push(("_set", Some(canvas_set)));
    for n in ["createLinearGradient", "createRadialGradient", "createConicGradient"] {
        methods.push((n, Some(canvas_gradient)));
    }
    methods.push(("createPattern", Some(canvas_pattern)));
    methods.push(("createImageData", Some(canvas_image_data)));
    super::kinds::install_class(vm, "Canvas", &["Canvas"], Some(canvas_new), &methods, &[("new", Some(canvas_new))]);

    let mut parts: Vec<(&str, Option<NativeFn>)> = PATH_PARTS.iter().map(|(n, _)| (*n, Some(path_method as NativeFn))).collect();
    parts.push(("toString", None));
    super::kinds::install_class(vm, "Path2D", &["Path2D"], Some(path_new), &parts, &[("new", Some(path_new))]);
    super::kinds::install_class(vm, "CanvasGradient", &[], None, &[("addColorStop", Some(gradient_add_stop))], &[]);
    super::kinds::install_class(vm, "CanvasPattern", &[], None, &[], &[]);

    vm.natives(&[
        ("_canvas_settle", canvas_settle),
        ("_canvas_handle", canvas_handle),
        ("_canvas_history", canvas_history),
        ("_canvas_log", canvas_log),
        ("_canvas_image", canvas_image),
    ]);
}

// ---- a host for tests: keeps what was drawn as text ----

/// what a canvas of the Recorder was told: its commands as text, and its properties as they were set
#[derive(Default)]
struct Recorded {
    log: Vec<String>,
    props: HashMap<String, Vec<u8>>,
}

/// a canvas host that draws nothing: it keeps the commands as text (see _canvas_log); measureText
/// gives 10 pixels a character, a property what it was set to
#[derive(Default)]
pub struct Recorder {
    next: u32,
    canvases: HashMap<u32, Recorded>,
}

impl CanvasHost for Recorder {
    fn create(&mut self, _width: u32, _height: u32) -> Result<u32, String> {
        self.next += 1;
        self.canvases.insert(self.next, Default::default());
        Ok(self.next)
    }
    fn draw(&mut self, handle: u32, cmd: &[u8]) {
        let Some(Recorded { log, props }) = self.canvases.get_mut(&handle) else { return };
        let text = describe(cmd);
        match cmd[0] {
            enc::RESET => props.clear(),
            enc::SET => {
                let mut r = Reader::new(cmd);
                let _ = r.u8();
                if let (Ok(name), Ok(_)) = (r.str(), r.u8()) {
                    props.insert(name, cmd[r.at..].to_vec());
                }
            }
            _ => {}
        }
        log.push(text);
    }
    fn read(&mut self, handle: u32, cmd: &[u8]) -> Vec<u8> {
        let mut w = Writer::default();
        let Some(Recorded { log, props }) = self.canvases.get_mut(&handle) else {
            w.u8(enc::ERROR);
            w.str("no such canvas");
            return w.0;
        };
        log.push(format!("? {}", describe(cmd)));
        let mut r = Reader::new(cmd);
        let kind = r.u8().unwrap_or(0);
        let name = r.str().unwrap_or_default();
        let _ = r.u8();
        match (kind, name.as_str()) {
            (enc::GET, n) => match props.get(n) {
                Some(v) => return v.clone(),
                None => w.u8(enc::NULL),
            },
            (_, "measureText") => {
                let text = match r.u8() {
                    Ok(enc::STR) => r.str().unwrap_or_default(),
                    _ => String::new(),
                };
                w.u8(enc::OBJECT);
                w.u32(1);
                w.str("width");
                w.num(10.0 * text.chars().count() as f64);
            }
            (_, "getImageData") => {
                let mut n = [0u32; 4];
                for slot in n.iter_mut() {
                    if let (Ok(enc::NUM), Ok(v)) = (r.u8(), r.f64()) {
                        *slot = v as u32;
                    }
                }
                w.u8(enc::IMAGE);
                w.u32(n[2]);
                w.u32(n[3]);
                w.0.extend(std::iter::repeat_n(0, (n[2] * n[3] * 4) as usize));
            }
            _ => w.u8(enc::NULL),
        }
        w.0
    }
    fn release(&mut self, handle: u32) {
        self.canvases.remove(&handle);
    }
    fn log(&self, handle: u32) -> Option<Vec<String>> {
        self.canvases.get(&handle).map(|c| c.log.clone())
    }
}
