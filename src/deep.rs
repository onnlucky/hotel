// Equality, order and hash of values nested deep: as in ops.rs, with what is still to be done on the
// heap. The functions there recurse, and come here when they are DEEP levels down, so that no value
// overflows the host stack. What a kind of value compares is only there (eq_parts, cmp_parts).

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::collections::Table;
use crate::heap::addr;
use crate::ops::*;
use crate::value::Value;

/// how many levels the functions in ops.rs recurse
pub const DEEP: u32 = 500;

/// a value that is part of one that is compared or hashed. Not a counted reference: when those go, each
/// is looked at as part of a cycle, which costs more than the comparison
#[derive(Clone, Copy)]
struct Part(*const Value);
impl Part {
    fn of(v: &Value) -> Part {
        Part(v)
    }
}
impl std::ops::Deref for Part {
    type Target = Value;
    fn deref(&self) -> &Value {
        // SAFETY: it is in the value that the caller of eq, cmp, hash or check holds (EqParts and CmpParts
        // are given the parts themselves, no copies), and nothing changes a value while they run: they
        // call no hotel code
        unsafe { &*self.0 }
    }
}

fn table_of(v: &Value) -> &Table {
    match v {
        Value::Map(m) => &m.table,
        Value::Set(s) => &s.table,
        _ => unreachable!("no table"),
    }
}

// ---- equal ----

enum Goal {
    /// these are equal; as keys if true
    Pair(Part, Part, bool),
    /// the entry at of the first has an equal one in the second; its hash, if known
    Find(Part, Part, usize, Option<u32>, bool),
    /// the key of the last choice is found
    Found,
}

/// a key that is being compared with the keys like it in another table
struct Choice {
    x: Part,
    y: Part,
    at: usize,
    hash: u32,
    /// where to look on, and the entry of y it is compared with
    cursor: usize,
    with: usize,
    strict: bool,
    /// how many goals there were
    goals: usize,
}

struct EqDeep<'a> {
    goals: &'a mut Vec<Goal>,
    strict: bool,
}
impl EqParts for EqDeep<'_> {
    fn pair(&mut self, a: &Value, b: &Value) -> bool {
        if !(has_parts(a) && has_parts(b)) {
            return if self.strict { eq_at::<true>(a, b, 0) } else { eq_at::<false>(a, b, 0) };
        }
        self.goals.push(Goal::Pair(Part::of(a), Part::of(b), self.strict));
        true
    }
    fn tables(&mut self, a: &Value, b: &Value) -> bool {
        for (at, hash) in table_of(a).places() {
            self.goals.push(Goal::Find(Part::of(a), Part::of(b), at, hash, self.strict));
        }
        true
    }
}

/// eq_at for values that have parts
#[cold]
#[inline(never)]
pub fn eq(a: &Value, b: &Value, strict: bool) -> bool {
    let mut goals = vec![Goal::Pair(Part::of(a), Part::of(b), strict)];
    let mut choices: Vec<Choice> = vec![];
    while let Some(goal) = goals.pop() {
        let ok = match goal {
            Goal::Pair(a, b, strict) => eq_parts(&a, &b, &mut EqDeep { goals: &mut goals, strict }),
            Goal::Find(x, y, at, hash, strict) => {
                let hash = match hash {
                    _ if !table_of(&y).has_index() => 0,
                    Some(hash) => hash,
                    None => key_hash(&table_of(&x).entries[at].0),
                };
                choices.push(Choice { x, y, at, hash, cursor: 0, with: 0, strict, goals: goals.len() });
                false
            }
            // a table has a key once: there is no other to try when the values differ
            Goal::Found => {
                let c = choices.pop().expect("a choice for what was found");
                match (&table_of(&c.x).entries[c.at].1, &table_of(&c.y).entries[c.with].1) {
                    _ if matches!(*c.x, Value::Set(_)) => true,
                    (v, w) => EqDeep { goals: &mut goals, strict: c.strict }.pair(v, w),
                }
            }
        };
        if ok {
            continue;
        }
        // the next key it may be, of the last choice that has one
        loop {
            let Some(c) = choices.last_mut() else { return false };
            goals.truncate(c.goals);
            let Some(with) = table_of(&c.y).next_like(c.hash, &mut c.cursor) else {
                choices.pop();
                continue;
            };
            c.with = with;
            goals.push(Goal::Found);
            let (k, l) = (&table_of(&c.x).entries[c.at].0, &table_of(&c.y).entries[with].0);
            if (EqDeep { goals: &mut goals, strict: true }).pair(k, l) {
                break;
            }
        }
    }
    true
}

// ---- order ----

enum Step {
    Pair(Part, Part),
    Known(Option<Ordering>),
}

struct CmpDeep<'a> {
    steps: &'a mut Vec<Step>,
    total: bool,
}
impl CmpParts for CmpDeep<'_> {
    fn total(&self) -> bool {
        self.total
    }
    fn pair(&mut self, a: &Value, b: &Value) -> Option<Ordering> {
        if ordered_by_parts(a, b) {
            self.steps.push(Step::Pair(Part::of(a), Part::of(b)));
            return Some(Ordering::Equal);
        }
        self.known(cmp_at(a, b, 0, self.total))
    }
    fn known(&mut self, o: Option<Ordering>) -> Option<Ordering> {
        if o != Some(Ordering::Equal) {
            self.steps.push(Step::Known(o));
        }
        // the parts before it can still differ
        Some(Ordering::Equal)
    }
}

/// cmp_at for values that are ordered by their parts
#[cold]
#[inline(never)]
pub fn cmp(a: &Value, b: &Value, total: bool) -> Option<Ordering> {
    // the steps to do, the first one last
    let mut steps = vec![Step::Pair(Part::of(a), Part::of(b))];
    // the pairs of objects of a mutable class it met: such an object can have itself as a part
    let mut met = HashSet::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Known(o) => return o,
            Step::Pair(a, b) => {
                if let (Value::UObject(x), Value::UObject(y)) = (&*a, &*b) {
                    if x.cls.mutable && !met.insert((addr(x), addr(y))) {
                        continue;
                    }
                }
                let from = steps.len();
                cmp_parts(&a, &b, &mut CmpDeep { steps: &mut steps, total });
                steps[from..].reverse();
            }
        }
    }
    Some(Ordering::Equal)
}

// ---- hash ----

/// part at of a value, a key and its value being two; None after the last
fn part(v: &Value, at: usize) -> Option<Part> {
    match v {
        Value::List(l) => l.items.get(at).map(Part::of),
        Value::Result(l) => l.get(at).map(Part::of),
        Value::Object(o) => o.vals.borrow().get(at).map(Part::of),
        Value::Map(m) => m.table.entries.get(at / 2).map(|(k, v)| Part::of(if at.is_multiple_of(2) { k } else { v })),
        Value::Set(s) => s.table.entries.get(at).map(|(k, _)| Part::of(k)),
        _ => None,
    }
}

struct Hashing {
    v: Part,
    /// the names of the fields of an object of a class, and where they are
    fields: Vec<(crate::value::Sym, Part)>,
    at: usize,
    hash: u64,
    /// of the key of a Map, while its value is hashed
    key: u64,
}

/// hash_at for values that have parts
#[cold]
#[inline(never)]
pub fn hash<H: HashOf>(v: &Value) -> u64 {
    let mut open: Vec<Hashing> = vec![];
    let mut next = Part::of(v);
    loop {
        // the hash of a value without parts, or of one all of whose parts are done
        let mut done = None;
        let start = match &*next {
            Value::List(_) => 7,
            Value::Result(_) => 11,
            Value::Object(_) => 13,
            Value::Map(_) => 17,
            Value::Set(_) => 19,
            Value::UObject(o) if !o.cls.mutable => 23,
            v => {
                done = Some(hash_at::<H>(v, 0));
                0
            }
        };
        if done.is_none() {
            let fields = match &*next {
                Value::UObject(o) => {
                    let fields = o.fields.borrow();
                    o.seen().map(|at| Some((o.cls.order[at].clone(), Part::of(fields[at].as_ref()?)))).collect()
                }
                _ => Some(vec![]),
            };
            match fields {
                Some(fields) => open.push(Hashing { v: next, fields, at: 0, hash: start, key: 0 }),
                None => {
                    note_unhashable(&next);
                    done = Some(0);
                }
            }
        }
        // on to the next part that is not done
        next = loop {
            if let Some(h) = done.take() {
                let Some(o) = open.last_mut() else { return h };
                let at = o.at;
                o.at += 1;
                let mut add = |h: u64| o.hash = o.hash.wrapping_mul(31).wrapping_add(h);
                match &*o.v {
                    Value::Object(x) => {
                        add(H::text(&x.keys[at]));
                        add(h);
                    }
                    Value::UObject(_) => {
                        add(H::text(&o.fields[at].0));
                        add(h);
                    }
                    Value::Map(_) if at.is_multiple_of(2) => o.key = h,
                    Value::Map(_) => o.hash = o.hash.wrapping_add(o.key.wrapping_mul(31).wrapping_add(h)),
                    Value::Set(_) => o.hash = o.hash.wrapping_add(h),
                    _ => add(h),
                }
            }
            let o = open.last_mut().expect("a value that is being hashed");
            let p = match &*o.v {
                Value::UObject(_) => o.fields.get(o.at).map(|(_, f)| *f),
                v => part(v, o.at),
            };
            match p {
                Some(p) => break p,
                None => done = open.pop().map(|o| o.hash),
            }
        };
    }
}

/// check_parts for values nested deep
#[cold]
#[inline(never)]
pub fn check(v: &Value) {
    let mut open = vec![Part::of(v)];
    while let Some(v) = open.pop() {
        parts_to_check(&v, |p| {
            if has_parts(p) {
                open.push(Part::of(p))
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::{List, Map, Object, Set};
    use crate::heap::gc;
    use crate::value::Str;

    struct Random(u64);
    impl Random {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
        /// few different values, so that many are equal
        fn value(&mut self, depth: u64) -> Value {
            let size = self.below(4);
            match self.below(if depth == 0 { 5 } else { 11 }) {
                0 | 1 => Value::Int(self.below(3) as i64),
                2 => Value::Float(self.below(3) as f64),
                3 => Value::str(["a", "b"][self.below(2) as usize]),
                4 => Value::Null,
                5..=7 => Value::list((0..size).map(|_| self.value(depth - 1)).collect()),
                8 => {
                    let pairs = (0..size).map(|i| (Str::sym(["x", "y", "z"][i as usize]), self.value(depth - 1)));
                    Value::Object(Object::from_pairs(pairs.collect()))
                }
                // some with an index
                kind => {
                    let mut table = Table::new();
                    let big = if self.below(4) == 0 { 7 } else { 0 };
                    for i in 0..big {
                        table.set(Value::list(vec![Value::Int(i)]), Value::Null);
                    }
                    for _ in 0..size {
                        let v = if kind == 9 { self.value(depth - 1) } else { Value::Null };
                        table.set(self.value(depth - 1), v);
                    }
                    if kind == 9 { Value::Map(gc(Map { table })) } else { Value::Set(gc(Set { table })) }
                }
            }
        }
    }

    #[test]
    fn the_same_on_the_heap_as_on_the_stack() {
        let mut random = Random(1);
        let (mut equal, mut less) = (0, 0);
        for _ in 0..200_000 {
            let (a, b) = (random.value(3), random.value(3));
            for total in [false, true] {
                if ordered_by_parts(&a, &b) {
                    assert_eq!(cmp(&a, &b, total), cmp_at(&a, &b, 0, total));
                }
            }
            less += (value_cmp(&a, &b) == Some(Ordering::Less)) as u32;
            if has_parts(&a) && has_parts(&b) {
                assert_eq!(eq(&a, &b, false), value_eq(&a, &b));
                assert_eq!(eq(&a, &b, true), same_key(&a, &b));
                assert_eq!(same_key(&a, &b), value_eq(&a, &b) && key_hash(&a) == key_hash(&b));
                equal += value_eq(&a, &b) as u32;
            }
            assert_eq!(hash::<Shown>(&a), value_hash(&a));
            assert_eq!(hash::<Quick>(&a), hash_at::<Quick>(&a, 0));
        }
        assert!(equal > 1000 && less > 1000, "{equal} {less}");
    }

    #[test]
    fn nested_deep() {
        const N: usize = 200_000;
        let nest = |end: i64, around: &dyn Fn(Value) -> Value| (0..N).fold(Value::Int(end), |v, _| around(v));
        let single = |v| {
            let mut table = Table::new();
            table.set(v, Value::Null);
            table
        };
        let kinds: [&dyn Fn(Value) -> Value; 4] = [
            &|v| Value::List(gc(List::new(vec![Value::Int(1), v]))),
            &|v| Value::Object(Object::from_pairs(vec![(Str::sym("next"), v)])),
            &|v| Value::Set(gc(Set { table: single(v) })),
            &|v| Value::Map(gc(Map { table: single(v) })),
        ];
        for around in kinds {
            let (a, b, c) = (nest(1, around), nest(1, around), nest(2, around));
            assert!(value_eq(&a, &b) && !value_eq(&a, &c));
            assert!(value_hash(&a) == value_hash(&b) && key_hash(&a) != key_hash(&c));
            assert_eq!(total_cmp(&a, &b), 0);
            assert_ne!(total_cmp(&a, &c), 0);
            check_hashable(&a);
        }
    }
}
