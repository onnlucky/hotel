// Args: the arguments of a call, what every function gets (hotel code sees it as `args`).
//
// A call has a function, optionally a target and method name (a method call: `this`), and raw
// arguments; when some are named, `names` has an entry per raw argument: its name, or null for a
// positional one.

use crate::collections::List;
use crate::heap::{gc, Gc};
use crate::value::{Str, Sym, Value};

#[derive(Clone)]
pub struct Args {
    pub fn_: Value,
    pub target: Option<Value>,
    pub method: Option<Sym>,
    pub names: Option<Gc<List>>,
    pub data: Vec<Value>,
    pub nnamed: usize,
    pub setter: bool,
}

thread_local! {
    pub static S_BLOCK: Sym = Str::sym("block");
    pub static S_LHS: Sym = Str::sym("lhs");
    pub static S_RHS: Sym = Str::sym("rhs");
    pub static S_THIS: Sym = Str::sym("this");
}

pub fn s_block() -> Sym {
    S_BLOCK.with(|s| s.clone())
}

impl Args {
    pub fn new(fn_: Value, data: Vec<Value>) -> Args {
        Args { fn_, target: None, method: None, names: None, data, nnamed: 0, setter: false }
    }
    pub fn empty() -> Gc<Args> {
        gc(Args::new(Value::Null, vec![]))
    }
    pub fn with_names(fn_: Value, data: Vec<Value>, names: Option<Gc<List>>) -> Args {
        let nnamed = names.as_ref().map_or(0, |n| n.items.iter().filter(|v| v.is_str()).count());
        Args { fn_, target: None, method: None, names, data, nnamed, setter: false }
    }
    pub fn method_call(target: Value, method: Sym, fn_: Value, data: Vec<Value>) -> Args {
        Args { fn_, target: Some(target), method: Some(method), names: None, data, nnamed: 0, setter: false }
    }

    /// a copy with fn, method and target replaced (tlArgsFrom)
    pub fn from(call: &Args, fn_: Value, method: Option<Sym>, target: Option<Value>) -> Args {
        let mut a = call.clone();
        a.fn_ = fn_;
        if method.is_some() || target.is_some() {
            a.method = method;
            a.target = target;
        } else {
            a.method = None;
            a.target = None;
        }
        a
    }

    /// the count of positional arguments
    #[inline]
    pub fn size(&self) -> usize {
        self.data.len() - self.nnamed
    }
    #[inline]
    pub fn raw_size(&self) -> usize {
        self.data.len()
    }
    pub fn named_size(&self) -> usize {
        self.nnamed
    }

    /// positional argument at (0 based)
    pub fn get(&self, at: usize) -> Option<&Value> {
        match &self.names {
            None => self.data.get(at),
            Some(names) => {
                if at >= self.size() {
                    return None;
                }
                let mut target = 0;
                for (i, n) in names.items.iter().enumerate() {
                    if !n.is_str() {
                        if target == at {
                            return self.data.get(i);
                        }
                        target += 1;
                    }
                }
                None
            }
        }
    }
    pub fn arg(&self, at: usize) -> Value {
        self.get(at).cloned().unwrap_or(Value::Null)
    }
    pub fn get_named(&self, name: &Sym) -> Option<&Value> {
        let names = self.names.as_ref()?;
        for (i, n) in names.items.iter().enumerate() {
            if let Value::Str(s) = n {
                if s.ptr_eq(name) {
                    return self.data.get(i);
                }
            }
        }
        None
    }
    pub fn named(&self, name: &str) -> Option<&Value> {
        self.get_named(&Str::sym(name))
    }
    pub fn block(&self) -> Option<&Value> {
        if self.names.is_none() {
            return None;
        }
        S_BLOCK.with(|b| self.get_named(b))
    }
    pub fn this(&self) -> Option<&Value> {
        self.target.as_ref()
    }
    /// the name of the raw argument at, if named
    pub fn name_at(&self, at: usize) -> Option<Sym> {
        match self.names.as_ref()?.items.get(at)? {
            Value::Str(s) => Some(s.clone()),
            _ => None,
        }
    }
    pub fn positional(&self) -> Vec<Value> {
        (0..self.size()).map(|i| self.arg(i)).collect()
    }
    pub fn named_pairs(&self) -> Vec<(Sym, Value)> {
        let mut res = vec![];
        if let Some(names) = &self.names {
            for (i, n) in names.items.iter().enumerate() {
                if let Value::Str(s) = n {
                    res.push((s.clone(), self.data[i].clone()));
                }
            }
        }
        res
    }
}

impl crate::heap::Trace for Args {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.value(&self.fn_);
        t.values(self.target.iter());
        t.opt(&self.names);
        t.values(&self.data);
    }
}
