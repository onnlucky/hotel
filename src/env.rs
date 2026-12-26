// Env: the locals of a running function (or block), and the scope its closures capture.

use std::cell::{Cell, RefCell};

use crate::args::Args;
use crate::code::Closure;
use crate::heap::{gc, Gc};
use crate::natives::frames::FrameValue;
use crate::value::Value;

/// The env of a statement of the repl or live editor continues from the frames before it. It has a slot for each
/// name of those that its code uses: with the value of a name that is no var, and empty for a var, which stays in
/// the env it is defined in
pub struct Link {
    pub prev: Gc<FrameValue>,
    /// (slot, the env that has the var, its slot there)
    pub vars: Vec<(usize, Gc<Env>, usize)>,
}
impl crate::heap::Trace for Link {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.gc(&self.prev);
        self.vars.iter().for_each(|(_, e, _)| t.gc(e));
    }
}

pub struct Env {
    pub parent: Option<Gc<Env>>,
    /// the call it is of. Not a cell: args are older than their env, so a cycle never needs this
    /// link cut to be freed (see heap.rs)
    pub args: Option<Gc<Args>>,
    pub link: RefCell<Option<Gc<Link>>>, // for the repl: what this one continues from
    pub data: RefCell<Vec<Option<Value>>>,
    pub run: RefCell<Option<Value>>, // the run the live editor traces this call in
    pub epoch: Cell<i64>,
    /// the vars that closures share make an env an actor too: `x op= v` holds this lock while an
    /// operator of hotel code runs, a store waits while another task holds it (natives/core.rs)
    pub lock: crate::task::Lock,
}

impl Env {
    /// the env of a call to code with size locals
    pub fn new(size: usize, parent: Option<Gc<Env>>, args: Option<Gc<Args>>) -> Gc<Env> {
        gc(Env {
            parent,
            args,
            link: RefCell::new(None),
            data: RefCell::new(vec![None; size]),
            run: RefCell::new(None),
            epoch: Cell::new(crate::journal::epoch_now()),
            lock: Default::default(),
        })
    }

    /// an env of nothing
    pub fn blank() -> Gc<Env> {
        Env::new(0, None, None)
    }

    pub fn size(&self) -> usize {
        self.data.borrow().len()
    }

    /// the names of the locals: those of the code it is a call of
    pub fn names(&self) -> &[Value] {
        match self.args.as_ref().and_then(|a| a.code()) {
            Some(code) => &code.localnames.items,
            None => &[],
        }
    }

    /// the function it is a call of. A block that ran without one gets it now, kept after the locals
    /// so it is the same one each time
    pub fn function(&self) -> Value {
        let Some(args) = &self.args else { return Value::Null };
        let Value::Code(code) = &args.fn_ else { return args.fn_.clone() };
        let size = code.localnames.items.len();
        let mut data = self.data.borrow_mut();
        if data.len() == size {
            data.push(Some(Value::Closure(gc(Closure { code: code.clone(), env: self.parent.clone() }))));
        }
        data[size].clone().unwrap_or(Value::Null)
    }

    #[inline]
    pub fn get(&self, at: usize) -> Option<Value> {
        self.data.borrow().get(at).cloned().flatten()
    }

    #[inline]
    pub fn set(&self, at: usize, v: Value) {
        if let Some(slot) = self.data.borrow_mut().get_mut(at) {
            *slot = Some(v);
        }
    }

    /// the env depth scopes up, without counting it
    #[inline]
    pub fn parent_ref(&self, depth: usize) -> Option<&Env> {
        let mut env = self;
        for _ in 0..depth {
            env = env.parent.as_deref()?;
        }
        Some(env)
    }

    /// this env, of code with those imports, continues from the frame prev
    pub fn link_to(&self, prev: Gc<FrameValue>, imports: &[(usize, usize)]) {
        let mut vars = vec![];
        for &(slot, from) in imports {
            let Some((f, at)) = prev.local(from) else { continue };
            if f.is_var(at) {
                vars.push((slot, f.env.clone(), at));
            } else if let Some(v) = f.env.get(at) {
                self.set(slot, v);
            }
        }
        *self.link.borrow_mut() = Some(gc(Link { prev, vars }));
    }

    /// the names of the locals with their values (None: not set yet), the last one with a name is the one it
    /// means; for a statement of the repl first those of the statements before it
    pub fn scope(&self) -> Vec<(Value, Option<Value>)> {
        let link = self.link.borrow().clone();
        let mut res = link.map_or(vec![], |l| l.prev.all());
        let imports = self.args.as_ref().and_then(|a| a.code()).and_then(|c| c.imports.as_ref());
        for (i, name) in self.names().iter().enumerate() {
            if !imports.is_some_and(|m| m.slots.iter().any(|s| s.0 == i)) {
                res.push((name.clone(), self.get(i)));
            }
        }
        res
    }
}

impl Env {
    /// a mutable variable, also when it is one of a frame before
    #[inline]
    pub fn get_var(&self, at: usize) -> Option<Value> {
        if let Some(v) = self.get(at) {
            return Some(v);
        }
        let link = self.link.borrow();
        let (_, env, at) = link.as_ref()?.vars.iter().find(|v| v.0 == at)?;
        env.get(*at)
    }
}

impl Gc<Env> {
    /// the env that holds mutable variable at, and its slot there
    pub fn var_target(&self, at: usize) -> (Gc<Env>, usize) {
        self.var_target_link(at).unwrap_or_else(|| (self.clone(), at))
    }

    /// as var_target, but None when it is this env (the common case: no links)
    #[inline]
    pub fn var_target_link(&self, at: usize) -> Option<(Gc<Env>, usize)> {
        let link = self.link.borrow();
        let (_, env, at) = link.as_ref()?.vars.iter().find(|v| v.0 == at)?;
        Some((env.clone(), *at))
    }

    /// the env that holds mutable variable at when it is one of a frame before; at becomes its slot there
    #[inline]
    pub fn linked_target(&self, at: &mut usize) -> Option<Gc<Env>> {
        if self.link.borrow().is_none() {
            return None;
        }
        let (env, slot) = self.var_target_link(*at)?;
        *at = slot;
        Some(env)
    }

    /// the env depth scopes up, borrowed
    #[inline]
    pub fn parent_at(&self, depth: usize) -> Option<&Gc<Env>> {
        let mut env = self;
        for _ in 0..depth {
            env = env.parent.as_ref()?;
        }
        Some(env)
    }
}

impl crate::heap::Trace for Env {
    fn trace(&self, t: &mut crate::heap::Tracer) {
        t.opt(&self.parent);
        t.opt(&self.args);
        if let Ok(l) = self.link.try_borrow() {
            t.opt(&l)
        }
        if let Ok(data) = self.data.try_borrow() {
            t.values(data.iter().flatten())
        }
        if let Ok(r) = self.run.try_borrow() {
            t.values(r.iter())
        }
    }
    fn clear_cells(&self) {
        if let Ok(mut data) = self.data.try_borrow_mut() {
            data.iter_mut().for_each(|v| *v = None);
        }
        if let Ok(mut c) = self.link.try_borrow_mut() {
            *c = None;
        }
        if let Ok(mut c) = self.run.try_borrow_mut() {
            *c = None;
        }
    }
}
