// undefined: "no value possible here".
//
// As in the C VM (vm/error.c) an undefined is "open": it records where it was made and each frame
// it was returned to, one immutable node per step, and only when it causes an error is its origin
// worked out (see Vm::undefined_origin).

use crate::code::Code;
use crate::heap::{gc, Gc};
use crate::value::Str;
use crate::vm::StackTrace;

pub struct UndefStep {
    pub frame: u64, // the id of the code frame of this step
    pub code: Gc<Code>,
    pub pc: usize,
    pub read: bool, // read from a captured variable
}

pub struct UndefData {
    pub msg: Option<Str>,
    pub prev: Option<Gc<UndefData>>,
    pub step: Option<UndefStep>,
    pub origin: Option<Gc<StackTrace>>, // once worked out (closed)
}

#[derive(Clone)]
pub struct Undef(pub Gc<UndefData>);

impl Undef {
    pub fn new(msg: Option<Str>) -> Undef {
        Undef(gc(UndefData { msg, prev: None, step: None, origin: None }))
    }
    pub fn closed(msg: Option<Str>, origin: Gc<StackTrace>) -> Undef {
        Undef(gc(UndefData { msg, prev: None, step: None, origin: Some(origin) }))
    }
    pub fn msg(&self) -> Option<&Str> {
        self.0.msg.as_ref()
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
            msg: u.msg.clone(),
            prev: if u.step.is_some() { Some(u.clone()) } else { None },
            step: Some(UndefStep { frame, code: code.clone(), pc, read }),
            origin: None,
        }))
    }
}

impl crate::heap::Trace for UndefData {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.opt(&self.prev);
        t.opt(&self.origin);
    }
}
