// The hotel heap: reference counting, and a cycle collector for what counting cannot free.
//
// Every heap value is a `Gc<T>`: a pointer to a box with a header (the counts, a color, its place in
// the roots) in front of the value. When the count drops to zero the value is freed at once, as an
// `Rc` would. Hotel makes cycles (a recursive function holds the env that holds it, a traced run
// holds its parent that holds it), and those the cycle collector frees.
//
// The collector is synchronous trial deletion (Bacon & Rajan, "Concurrent Cycle Collection in
// Reference Counted Systems", 2001), with the refinements of Nim's ORC:
// - a value whose count drops to a value that is not zero may have just become garbage held only
//   by a cycle: it is remembered as a possible root (once: its place in the roots is in its header,
//   so a root that is freed leaves the roots at once)
// - types that cannot be part of a cycle (strings, numbers, code, ...) are never roots and are not
//   traced into (`Trace::MAY_CYCLE`)
// - collecting the roots is one batch: mark gray (taking away the counts the cycles hold of
//   themselves), scan (what still has a count is held from outside: black again, and all it holds),
//   collect white; with explicit stacks, never on the host stack
// - when to collect adapts: collections that free little of what they touch wait longer
//
// Collection only happens when the VM asks (`collect_if_due`, between tasks), never inside a drop.
// It frees white values without unsafe freeing: their counts are made right again, the collector
// holds each, empties the mutable cells (`Trace::clear_cells`, which breaks the cycles: every cycle runs
// through a cell written after its value was made) and lets go, so the counts free them as usual. A
// `trace` that leaves out a value makes it look held from outside: a leak, never a wrong free.

use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::cell::{Cell, UnsafeCell};
use std::marker::PhantomData;
use std::ops::Deref;
use std::ptr::{self, NonNull};

// ---- what the heap types tell the collector ----

pub trait Trace {
    /// can a value of this type be part of a cycle; when not, it is never a root, and values
    /// holding it do not trace into it
    const MAY_CYCLE: bool = true;
    /// name each Gc this value holds (`t.gc(..)`, `t.value(..)`); one left out only leaks
    fn trace(&self, _t: &mut Tracer) {}
    /// let go of what the mutable cells hold: the value is garbage, held only by a cycle
    fn clear_cells(&self) {}
    /// this value cannot be part of a cycle, though its type can (an immutable list of numbers):
    /// asked of the live values a collection looked at; it is then never a root, nor traced into
    /// again, as CPython untracks tuples (a change in place must make it a possible cycle again,
    /// see `Gc::get_mut`)
    fn acyclic(&self) -> bool {
        false
    }
}

pub struct Tracer<'a> {
    out: &'a mut Vec<NonNull<Header>>,
}

impl<'a> Tracer<'a> {
    #[inline]
    pub fn gc<T: ?Sized>(&mut self, g: &Gc<T>) {
        let h = g.header();
        if h.bits.get() & MAY_CYCLE != 0 {
            self.out.push(g.ptr.cast());
        }
    }
    #[inline]
    pub fn opt<T: ?Sized>(&mut self, g: &Option<Gc<T>>) {
        if let Some(g) = g {
            self.gc(g);
        }
    }
    #[inline]
    pub fn value(&mut self, v: &crate::value::Value) {
        v.trace(self);
    }
    pub fn values<'v>(&mut self, vs: impl IntoIterator<Item = &'v crate::value::Value>) {
        for v in vs {
            v.trace(self);
        }
    }
}

// ---- the box ----

// the bits of a header: its index in the roots plus one (0: not a root), whether a WeakMap holds it,
// its color, and whether it may be part of a cycle
const ROOT: u32 = (1 << 28) - 1;
const WEAK: u32 = 1 << 28;
const COLOR: u32 = 3 << 29;
const BLACK: u32 = 0; // in use (also: not looked at)
const GRAY: u32 = 1 << 29; // reached from a root, its counts of the others taken away
const WHITE: u32 = 2 << 29; // garbage, as far as the scan knows
const GARBAGE: u32 = 3 << 29; // being freed: no longer a possible root
const MAY_CYCLE: u32 = 1 << 31;

/// in front of every value: 16 bytes, as an Rc's (weak references are kept aside, see
/// natives/weakmap.rs)
#[repr(C)]
pub struct Header {
    /// the count, and in bit 31 TRAP: a decrement must look at it (it may be part of a cycle, and
    /// is not a possible root yet); so a drop tests one thing, as an Rc's
    rc: Cell<u32>,
    bits: Cell<u32>,
    vt: &'static VTable,
}

const TRAP: u32 = 1 << 31;
const COUNT: u32 = TRAP - 1;

impl Header {
    #[inline]
    fn count(&self) -> u32 {
        self.rc.get() & COUNT
    }
    #[inline]
    fn set_trap(&self, on: bool) {
        let rc = self.rc.get();
        self.rc.set(if on { rc | TRAP } else { rc & COUNT });
    }
    /// a decrement must look at it when it may be part of a cycle and is not a root (nor garbage)
    #[inline]
    fn update_trap(&self) {
        let b = self.bits.get();
        self.set_trap(b & MAY_CYCLE != 0 && b & ROOT == 0 && b & COLOR != GARBAGE);
    }
    #[inline]
    fn root(&self) -> u32 {
        self.bits.get() & ROOT
    }
    #[inline]
    fn set_root(&self, r: u32) {
        assert!(r <= ROOT, "too many possible roots");
        self.bits.set(self.bits.get() & !ROOT | r);
    }
}

struct VTable {
    trace: unsafe fn(NonNull<Header>, &mut Tracer),
    clear: unsafe fn(NonNull<Header>),
    /// drop a strong reference (that of the collector)
    release: unsafe fn(NonNull<Header>),
    acyclic: unsafe fn(NonNull<Header>) -> bool,
}

trait HasVTable {
    const VT: &'static VTable;
}

impl<T: Trace> HasVTable for T {
    const VT: &'static VTable = &VTable { trace: trace_of::<T>, clear: clear_of::<T>, release: release_of::<T>, acyclic: acyclic_of::<T> };
}

unsafe fn trace_of<T: Trace>(h: NonNull<Header>, t: &mut Tracer) {
    let b = h.cast::<GcBox<T>>().as_ptr();
    (*b).value.trace(t);
    if (*b).h.bits.get() & WEAK != 0 {
        // as the key of a WeakMap it holds the value there
        crate::natives::weakmap::trace_owned(ptr::addr_of!((*b).value) as *const u8 as usize, t);
    }
}
unsafe fn clear_of<T: Trace>(h: NonNull<Header>) {
    let b = h.cast::<GcBox<T>>().as_ptr();
    (*b).value.clear_cells();
    if (*b).h.bits.get() & WEAK != 0 {
        crate::natives::weakmap::clear_owned(ptr::addr_of!((*b).value) as *const u8 as usize);
    }
}
unsafe fn acyclic_of<T: Trace>(h: NonNull<Header>) -> bool {
    let b = h.cast::<GcBox<T>>().as_ptr();
    (*b).h.bits.get() & WEAK == 0 && (*b).value.acyclic()
}
unsafe fn no_acyclic(_: NonNull<Header>) -> bool {
    true
}
unsafe fn release_of<T: Trace>(h: NonNull<Header>) {
    drop(Gc::<T> { ptr: h.cast(), _p: PhantomData })
}

static NO_VT: VTable = VTable { trace: no_trace, clear: no_clear, release: no_release, acyclic: no_acyclic };
unsafe fn no_trace(_: NonNull<Header>, _: &mut Tracer) {}
unsafe fn no_clear(_: NonNull<Header>) {}
unsafe fn no_release(_: NonNull<Header>) {
    unreachable!("a slice is never collected")
}

#[repr(C)]
struct GcBox<T: ?Sized> {
    h: Header,
    value: T,
}

fn header_for<T: Trace>() -> Header {
    Header {
        rc: Cell::new(if T::MAY_CYCLE { TRAP | 1 } else { 1 }),
        bits: Cell::new(if T::MAY_CYCLE { MAY_CYCLE } else { 0 }),
        vt: T::VT,
    }
}

// ---- Gc ----

pub struct Gc<T: ?Sized> {
    ptr: NonNull<GcBox<T>>,
    _p: PhantomData<GcBox<T>>,
}

#[inline]
pub fn gc<T: Trace>(v: T) -> Gc<T> {
    Gc::new(v)
}

#[inline]
pub fn same<T: ?Sized>(a: &Gc<T>, b: &Gc<T>) -> bool {
    Gc::ptr_eq(a, b)
}

#[inline]
pub fn addr<T: ?Sized>(a: &Gc<T>) -> usize {
    Gc::as_ptr(a) as *const u8 as usize
}

impl<T: Trace> Gc<T> {
    pub fn new(v: T) -> Gc<T> {
        let b = Box::new(GcBox { h: header_for::<T>(), value: v });
        Gc { ptr: NonNull::from(Box::leak(b)), _p: PhantomData }
    }
}

impl<T: ?Sized> Gc<T> {
    #[inline]
    fn header(&self) -> &Header {
        unsafe { &(*self.ptr.as_ptr()).h }
    }

    #[inline]
    pub fn ptr_eq(a: &Gc<T>, b: &Gc<T>) -> bool {
        ptr::addr_eq(a.ptr.as_ptr(), b.ptr.as_ptr())
    }

    #[inline]
    pub fn as_ptr(a: &Gc<T>) -> *const T {
        unsafe { ptr::addr_of!((*a.ptr.as_ptr()).value) }
    }

    #[inline]
    pub fn strong_count(a: &Gc<T>) -> usize {
        a.header().count() as usize
    }

    /// can this value be part of a cycle (see `Trace::acyclic`)
    #[inline]
    pub fn may_cycle(a: &Gc<T>) -> bool {
        a.header().bits.get() & MAY_CYCLE != 0
    }

    /// the value, when this is the only reference to it, to change in place without making it a
    /// possible cycle again: only for changes that add no value that may be one
    #[inline]
    pub fn get_mut_acyclic(a: &mut Gc<T>) -> Option<&mut T> {
        let h = a.header();
        // what a WeakMap holds is not counted, but would see the change
        if h.count() == 1 && h.bits.get() & WEAK == 0 {
            Some(unsafe { &mut (*a.ptr.as_ptr()).value })
        } else {
            None
        }
    }

    /// whether a WeakMap holds this value: it is told when the value is freed
    #[inline]
    pub fn set_weak(a: &Gc<T>, on: bool) {
        let b = &a.header().bits;
        b.set(if on { b.get() | WEAK } else { b.get() & !WEAK });
    }

    /// this value may be part of a cycle from now on, also when its type cannot: it became the key of
    /// a WeakMap, and holds its value there
    pub fn may_cycle_now(a: &Gc<T>) {
        let h = a.header();
        h.bits.set(h.bits.get() | MAY_CYCLE);
        h.update_trap();
    }

    /// drop this reference without making the value a possible root: only when the caller drops
    /// another reference to it right after, which does (Nim's ORC avoids such counts altogether)
    #[inline]
    pub fn drop_untrapped(a: Gc<T>) {
        let h = a.header();
        if h.count() > 1 {
            h.rc.set(h.rc.get() - 1);
            std::mem::forget(a);
        }
    }

    /// the same box as a Gc of another type; the caller knows the value is a U
    pub unsafe fn cast<U>(&self) -> Gc<U> {
        let g = self.clone();
        let ptr = g.ptr.cast::<GcBox<U>>();
        std::mem::forget(g);
        Gc { ptr, _p: PhantomData }
    }

    #[cold]
    #[inline(never)]
    unsafe fn dropped(&mut self, rc: u32) {
        if rc == 0 {
            self.free()
        } else {
            possible_root(self.ptr.cast())
        }
    }

    #[inline(always)]
    unsafe fn free(&mut self) {
        let p = self.ptr.as_ptr();
        if (*p).h.bits.get() & (ROOT | WEAK) != 0 {
            leaving(self.ptr.cast(), addr(self));
        }
        let layout = Layout::for_value(&*p);
        ptr::drop_in_place(ptr::addr_of_mut!((*p).value));
        dealloc(p as *mut u8, layout);
    }
}

impl<T: Trace> Gc<T> {
    /// the value, when this is the only reference to it
    #[inline]
    pub fn get_mut(a: &mut Gc<T>) -> Option<&mut T> {
        Gc::note_change(a);
        Gc::get_mut_acyclic(a)
    }

    /// this value may be part of a cycle from now on (it changed)
    #[inline]
    pub fn note_change(a: &Gc<T>) {
        if T::MAY_CYCLE {
            let h = a.header();
            h.bits.set(h.bits.get() | MAY_CYCLE);
            h.update_trap();
        }
    }
}

impl<T: crate::vm::Opaque + Trace> Gc<T> {
    /// as a Gc of the Opaque trait object (what `Rc` does by coercion)
    pub fn into_opaque(self) -> Gc<dyn crate::vm::Opaque> {
        let p = self.ptr.as_ptr() as *mut GcBox<dyn crate::vm::Opaque>;
        std::mem::forget(self);
        Gc { ptr: unsafe { NonNull::new_unchecked(p) }, _p: PhantomData }
    }
}

impl<T> From<Vec<T>> for Gc<[T]> {
    fn from(mut v: Vec<T>) -> Gc<[T]> {
        let n = v.len();
        let (layout, offset) = Layout::new::<Header>().extend(Layout::array::<T>(n).unwrap()).unwrap();
        let layout = layout.pad_to_align();
        unsafe {
            let mem = alloc(layout);
            if mem.is_null() {
                handle_alloc_error(layout);
            }
            ptr::write(
                mem as *mut Header,
                Header { rc: Cell::new(1), bits: Cell::new(0), vt: &NO_VT },
            );
            ptr::copy_nonoverlapping(v.as_ptr(), mem.add(offset) as *mut T, n);
            v.set_len(0);
            let p = ptr::slice_from_raw_parts_mut(mem as *mut T, n) as *mut GcBox<[T]>;
            Gc { ptr: NonNull::new_unchecked(p), _p: PhantomData }
        }
    }
}

impl<T: Clone> From<&[T]> for Gc<[T]> {
    fn from(v: &[T]) -> Gc<[T]> {
        Gc::from(v.to_vec())
    }
}

impl<T: ?Sized> Clone for Gc<T> {
    #[inline]
    fn clone(&self) -> Gc<T> {
        let h = self.header();
        let rc = h.rc.get().wrapping_add(1);
        if rc & COUNT == 0 {
            std::process::abort();
        }
        h.rc.set(rc);
        Gc { ptr: self.ptr, _p: PhantomData }
    }
}

impl<T: ?Sized> Drop for Gc<T> {
    #[inline]
    fn drop(&mut self) {
        let h = self.header();
        let rc = h.rc.get().wrapping_sub(1);
        h.rc.set(rc);
        // one test for both: the count is 0 (rc 0), or TRAP is set (rc >= TRAP)
        if rc.wrapping_sub(1) >= COUNT {
            unsafe { self.dropped(rc & COUNT) }
        }
    }
}

impl<T: Default + Trace> Default for Gc<T> {
    fn default() -> Gc<T> {
        Gc::new(T::default())
    }
}

impl<T: ?Sized> Deref for Gc<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        unsafe { &(*self.ptr.as_ptr()).value }
    }
}

impl<T: ?Sized + std::fmt::Debug> std::fmt::Debug for Gc<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

// ---- the roots ----

/// collect when there are this many roots, at first and at least
const MIN_THRESHOLD: usize = 10_000;

struct Roots {
    roots: Vec<NonNull<Header>>,
    threshold: usize,
}

thread_local! {
    // only ever borrowed for a moment, by code that runs nothing else meanwhile
    static ROOTS: UnsafeCell<Roots> = const { UnsafeCell::new(Roots { roots: Vec::new(), threshold: MIN_THRESHOLD }) };
    static STATS: Cell<Stats> = const { Cell::new(Stats { collections: 0, touched: 0, freed: 0 }) };
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub collections: u64,
    pub touched: u64,
    pub freed: u64,
}

pub fn stats() -> Stats {
    STATS.with(|s| s.get())
}

thread_local! {
    static LOG: Cell<bool> = const { Cell::new(false) };
}

/// print a line for each collection (to stderr)
pub fn set_log(on: bool) {
    LOG.with(|l| l.set(on))
}

#[inline(always)]
fn possible_root(h: NonNull<Header>) {
    let hd = unsafe { h.as_ref() };
    if hd.bits.get() & COLOR == GARBAGE {
        return;
    }
    let _ = ROOTS.try_with(|r| {
        let r = unsafe { &mut *r.get() };
        r.roots.push(h);
        hd.set_root(r.roots.len() as u32);
        hd.set_trap(false);
    });
}

/// a value that is a possible root, or that a WeakMap holds, is about to be freed
#[cold]
#[inline(never)]
fn leaving(h: NonNull<Header>, addr: usize) {
    let hd = unsafe { h.as_ref() };
    if hd.root() != 0 {
        remove_root(h);
    }
    if hd.bits.get() & WEAK != 0 {
        crate::natives::weakmap::died(addr);
    }
}

/// a possible root that is freed leaves the roots
#[inline]
fn remove_root(h: NonNull<Header>) {
    let _ = ROOTS.try_with(|r| {
        let r = unsafe { &mut *r.get() };
        let at = unsafe { h.as_ref() }.root() as usize - 1;
        r.roots.swap_remove(at);
        if let Some(&moved) = r.roots.get(at) {
            unsafe { moved.as_ref() }.set_root(at as u32 + 1);
        }
    });
}

/// collect cycles when enough possible roots have been seen; call it only where no Rust code holds
/// a borrow of a heap value's cells (between tasks)
#[inline]
pub fn collect_if_due() {
    let due = ROOTS.with(|r| {
        let r = unsafe { &*r.get() };
        r.roots.len() >= r.threshold
    });
    if due {
        collect();
    }
}

// ---- the collector ----

#[inline]
fn hd<'a>(h: NonNull<Header>) -> &'a Header {
    unsafe { &*h.as_ptr() }
}
#[inline]
fn color(h: NonNull<Header>) -> u32 {
    hd(h).bits.get() & COLOR
}
#[inline]
fn set_color(h: NonNull<Header>, c: u32) {
    let f = hd(h).bits.get();
    hd(h).bits.set(f & !COLOR | c);
}
#[inline]
fn children(h: NonNull<Header>, out: &mut Vec<NonNull<Header>>) {
    out.clear();
    unsafe { (hd(h).vt.trace)(h, &mut Tracer { out }) }
}

/// find the cycles among the possible roots that nothing outside holds, and free them
pub fn collect() {
    let roots = ROOTS.with(|r| std::mem::take(&mut unsafe { &mut *r.get() }.roots));
    let nroots = roots.len();
    let t0 = if LOG.with(|l| l.get()) { Some(std::time::Instant::now()) } else { None };
    for &r in &roots {
        hd(r).set_root(0);
        hd(r).update_trap();
    }
    let mut stack: Vec<NonNull<Header>> = Vec::new();
    let mut kids: Vec<NonNull<Header>> = Vec::new();
    let mut grayed: Vec<NonNull<Header>> = Vec::new();

    // mark gray: take away the counts that the values reached from the roots hold of each other
    for &r in &roots {
        if color(r) == GRAY || hd(r).bits.get() & MAY_CYCLE == 0 {
            continue;
        }
        set_color(r, GRAY);
        grayed.push(r);
        stack.push(r);
        while let Some(x) = stack.pop() {
            children(x, &mut kids);
            for &c in &kids {
                let h = hd(c);
                h.rc.set(h.rc.get().wrapping_sub(1));
                if color(c) != GRAY {
                    set_color(c, GRAY);
                    grayed.push(c);
                    stack.push(c);
                }
            }
        }
    }

    // scan: what still has a count is held from outside, and so is all it holds
    for &r in &roots {
        stack.push(r);
        while let Some(x) = stack.pop() {
            if color(x) != GRAY {
                continue;
            }
            if hd(x).count() > 0 {
                scan_black(x, &mut kids);
            } else {
                set_color(x, WHITE);
                children(x, &mut kids);
                stack.extend_from_slice(&kids);
            }
        }
    }

    // collect white, giving back the counts mark gray took for what white values hold, and holding
    // each (so none is freed before all cells are empty)
    let mut white: Vec<NonNull<Header>> = Vec::new();
    for &r in &roots {
        stack.push(r);
        while let Some(x) = stack.pop() {
            if color(x) != WHITE {
                continue;
            }
            set_color(x, GARBAGE);
            hd(x).set_trap(false);
            white.push(x);
            let h = hd(x);
            h.rc.set(h.rc.get() + 1);
            children(x, &mut kids);
            for &c in &kids {
                let h = hd(c);
                h.rc.set(h.rc.get() + 1);
                if color(c) == WHITE {
                    stack.push(c);
                }
            }
        }
    }
    drop(roots);

    // the live values looked at that hold nothing that may be a cycle are not looked at again
    // (children first: they were reached after their parents)
    let touched = grayed.len() as u64;
    for &x in grayed.iter().rev() {
        if color(x) == BLACK && unsafe { (hd(x).vt.acyclic)(x) } {
            let h = hd(x);
            h.bits.set(h.bits.get() & !MAY_CYCLE);
            h.set_trap(false);
        }
    }
    drop(grayed);

    // free them: empty the cells (breaking the cycles), let go; the counts free them as usual (one
    // still held by another white value is freed with that one)
    for &w in &white {
        unsafe { (hd(w).vt.clear)(w) };
    }
    let freed = white.len() as u64;
    for &w in &white {
        unsafe { (hd(w).vt.release)(w) };
    }

    STATS.with(|s| {
        let mut st = s.get();
        st.collections += 1;
        st.touched += touched;
        st.freed += freed;
        s.set(st);
    });
    // Nim's ORC: when at least half of what was touched was garbage, collect sooner again, else
    // wait longer
    ROOTS.with(|r| {
        let r = unsafe { &mut *r.get() };
        if let Some(t0) = t0 {
            eprintln!(
                "gc: {} roots, {} touched, {} freed, {:.1} ms, threshold {}",
                nroots,
                touched,
                freed,
                t0.elapsed().as_secs_f64() * 1000.0,
                r.threshold
            );
        }
        // a root that died meanwhile counts as garbage found: its memory waited for this collection
        r.threshold = if freed * 2 >= touched {
            (r.threshold / 3 * 2).max(MIN_THRESHOLD)
        } else {
            r.threshold.saturating_mul(3) / 2
        };
    });
}

fn scan_black(x: NonNull<Header>, kids: &mut Vec<NonNull<Header>>) {
    set_color(x, BLACK);
    let mut stack = vec![x];
    while let Some(y) = stack.pop() {
        children(y, kids);
        for &c in kids.iter() {
            let h = hd(c);
            h.rc.set(h.rc.get() + 1);
            if color(c) != BLACK {
                set_color(c, BLACK);
                stack.push(c);
            }
        }
    }
}

// ---- Trace for the plain kinds ----

macro_rules! acyclic {
    ($($t:ty),*) => { $(impl Trace for $t { const MAY_CYCLE: bool = false; })* };
}
acyclic!(num_bigint::BigInt, u8, String);

impl Trace for Vec<crate::value::Value> {
    fn trace(&self, t: &mut Tracer) {
        t.values(self)
    }
}

/// a new Opaque value
pub fn gc_opaque<T: crate::vm::Opaque + Trace>(v: T) -> Gc<dyn crate::vm::Opaque> {
    Gc::new(v).into_opaque()
}


