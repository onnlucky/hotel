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

    /// a mutable variable, following links (tlEnvGetVar)
    pub fn get_var(self: &Gc<Env>, at: usize) -> Option<Value> {
        let mut env = self.clone();
        loop {
            if let Some(v) = env.get(at) {
                return Some(v);
            }
            let link = env.link.borrow().clone();
            match link {
                Some(l) if at < l.size() => env = l,
                _ => return None,
            }
        }
    }

    /// the env that holds mutable variable at, following links (envVarTarget)
    pub fn var_target(self: &Gc<Env>, at: usize) -> Gc<Env> {
        let link = self.link.borrow().clone();
        let Some(mut env) = link else { return self.clone() };
        let mut prev = self.clone();
        loop {
            if at >= env.size() {
                return prev;
            }
            let next = env.link.borrow().clone();
            prev = env;
            match next {
                Some(n) => env = n,
                None => return prev,
            }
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

    pub fn parent_at(self: &Gc<Env>, depth: usize) -> Option<Gc<Env>> {
        let mut env = self.clone();
        for _ in 0..depth {
            env = env.parent.clone()?;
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
