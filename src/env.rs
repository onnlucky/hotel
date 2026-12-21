// Env: the locals of a running function (or block), and the scope its closures capture.

use std::cell::{Cell, RefCell};

use crate::args::Args;
use crate::collections::List;
use crate::heap::{gc, Gc};
use crate::value::Value;

pub struct Env {
    pub parent: Option<Gc<Env>>,
    pub args: RefCell<Option<Gc<Args>>>,
    pub link: RefCell<Option<Gc<Env>>>, // for the repl: envs linked so mutable variables carry over
    pub names: Gc<List>,
    pub data: RefCell<Vec<Option<Value>>>,
    pub run: RefCell<Option<Value>>, // the run the live editor traces this call in
    pub epoch: Cell<i64>,
    /// the vars that closures share make an env an actor too: `x op= v` holds this lock while an
    /// operator of hotel code runs, a store waits while another task holds it (natives/core.rs)
    pub lock: crate::task::Lock,
}

impl Env {
    pub fn new(names: Gc<List>, parent: Option<Gc<Env>>, args: Option<Gc<Args>>) -> Gc<Env> {
        let n = names.items.len();
        gc(Env {
            parent,
            args: RefCell::new(args),
            link: RefCell::new(None),
            names,
            data: RefCell::new(vec![None; n]),
            run: RefCell::new(None),
            epoch: Cell::new(crate::journal::epoch_now()),
            lock: Default::default(),
        })
    }

    pub fn size(&self) -> usize {
        self.names.items.len()
    }

    pub fn args(&self) -> Option<Gc<Args>> {
        self.args.borrow().clone()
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


    /// link this env to an earlier one, taking its values (tlEnvLink_)
    pub fn link_to(&self, link: &Gc<Env>, localvars: Option<&Gc<List>>) {
        let size = link.size();
        let mut mustlink = false;
        {
            let from = link.data.borrow();
            let mut data = self.data.borrow_mut();
            for i in 0..size.min(data.len()) {
                if let Some(lv) = localvars {
                    if lv.items.get(i).map_or(false, |v| v.truthy()) {
                        mustlink = from[i].is_some();
                        continue;
                    }
                }
                data[i] = from[i].clone();
            }
        }
        *self.link.borrow_mut() = if mustlink { Some(link.clone()) } else { link.link.borrow().clone() };
    }
}

impl Env {
    /// a mutable variable, following links (tlEnvGetVar); borrows, so a read counts nothing
    #[inline]
    pub fn get_var(&self, at: usize) -> Option<Value> {
        if let Some(v) = self.get(at) {
            return Some(v);
        }
        let mut link = self.link.borrow().clone();
        while let Some(l) = link {
            if at >= l.size() {
                return None;
            }
            if let Some(v) = l.get(at) {
                return Some(v);
            }
            link = l.link.borrow().clone();
        }
        None
    }
}

impl Gc<Env> {
    /// the env that holds mutable variable at, following links (envVarTarget)
    pub fn var_target(&self, at: usize) -> Gc<Env> {
        self.var_target_link(at).unwrap_or_else(|| self.clone())
    }

    /// as var_target, but None when it is this env (the common case: no links)
    #[inline]
    pub fn var_target_link(&self, at: usize) -> Option<Gc<Env>> {
        let mut env = self.link.borrow().clone()?;
        let mut prev: Option<Gc<Env>> = None;
        loop {
            if at >= env.size() {
                return prev;
            }
            let next = env.link.borrow().clone();
            prev = Some(env);
            match next {
                Some(n) => env = n,
                None => return prev,
            }
        }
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
        t.gc(&self.names);
        if let Ok(a) = self.args.try_borrow() {
            t.opt(&a)
        }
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
        for cell in [&self.args] {
            if let Ok(mut c) = cell.try_borrow_mut() {
                *c = None;
            }
        }
        if let Ok(mut c) = self.link.try_borrow_mut() {
            *c = None;
        }
        if let Ok(mut c) = self.run.try_borrow_mut() {
            *c = None;
        }
    }
}
