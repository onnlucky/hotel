// The names of the parameters of the natives, so that a call can give them by name: `x.round(digits=2)`.
// A name that a native does not have is an error. test/spec/params.tl compares these with the docs.

use crate::args::Args;
use crate::collections::{List, Object};
use crate::heap::{gc, Gc};
use crate::preview::Suggest;
use crate::value::{Str, Value};
use crate::vm::{Flow, Native, Vm};

/// the parameters of the natives that have any, by name in order (binary search). `name`: put at its
/// place among the positional arguments, all before it must be given; `name?`: is null when it is left
/// out and one after it is given; `name=`: the native looks for the name itself; `~name=`: as that, not
/// documented; `*`: takes any number of values here; `**`: takes any name, or tells itself which not
const PARAMS: &[(&str, &str)] = &[
    ("Args", "**"),
    ("Args.block", "**"),
    ("Args.from", "list, object"),
    ("Args.get", "key, default"),
    ("Args.has", "key"),
    ("Args.invoke", "fn"),
    ("Args.slice", "first?, last"),
    ("Buffer.find", "bytes, from=, upto="),
    ("Buffer.new", "*"),
    ("Buffer.read", "max"),
    ("Buffer.readString", "max"),
    ("Buffer.startsWith", "bytes"),
    ("Buffer.write", "*"),
    ("Bytes", "*"),
    ("Bytes.endsWith", "bytes"),
    ("Bytes.find", "bytes, from="),
    ("Bytes.get", "index, default"),
    ("Bytes.mutable", "*"),
    ("Bytes.slice", "first?, last"),
    ("Bytes.startsWith", "bytes"),
    ("Canvas.arc", "x, y, radius, start, end, counterclockwise"),
    ("Canvas.arcTo", "x1, y1, x2, y2, radius"),
    ("Canvas.bezierCurveTo", "cx1, cy1, cx2, cy2, x, y"),
    ("Canvas.clearRect", "x, y, width, height"),
    ("Canvas.clip", "path?, rule"),
    ("Canvas.createConicGradient", "angle, x, y"),
    ("Canvas.createImageData", "width, height"),
    ("Canvas.createLinearGradient", "x0, y0, x1, y1"),
    ("Canvas.createPattern", "image, repetition"),
    ("Canvas.createRadialGradient", "x0, y0, r0, x1, y1, r1"),
    ("Canvas.drawImage", "image, x, y, width, height"),
    ("Canvas.ellipse", "x, y, radiusX, radiusY, rotation, start, end, counterclockwise"),
    ("Canvas.fill", "path?, rule"),
    ("Canvas.fillRect", "x, y, width, height"),
    ("Canvas.fillText", "text, x, y, maxWidth"),
    ("Canvas.getImageData", "x, y, width, height"),
    ("Canvas.isPointInPath", "x, y"),
    ("Canvas.isPointInStroke", "x, y"),
    ("Canvas.lineTo", "x, y"),
    ("Canvas.measureText", "text"),
    ("Canvas.moveTo", "x, y"),
    ("Canvas.new", "width?, height"),
    ("Canvas.putImageData", "image, x, y"),
    ("Canvas.quadraticCurveTo", "cx, cy, x, y"),
    ("Canvas.rect", "x, y, width, height"),
    ("Canvas.rotate", "angle"),
    ("Canvas.roundRect", "x, y, width, height, radii"),
    ("Canvas.scale", "x, y"),
    ("Canvas.setLineDash", "lengths"),
    ("Canvas.setTransform", "a, b, c, d, e, f"),
    ("Canvas.stroke", "path"),
    ("Canvas.strokeRect", "x, y, width, height"),
    ("Canvas.strokeText", "text, x, y, maxWidth"),
    ("Canvas.transform", "a, b, c, d, e, f"),
    ("Canvas.translate", "x, y"),
    ("CanvasGradient.addColorStop", "offset, color"),
    ("Decimal", "value, digits, rounding="),
    ("Decimal.precision", "digits, fn"),
    ("Decimal.rounding", "mode, fn"),
    ("Float", "value"),
    ("Frame.get", "index"),
    ("Function.call", "**"),
    ("Hash.add", "*"),
    ("Hash.addAll", "stream"),
    ("Image.clear", "color"),
    ("Image.fromData", "bytes, width, height, format="),
    ("Image.fromGrid", "lines, colors"),
    ("Image.new", "width, height, alpha="),
    ("Image.put", "bytes, x?, y?, w?, h?, format="),
    ("Image.set", "x, y, color"),
    ("Image.writePNG", "file"),
    ("List", "*"),
    ("List.add", "*"),
    ("List.all", "fn"),
    ("List.any", "fn"),
    ("List.cat", "*"),
    ("List.contains", "element"),
    ("List.count", "fn"),
    ("List.each", "fn"),
    ("List.filter", "fn"),
    ("List.find", "element, from="),
    ("List.get", "index, default, wrap="),
    ("List.has", "element"),
    ("List.indexOf", "element"),
    ("List.join", "separator, ~sep="),
    ("List.map", "fn"),
    ("List.max", "default"),
    ("List.min", "default"),
    ("List.mutable", "*"),
    ("List.prepend", "*"),
    ("List.reduce", "fn, initial="),
    ("List.remove", "index"),
    ("List.set", "index, element"),
    ("List.slice", "first?, last"),
    ("List.sort", "fn"),
    ("Map", "**"),
    ("Map.all", "fn"),
    ("Map.any", "fn"),
    ("Map.count", "fn"),
    ("Map.del", "*"),
    ("Map.each", "fn"),
    ("Map.filter", "fn"),
    ("Map.find", "value"),
    ("Map.get", "key, default"),
    ("Map.has", "key"),
    ("Map.map", "fn"),
    ("Map.max", "default"),
    ("Map.min", "default"),
    ("Map.mutable", "*, default=, **"),
    ("Map.reduce", "fn, initial="),
    ("Map.set", "key, value"),
    ("Map.sort", "fn"),
    ("Match.get", "index"),
    ("Match.group", "index"),
    ("Match.toString", "width="),
    ("MutableBytes.add", "*"),
    ("MutableBytes.insert", "index, *"),
    ("MutableBytes.remove", "index"),
    ("MutableBytes.set", "index, byte"),
    ("MutableBytes.splice", "first, last, *"),
    ("MutableList.add", "*"),
    ("MutableList.cat", "*"),
    ("MutableList.insert", "index, *"),
    ("MutableList.prepend", "*"),
    ("MutableList.remove", "index"),
    ("MutableList.set", "index, value"),
    ("MutableList.sortInPlace", "fn"),
    ("MutableList.splice", "first, last, *"),
    ("MutableMap.del", "*"),
    ("MutableMap.get", "key, default"),
    ("MutableMap.mutable", ""), // the method, not Map.mutable
    ("MutableMap.set", "key, value"),
    ("MutableMap.setAll", "*"),
    ("MutableSet.add", "*"),
    ("MutableSet.addAll", "*"),
    ("MutableSet.del", "*"),
    ("MutableSet.differenceInPlace", "*"),
    ("MutableSet.intersectInPlace", "*"),
    ("MutableSet.unionInPlace", "*"),
    ("Number.round", "digits, rounding="),
    ("Number.times", "fn"),
    ("Number.to", "last, fn"),
    ("Object", "value"),
    ("Object.del", "object, *"),
    ("Object.each", "object, fn"),
    ("Object.get", "object, key"),
    ("Object.has", "object, key"),
    ("Object.hash", "object"),
    ("Object.inherit", "*"),
    ("Object.keys", "object"),
    ("Object.map", "object, fn"),
    ("Object.merge", "*"),
    ("Object.set", "object, *"),
    ("Object.size", "object"),
    ("Object.toMap", "object"),
    ("Object.values", "object"),
    ("Path2D.addPath", "path"),
    ("Path2D.new", "path"),
    ("Queue.add", "*"),
    ("Regex", "pattern, flags="),
    ("Regex.find", "text, from="),
    ("Regex.match", "text, ~from="),
    ("Regex.toString", "width="),
    ("Set", "*"),
    ("Set.add", "*"),
    ("Set.del", "*"),
    ("Set.difference", "*"),
    ("Set.filter", "fn"),
    ("Set.find", "element"),
    ("Set.get", "index, default"),
    ("Set.has", "element"),
    ("Set.indexOf", "element"),
    ("Set.intersect", "*"),
    ("Set.mutable", "*"),
    ("Set.slice", "first?, last"),
    ("Set.sort", "fn"),
    ("Set.union", "*"),
    ("StackTrace.frame", "index"),
    ("StackTrace.get", "index"),
    ("String.cat", "*"),
    ("String.code", "index"),
    ("String.each", "fn"),
    ("String.endsWith", "text"),
    ("String.find", "text, from=, upto=, backward="),
    ("String.get", "index"),
    ("String.map", "fn"),
    ("String.replace", "from, to"),
    ("String.slice", "first?, last"),
    ("String.split", "on, trim=, keepempty=, limit="),
    ("String.startsWith", "text, from"),
    ("String.times", "n"),
    ("String.trim", "chars"),
    ("Task.add", "*"),
    ("Task.background", "on"),
    ("Task.holdsLock", "value"),
    ("Task.new", "**"),
    ("Task.run", "fn"),
    ("Task.setLocals", "object"),
    ("Task.sleep", "seconds"),
    ("Task.stacktrace", "skip"),
    ("Var.new", "value"),
    ("Var.set", "value"),
    ("WeakMap.del", "*"),
    ("WeakMap.get", "key, default"),
    ("WeakMap.has", "key"),
    ("WeakMap.set", "key, value"),
    ("WeakValueMap.get", "key, default"),
    ("WeakValueMap.has", "key"),
    ("WeakValueMap.set", "key, value"),
    ("acos", "x"),
    ("add", "a, b"),
    ("asin", "x"),
    ("assert", "condition, *"),
    ("atan", "x"),
    ("atan2", "y, x"),
    ("band", "a, b"),
    ("bnot", "a"),
    ("bool", "value, yes=, no="),
    ("bor", "a, b"),
    ("bxor", "a, b"),
    ("catch", "block"),
    ("compare", "a, b"),
    ("cos", "angle"),
    ("cosh", "x"),
    ("crypto.Hash", "name"),
    ("crypto.Hmac", "name, key"),
    ("crypto.equal", "a, b"),
    ("crypto.hash", "name, *"),
    ("crypto.hmac", "name, key, *"),
    ("crypto.md5", "*"),
    ("crypto.randomBytes", "n"),
    ("crypto.sha1", "*"),
    ("crypto.sha224", "*"),
    ("crypto.sha256", "*"),
    ("crypto.sha384", "*"),
    ("crypto.sha512", "*"),
    ("div", "a, b"),
    ("eq", "a, b"),
    ("fdiv", "a, b"),
    ("gcd", "*"),
    ("gmtime", "time"),
    ("goto", "call"),
    ("gt", "a, b"),
    ("gte", "a, b"),
    ("identity", "value"),
    ("idiv", "a, b"),
    ("if", "condition, then, else="),
    ("io.readlink", "path, otherwise"),
    ("isBignum", "value"),
    ("isBool", "value"),
    ("isBuffer", "value"),
    ("isBytes", "value"),
    ("isDecimal", "value"),
    ("isDefined", "value"),
    ("isFloat", "value"),
    ("isFrame", "value"),
    ("isFunction", "value"),
    ("isInt", "value"),
    ("isList", "value"),
    ("isMap", "value"),
    ("isMutableBytes", "value"),
    ("isMutableList", "value"),
    ("isMutableMap", "value"),
    ("isMutableObject", "value"),
    ("isMutableSet", "value"),
    ("isNull", "value"),
    ("isNumber", "value"),
    ("isObject", "value"),
    ("isRegex", "value"),
    ("isSet", "value"),
    ("isString", "value"),
    ("isUndefined", "value"),
    ("lcm", "*"),
    ("localtime", "time"),
    ("loop", "block"),
    ("lsh", "a, n"),
    ("lt", "a, b"),
    ("lte", "a, b"),
    ("mod", "a, b"),
    ("mul", "a, b"),
    ("multi", "*"),
    ("neg", "a"),
    ("neq", "a, b"),
    ("not", "value"),
    ("out", "*"),
    ("parse", "**"),
    ("pow", "a, b"),
    ("print", "*, sep=, begin=, end="),
    ("random", "from, to"),
    ("repr", "value"),
    ("return", "*"),
    ("rrsh", "a, n"),
    ("rsh", "a, n"),
    ("show", "**"),
    ("sin", "angle"),
    ("sinh", "x"),
    ("sqrt", "x"),
    ("str", "value"),
    ("strftime", "format, time"),
    ("strptime", "format, text, ~timestamp="),
    ("sub", "a, b"),
    ("tan", "angle"),
    ("tanh", "x"),
    ("throw", "value"),
    ("time", "object"),
    ("type", "value"),
    ("while", "condition"),
];

/// where the parameters of a kind's methods are when it has none of its own for them: those it shares
/// with another kind take the same (FALLBACK_TYPES in modules/completion.tl)
fn shares(kind: &str) -> &'static [&'static str] {
    match kind {
        "Int" | "Float" | "Decimal" | "Num" => &["Number"],
        "MutableList" | "Set" | "Bytes" | "Args" => &["List"],
        "MutableSet" | "IdentitySet" => &["Set", "List"],
        "MutableMap" => &["Map"],
        "MutableBytes" => &["Bytes", "List"],
        "WeakValueMap" => &["WeakMap"],
        "Path2D" => &["Canvas"],
        "Native" | "BLazy" | "BLazyData" => &["Function"],
        _ => &[],
    }
}

fn params_of(key: &str) -> Option<&'static str> {
    PARAMS.binary_search_by(|(k, _)| (*k).cmp(key)).ok().map(|at| PARAMS[at].1)
}

/// the parameters of the native that is member name of of (a kind or global): None for one hotel uses
/// itself, which gets its arguments as they are
fn member_params(of: &str, name: &str) -> Option<&'static str> {
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || of.starts_with('_') {
        return None;
    }
    let look = |name: &str| {
        std::iter::once(of).chain(shares(of).iter().copied()).find_map(|of| params_of(&format!("{of}.{name}")))
    };
    if name == "call" {
        // `Decimal(1.5)`, and `xs(1)`, which is xs[1]
        return look(name).or_else(|| params_of(of)).or_else(|| look("get")).or(Some("**"));
    }
    look(name).or(Some(""))
}

fn install_members(of: &str, members: &Object) {
    for (name, v) in members.keys.iter().zip(members.vals.borrow().iter()) {
        if let Value::Native(n) = v {
            n.params.set(member_params(of, name.as_str()));
        }
    }
}

/// give all natives their parameters; after they are all there
pub fn install(vm: &mut Vm) {
    debug_assert!(PARAMS.windows(2).all(|w| w[0].0 < w[1].0));
    for (name, v) in &vm.globals {
        let name = name.as_str();
        match v {
            Value::Native(n) if !name.starts_with('_') => n.params.set(Some(params_of(name).unwrap_or(""))),
            Value::Object(o) => install_members(name, o),
            Value::Class(c) => {
                if let Some(Value::Native(n)) = &*c.constructor.borrow() {
                    n.params.set(Some(params_of(name).unwrap_or("")));
                }
                install_members(name, &c.statics.borrow());
                install_members(name, &c.methods.borrow());
            }
            _ => {}
        }
    }
    let built_in = crate::value::KIND_SLOTS.iter().zip(&vm.kind_table).filter_map(|(name, k)| Some((name, k.as_ref()?)));
    for (name, kind) in vm.kinds.iter().chain(built_in) {
        if let Some(o) = &*kind.klass.borrow() {
            install_members(name, o);
        }
    }
    vm.native("_params_of", names_of_params);
}

/// a parameter as written in PARAMS: its name, and the mark
fn split(p: &str) -> (&str, char) {
    match p.trim_start_matches('~') {
        p if p.ends_with(['=', '?']) => (&p[..p.len() - 1], p.chars().last().unwrap()),
        p => (p, ' '),
    }
}

/// a call of a native with the arguments it gives by name at their places; None when it is right as it is
#[cold]
#[inline(never)]
pub fn place_named(vm: &mut Vm, call: &Gc<Args>) -> Option<Result<Gc<Args>, Flow>> {
    let Value::Native(n) = &call.fn_ else { return None };
    let params = n.params.get().filter(|p| *p != "**" && !only_block(call))?;
    place(vm, call, n, params)
}

/// is a block all that a call gives by name: any native may get one
#[inline(never)]
pub fn only_block(call: &Args) -> bool {
    call.names.is_none() || (call.nnamed == 1 && call.block().is_some())
}

fn place(vm: &mut Vm, call: &Gc<Args>, n: &Native, params: &str) -> Option<Result<Gc<Args>, Flow>> {
    let names = call.names.as_ref()?;
    let all: Vec<&str> = params.split(", ").filter(|p| !p.is_empty()).collect();
    // as in a call of a hotel function: what has a name goes to its place, the others fill the rest
    let places: Vec<(&str, char)> = all.iter().map(|p| split(p)).filter(|(p, mark)| *mark != '=' && !p.starts_with('*')).collect();
    let mut placed: Vec<Option<Value>> = vec![None; places.len()];
    let mut kept: Vec<(Str, Value)> = vec![];
    let mut change = false;
    for (name, v) in names.items.iter().zip(&call.data) {
        let Value::Str(name) = name else { continue };
        let twice = if let Some(at) = places.iter().position(|(p, _)| *p == name.as_str()) {
            change = true;
            placed[at].replace(v.clone()).is_some()
        } else if name.as_str() == "block" || all.contains(&"**") || all.iter().any(|p| split(p) == (name.as_str(), '=')) {
            let twice = kept.iter().any(|(k, _)| k.ptr_eq(name));
            kept.push((name.clone(), v.clone()));
            twice
        } else {
            return Some(Err(unknown(vm, n, name, &all)));
        };
        if twice {
            return Some(Err(vm.argument_error(format!("'{}' got its argument '{}' twice", n.name, name))));
        }
    }
    if !change {
        return None;
    }
    let mut others = call.positional().into_iter();
    for p in placed.iter_mut().filter(|p| p.is_none()) {
        *p = others.next();
    }
    let last = placed.iter().rposition(|p| p.is_some()).map_or(0, |at| at + 1);
    let mut data = Vec::with_capacity(call.data.len() + 1);
    for (v, (name, mark)) in placed.into_iter().zip(&places).take(last) {
        match v {
            Some(v) => data.push(v),
            None if *mark == '?' => data.push(Value::Null),
            None => return Some(Err(vm.argument_error(format!("'{}' misses its argument '{}'", n.name, name)))),
        }
    }
    data.extend(others);
    let mut args = (**call).clone();
    let mut names = vec![Value::Null; data.len()];
    args.nnamed = kept.len();
    for (name, v) in kept {
        names.push(Value::Str(name));
        data.push(v);
    }
    args.names = (args.nnamed > 0).then(|| gc(List::new(names)));
    args.data = data;
    Some(Ok(gc(args)))
}

fn unknown(vm: &mut Vm, n: &Native, name: &Str, all: &[&str]) -> Flow {
    let known: Vec<&str> = all.iter().filter(|p| !p.starts_with(['*', '~'])).map(|p| split(p).0).collect();
    let mut close = Suggest::new(name.as_str());
    known.iter().for_each(|k| close.add(k));
    let hint = match close.text() {
        hint if !hint.is_empty() => hint,
        _ if known.is_empty() => String::new(),
        _ => format!(", it has: {}", known.join(", ")),
    };
    vm.argument_error(format!("'{}' has no argument named '{}'{}", n.name, name, hint))
}

/// the place of the argument that a call of n gives by name, for Native::lazy; None for one that n
/// looks up by its name
#[cold]
#[inline(never)]
pub fn place_of(n: &Native, name: &str) -> Option<usize> {
    n.params.get()?.split(", ").position(|p| split(p).0 == name && split(p).1 != '=')
}

/// _params_of(value, name): the parameters of a native as in PARAMS, of the global value or its member
/// name; null when it is not a native, or one that takes its arguments as they are
fn names_of_params(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let of = args.arg(0);
    let native = match args.get(1) {
        Some(Value::Str(name)) => vm.resolve(&of, &name.intern()),
        _ => match &of {
            Value::Class(c) => c.constructor.borrow().clone(),
            _ => Some(of.clone()),
        },
    };
    match native {
        Some(Value::Native(n)) => n.params.get().map_or(Value::Null, Value::str).into(),
        _ => Value::Null.into(),
    }
}
