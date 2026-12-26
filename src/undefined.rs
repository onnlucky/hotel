// undefined: "no value possible here".
//
// An undefined is "open": it records where it was made and each frame
// it was returned to, one immutable node per step, and only when it causes an error is its origin
// worked out (see Vm::undefined_origin).

use crate::code::Code;
use crate::heap::{gc, Gc};
use crate::preview::preview;
use crate::value::{Str, Value};
use crate::vm::StackTrace;

/// what has elements by index, for the words of a Cause
#[derive(Clone, Copy)]
pub enum Kind {
    List,
    Set,
    Str,
    Bytes,
    Match,
    Map,
}

impl Kind {
    /// what it is called, and one and more of its elements
    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Kind::List => ("list", "element", "elements"),
            Kind::Set => ("set", "element", "elements"),
            Kind::Str => ("string", "character", "characters"),
            Kind::Bytes => ("Bytes", "byte", "bytes"),
            Kind::Match => ("match", "group", "groups"),
            Kind::Map => ("map", "key", "keys"),
        }
    }
}

/// why there is no value: kept as what was asked for, as a lookup that finds nothing is common and has
/// to be fast; only text() makes words of it
#[derive(Clone)]
pub enum Cause {
    Text(Str),
    /// a missing argument: its name or position
    Argument(Value),
    /// an index something of this size does not have
    Index(Value, usize, Kind),
    /// a key a map does not have; None for one that compares by identity, not to keep it alive
    Key(Option<Value>),
    /// a field an object does not have
    Field(Str),
    /// one of the values of `a, b = v`: which, how many there are, and whether v is one list
    Value(usize, usize, bool),
    /// the first, last, largest, ... of something without elements
    Empty(Kind),
}

impl Cause {
    pub fn text(&self) -> String {
        match self {
            Cause::Text(s) => s.as_str().to_string(),
            Cause::Argument(Value::Str(s)) => format!("missing argument '{}'", s),
            Cause::Argument(v) => format!("missing argument {}", crate::print::tl_str(v)),
            Cause::Index(at, size, kind) => {
                let (name, one, more) = kind.words();
                let has = match size {
                    _ if !at.is_number() => format!("a {} is indexed by a number", name),
                    0 if matches!(kind, Kind::Match) => "the pattern has no groups".into(),
                    0 => format!("the {} is empty", name),
                    _ if crate::number::to_i64(at) == 0 => format!("a {} starts at 1", name),
                    1 => format!("the {} has 1 {}", name, one),
                    n => format!("the {} has {} {}", name, n, more),
                };
                format!("no index {}, {}", preview(at), has)
            }
            Cause::Key(Some(k)) => format!("no key {} in the map", preview(k)),
            Cause::Key(None) => "no such key in the map".into(),
            Cause::Field(name) => format!("no field '{}' in the object", name),
            Cause::Value(at, size, list) => {
                let has = match size {
                    0 => "there are none".into(),
                    1 => "there is 1".into(),
                    n => format!("there are {}", n),
                };
                let hint = if *list { ", a list; write `..` in front of it to get its elements" } else { "" };
                format!("no value {}, {}{}", at, has, hint)
            }
            Cause::Empty(kind) => format!("the {} is empty", kind.words().0),
        }
    }
}

pub struct UndefStep {
    pub frame: u64, // the id of the code frame of this step
    pub code: Gc<Code>,
    pub pc: usize,
    pub read: bool, // read from a captured variable
}

pub struct UndefData {
    pub cause: Option<Cause>,
    pub prev: Option<Gc<UndefData>>,
    pub step: Option<UndefStep>,
    pub origin: Option<Gc<StackTrace>>, // once worked out (closed)
}

#[derive(Clone)]
pub struct Undef(pub Gc<UndefData>);

impl Undef {
    pub fn new(cause: Option<Cause>) -> Undef {
        Undef(gc(UndefData { cause, prev: None, step: None, origin: None }))
    }
    pub fn closed(cause: Option<Cause>, origin: Gc<StackTrace>) -> Undef {
        Undef(gc(UndefData { cause, prev: None, step: None, origin: Some(origin) }))
    }
    /// why there is no value, when that is known
    pub fn cause(&self) -> Option<&Cause> {
        self.0.cause.as_ref()
    }
    /// this undefined as seen in a frame at pc: a new step, unless that frame is its newest step
    pub fn step(&self, frame: u64, code: &Gc<Code>, pc: usize, read: bool) -> Undef {
        let u = &self.0;
        if u.origin.is_some() {
            return self.clone();
        }
        if let Some(s) = &u.step {
            if s.frame == frame {
                return self.clone();
            }
        }
        Undef(gc(UndefData {
            cause: u.cause.clone(),
            prev: if u.step.is_some() { Some(u.clone()) } else { None },
            step: Some(UndefStep { frame, code: code.clone(), pc, read }),
            origin: None,
        }))
    }
}

impl crate::heap::Trace for UndefData {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.opt(&self.prev);
        if let Some(s) = &self.step {
            t.gc(&s.code);
        }
        t.opt(&self.origin);
        if let Some(Cause::Argument(v) | Cause::Index(v, ..) | Cause::Key(Some(v))) = &self.cause {
            t.value(v);
        }
    }
}
