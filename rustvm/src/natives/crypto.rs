// crypto: hashes (md5, sha1, the sha2 family), HMAC, secure random bytes, and comparing Bytes in
// constant time. The hashes are the RustCrypto crates, the same code in wasm and natively; random
// bytes come from the host (getentropy, or crypto.getRandomValues in a browser), see Vm::entropy.
//
//   crypto.sha256("abc").toHex          a hash as Bytes; a String is hashed as its utf8
//   crypto.hash("sha256", x)            by name: md5 sha1 sha224 sha256 sha384 sha512
//   h = crypto.Hash("sha256")           incremental: h.add(x) returns h, h.digest the hash so far
//   crypto.hmac("sha256", key, msg)     crypto.Hmac("sha256", key) is a Hash keyed with key
//   crypto.randomBytes(16)              an outside effect: a tape replays it
//   crypto.equal(a, b)                  Bytes equal, in a time that does not depend on where they differ
//
// A Hash is mutable, compared by identity; an undo journal records its state before the first
// change, as it does for MutableBytes. The C VM's openssl.md5 and openssl.sha1 are here too.

use std::cell::{Cell, RefCell};

use hmac::{Hmac, KeyInit};
use sha2::digest::{FixedOutput, Update};

use crate::args::Args;
use crate::heap::{gc, Gc};
use crate::value::{Sym, Value};
use crate::vm::{downcast_opaque, Flow, NativeFrame, Opaque, Step, Vm};

use super::buffers::{bytes_of, bytes_value, mutable_bytes_of};
use super::kinds::Buffer;

/// the most randomBytes gives at once
const MAX_RANDOM: i64 = 1024 * 1024;

pub fn install(vm: &mut Vm) {
    let mut fns: Vec<(&str, Option<crate::vm::NativeFn>)> = vec![
        ("hash", Some(hash)),
        ("Hash", Some(hash_new)),
        ("hmac", Some(hmac)),
        ("Hmac", Some(hmac_new)),
        ("randomBytes", Some(random_bytes)),
        ("equal", Some(equal)),
    ];
    for (name, _, _) in ALGORITHMS {
        fns.push((name, Some(digest_named)));
    }
    vm.global("crypto", Value::Object(Vm::methods(&fns)));
    // the C VM's openssl module: its hashes; its tls streams (ssl.tl) are not here
    #[cfg(not(target_arch = "wasm32"))]
    let new_codec: crate::vm::NativeFn = super::tls::new_codec;
    #[cfg(target_arch = "wasm32")]
    let new_codec: crate::vm::NativeFn = super::todo;
    vm.global(
        "openssl",
        Value::Object(Vm::methods(&[
            ("md5", Some(digest_named)),
            ("sha1", Some(digest_named)),
            ("newCodec", Some(new_codec)),
        ])),
    );
    super::kinds::install_class(vm, "Hash", &[], None, HASH, &[]);
}

const HASH: &[(&str, Option<crate::vm::NativeFn>)] = &[
    ("add", Some(hash_add)),
    ("addAll", Some(hash_add_all)),
    ("digest", Some(hash_digest)),
    ("algorithm", Some(hash_algorithm)),
    ("size", Some(hash_size)),
    ("count", Some(hash_count)),
];

// ---- the algorithms ----

/// a hash in progress, of any algorithm
pub trait Hasher {
    fn update(&mut self, data: &[u8]);
    /// the hash of what was added so far; it can go on after
    fn result(&self) -> Vec<u8>;
    fn boxed(&self) -> Box<dyn Hasher>;
}

impl<T: Update + FixedOutput + Clone + 'static> Hasher for T {
    fn update(&mut self, data: &[u8]) {
        Update::update(self, data)
    }
    fn result(&self) -> Vec<u8> {
        self.clone().finalize_fixed().to_vec()
    }
    fn boxed(&self) -> Box<dyn Hasher> {
        Box::new(self.clone())
    }
}

const ALGORITHMS: &[(&str, fn() -> Box<dyn Hasher>, fn(&[u8]) -> Box<dyn Hasher>)] = &[
    ("md5", || Box::new(md5::Md5::default()), |k| keyed::<md5::Md5>(k)),
    ("sha1", || Box::new(sha1::Sha1::default()), |k| keyed::<sha1::Sha1>(k)),
    ("sha224", || Box::new(sha2::Sha224::default()), |k| keyed::<sha2::Sha224>(k)),
    ("sha256", || Box::new(sha2::Sha256::default()), |k| keyed::<sha2::Sha256>(k)),
    ("sha384", || Box::new(sha2::Sha384::default()), |k| keyed::<sha2::Sha384>(k)),
    ("sha512", || Box::new(sha2::Sha512::default()), |k| keyed::<sha2::Sha512>(k)),
];

fn keyed<D: hmac::EagerHash + 'static>(key: &[u8]) -> Box<dyn Hasher>
where
    Hmac<D>: Update + FixedOutput + Clone,
{
    // an HMAC takes a key of any length
    Box::new(<Hmac<D> as KeyInit>::new_from_slice(key).expect("hmac takes any key"))
}

fn algorithm(name: &str) -> Option<usize> {
    let name = name.to_ascii_lowercase().replace('-', "");
    ALGORITHMS.iter().position(|(n, _, _)| *n == name)
}

fn algorithm_arg(vm: &mut Vm, v: Option<&Value>) -> Result<usize, Flow> {
    let names = || ALGORITHMS.iter().map(|(n, _, _)| *n).collect::<Vec<_>>().join(" ");
    match v {
        Some(Value::Str(s)) => algorithm(s.as_str())
            .ok_or_else(|| vm.fail(format!("not a hash: \"{}\"; there are: {}", s.as_str(), names()))),
        v => Err(vm.fail(format!(
            "expected the name of a hash ({}), not {}",
            names(),
            v.map_or("nothing".into(), crate::print::tl_str)
        ))),
    }
}

/// the bytes to hash: a String (its utf8), Bytes, MutableBytes, or what a Buffer holds (not read)
fn with_input<R>(v: Option<&Value>, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    match v? {
        Value::Str(s) => Some(f(s.as_str().as_bytes())),
        v => {
            if let Some(b) = bytes_of(v) {
                return Some(f(&b.0));
            }
            if let Some(b) = mutable_bytes_of(v) {
                return Some(f(&b.data.borrow()));
            }
            let Value::Opaque(o) = v else { return None };
            let b = downcast_opaque::<Buffer>(o)?;
            let r = *b.read.borrow();
            let data = b.data.borrow();
            Some(f(&data[r..]))
        }
    }
}

fn input_error(vm: &mut Vm, what: &str, v: Option<&Value>) -> Flow {
    vm.fail(format!(
        "{}: expected a String, Bytes, MutableBytes or Buffer, not {}",
        what,
        v.map_or("nothing".into(), crate::print::tl_str)
    ))
}

// ---- one shot ----

/// crypto.sha256(x) and the others: the method name is the algorithm
fn digest_named(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let name = args.method.as_ref().map(|m| m.as_str().to_string()).unwrap_or_default();
    let Some(at) = algorithm(&name) else { return vm.fail(format!("not a hash: {}", name)) };
    match with_input(args.get(0), |d| {
        let mut h = (ALGORITHMS[at].1)();
        h.update(d);
        h.result()
    }) {
        Some(r) => bytes_value(r).into(),
        None => input_error(vm, &name, args.get(0)),
    }
}

/// crypto.hash(name, x)
fn hash(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let at = match algorithm_arg(vm, args.get(0)) {
        Ok(at) => at,
        Err(f) => return f,
    };
    match with_input(args.get(1), |d| {
        let mut h = (ALGORITHMS[at].1)();
        h.update(d);
        h.result()
    }) {
        Some(r) => bytes_value(r).into(),
        None => input_error(vm, "hash", args.get(1)),
    }
}

/// crypto.hmac(name, key, x)
fn hmac(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let at = match algorithm_arg(vm, args.get(0)) {
        Ok(at) => at,
        Err(f) => return f,
    };
    let Some(mut h) = with_input(args.get(1), |k| (ALGORITHMS[at].2)(k)) else {
        return input_error(vm, "hmac key", args.get(1));
    };
    match with_input(args.get(2), |d| h.update(d)) {
        Some(()) => bytes_value(h.result()).into(),
        None => input_error(vm, "hmac", args.get(2)),
    }
}

// ---- Hash: incremental ----

pub struct State {
    pub hasher: Box<dyn Hasher>,
    /// how many bytes were added
    pub count: u64,
}
impl Clone for State {
    fn clone(&self) -> State {
        State { hasher: self.hasher.boxed(), count: self.count }
    }
}

pub struct Hash {
    /// "sha256", or "hmac-sha256"
    pub name: String,
    pub size: usize,
    pub state: RefCell<State>,
    pub version: Cell<i64>,
    pub epoch: Cell<i64>, // see journal.rs
}

impl Opaque for Hash {
    fn kind_name(&self) -> &'static str {
        "Hash"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn to_text(&self, _v: &Value) -> String {
        let n = self.state.borrow().count;
        format!("<Hash {} of {} byte{}>", self.name, n, if n == 1 { "" } else { "s" })
    }
}

impl crate::heap::Trace for Hash {
    const MAY_CYCLE: bool = false;
}

impl crate::journal::Journaled for Hash {
    fn epoch(&self) -> &Cell<i64> {
        &self.epoch
    }
    fn bump(&self) {
        self.version.set(self.version.get() + 1)
    }
    fn save(this: &Gc<Self>) -> crate::journal::Entry {
        crate::journal::Entry::Hash(this.clone(), this.state.borrow().clone())
    }
}

fn new_hash(name: String, hasher: Box<dyn Hasher>) -> Value {
    let size = hasher.result().len();
    Value::Opaque(crate::heap::gc_opaque(Hash {
        name,
        size,
        state: RefCell::new(State { hasher, count: 0 }),
        version: Cell::new(0),
        epoch: Cell::new(crate::journal::epoch_now()),
    }))
}

pub fn hash_of(v: Option<&Value>) -> Option<Gc<Hash>> {
    match v? {
        Value::Opaque(o) => downcast_opaque::<Hash>(o),
        _ => None,
    }
}

/// crypto.Hash(name): an empty Hash
fn hash_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    match algorithm_arg(vm, args.get(0)) {
        Ok(at) => new_hash(ALGORITHMS[at].0.to_string(), (ALGORITHMS[at].1)()).into(),
        Err(f) => f,
    }
}

/// crypto.Hmac(name, key): an empty Hash keyed with key
fn hmac_new(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let at = match algorithm_arg(vm, args.get(0)) {
        Ok(at) => at,
        Err(f) => return f,
    };
    match with_input(args.get(1), |k| (ALGORITHMS[at].2)(k)) {
        Some(h) => new_hash(format!("hmac-{}", ALGORITHMS[at].0), h).into(),
        None => input_error(vm, "Hmac key", args.get(1)),
    }
}

/// add data to h, recorded in the journal of the task first
fn add(vm: &mut Vm, h: &Gc<Hash>, v: Option<&Value>) -> Option<Flow> {
    // check the input before recording a change
    if with_input(v, |_| ()).is_none() {
        return Some(input_error(vm, "Hash.add", v));
    }
    if let Some(f) = vm.change(h) {
        return Some(f);
    }
    with_input(v, |d| {
        let mut s = h.state.borrow_mut();
        s.hasher.update(d);
        s.count += d.len() as u64;
    });
    None
}

/// h.add(x, ...): add Strings, Bytes, MutableBytes or Buffers; returns h
fn hash_add(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(h) = hash_of(args.this()) else { return vm.fail("expected a Hash") };
    for i in 0..args.size() {
        if let Some(f) = add(vm, &h, args.get(i)) {
            return f;
        }
    }
    args.this().unwrap().clone().into()
}

/// h.addAll(stream): add all a stream gives (its readInto) until its end; returns h
fn hash_add_all(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(h) = hash_of(args.this()) else { return vm.fail("expected a Hash") };
    let Some(stream) = args.get(0).cloned() else { return vm.fail("Hash.addAll: expected a stream") };
    let name = crate::value::sym("readInto");
    let Some(read) = vm.resolve(&stream, &name) else {
        return vm.fail(format!("Hash.addAll: expected a stream (with a readInto), not {}", crate::print::tl_str(&stream)));
    };
    let buf = super::buffers::buffer_value(Buffer::from_bytes(vec![]));
    Flow::Push(Box::new(AddAll { this: args.this().unwrap().clone(), hash: h, stream, name, read, buf, started: false }))
}

struct AddAll {
    this: Value,
    hash: Gc<Hash>,
    stream: Value,
    name: Sym,
    read: Value,
    buf: Value,
    started: bool,
}
impl NativeFrame for AddAll {
    fn name(&self) -> &str {
        "Hash.addAll"
    }
    fn resume(&mut self, vm: &mut Vm, value: Value) -> Step {
        if self.started {
            if let Some(Flow::Throw(e)) = add(vm, &self.hash, Some(&self.buf)) {
                return Step::Throw(e);
            }
            if let Value::Opaque(o) = &self.buf {
                if let Some(b) = downcast_opaque::<Buffer>(o) {
                    b.data.borrow_mut().clear();
                    *b.read.borrow_mut() = 0;
                }
            }
            // readInto gives how many bytes it read: 0 (or nothing) at the end
            let more = match &value {
                Value::Int(n) => *n > 0,
                v => v.truthy() && v.is_number(),
            };
            if !more {
                return Step::Done(self.this.clone());
            }
        }
        self.started = true;
        Step::Call(gc(Args::method_call(self.stream.clone(), self.name.clone(), self.read.clone(), vec![self.buf.clone()])))
    }
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.value(&self.this);
        t.value(&self.stream);
        t.value(&self.read);
        t.value(&self.buf);
    }
}

/// h.digest: the hash of what was added so far, as Bytes; h can take more after
fn hash_digest(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(h) = hash_of(args.this()) else { return vm.fail("expected a Hash") };
    let r = h.state.borrow().hasher.result();
    bytes_value(r).into()
}

fn hash_algorithm(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(h) = hash_of(args.this()) else { return vm.fail("expected a Hash") };
    Value::string(h.name.clone()).into()
}

/// h.size: how many bytes its digest is
fn hash_size(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(h) = hash_of(args.this()) else { return vm.fail("expected a Hash") };
    Value::Int(h.size as i64).into()
}

/// h.count: how many bytes were added
fn hash_count(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(h) = hash_of(args.this()) else { return vm.fail("expected a Hash") };
    let n = h.state.borrow().count;
    Value::Int(n as i64).into()
}

// ---- random, equal ----

/// crypto.randomBytes(n): n bytes from the host's secure random source; an outside effect, so
/// recorded and replayed when the task has a tape
fn random_bytes(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let n = match args.get(0).and_then(|v| v.as_int()) {
        Some(n) if (0..=MAX_RANDOM).contains(&n) => n as usize,
        _ => return vm.fail(format!("randomBytes: expected a count from 0 to {}", MAX_RANDOM)),
    };
    if vm.readonly() {
        return vm.fail("cannot do outside effects while read-only");
    }
    let key = Value::list(vec![Value::sym("randomBytes"), Value::Int(n as i64)]);
    let hit = match super::journals::tape_lookup(vm, &key) {
        Ok(hit) => hit,
        Err(f) => return f,
    };
    if let super::journals::Hit::Replay(Value::List(l)) = &hit {
        if let Some(b) = l.items.first() {
            return b.clone().into();
        }
    }
    let mut data = vec![0u8; n];
    if !(vm.entropy)(&mut data) {
        if let super::journals::Hit::Record = hit {
            vm.taping = vm.taping.saturating_sub(1);
        }
        return vm.fail("randomBytes: there is no secure random source here");
    }
    let b = bytes_value(data);
    if let super::journals::Hit::Record = hit {
        super::journals::tape_record(vm, key, Value::list(vec![b.clone()]));
    }
    b.into()
}

/// crypto.equal(a, b): whether two Bytes (or Strings) are the same, taking as long wherever they
/// differ (for comparing a MAC); only their sizes may show
fn equal(vm: &mut Vm, args: &Gc<Args>) -> Flow {
    let Some(a) = with_input(args.get(0), |d| d.to_vec()) else { return input_error(vm, "equal", args.get(0)) };
    let Some(same) = with_input(args.get(1), |b| {
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    }) else {
        return input_error(vm, "equal", args.get(1));
    };
    Value::Bool(same).into()
}

/// the secure random source of the platform: getentropy (see Vm::entropy)
pub fn entropy(buf: &mut [u8]) -> bool {
    #[cfg(unix)]
    {
        for chunk in buf.chunks_mut(256) {
            // SAFETY: chunk is valid for chunk.len() bytes, at most 256 as getentropy requires
            if unsafe { libc::getentropy(chunk.as_mut_ptr() as *mut libc::c_void, chunk.len()) } != 0 {
                return false;
            }
        }
        true
    }
    #[cfg(not(unix))]
    {
        let _ = buf;
        false
    }
}
