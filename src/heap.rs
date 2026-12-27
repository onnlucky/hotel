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

use std::alloc::{handle_alloc_error, Layout};
#[cfg(not(target_arch = "wasm32"))]
use std::alloc::GlobalAlloc;
use std::any::TypeId;
use std::cell::{Cell, UnsafeCell};
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::ptr::{self, NonNull};

#[cfg(not(target_arch = "wasm32"))]
use crate::pool::Pool;
use crate::natives::weakmap::Dead;
use crate::vm::Opaque;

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
    /// how many bytes are behind the value in its box: as many as Gc::with_bytes put there, always
    fn bytes(&self) -> usize {
        0
    }
}

pub struct Tracer<'a> {
    out: &'a mut Vec<NonNull<Header>>,
}

impl<'a> Tracer<'a> {
    #[inline]
    pub fn gc<T>(&mut self, g: &Gc<T>) {
        self.header(g.header_ptr())
    }
    #[inline]
    fn header(&mut self, h: NonNull<Header>) {
        if unsafe { h.as_ref() }.may_cycle() {
            self.out.push(h);
        }
    }
    #[inline]
    pub fn opt<T>(&mut self, g: &Option<Gc<T>>) {
        if let Some(g) = g {
            self.gc(g);
        }
    }
    #[inline]
    pub fn value(&mut self, v: &crate::value::Value) {
        if let Some(h) = v.header_ptr() {
            self.header(h)
        }
    }
    pub fn values<'v>(&mut self, vs: impl IntoIterator<Item = &'v crate::value::Value>) {
        for v in vs {
            self.value(v);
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
/// natives/weakmap.rs). What is done with it does not depend on the type of the value (that is in
/// vt), so a Value counts with the same few instructions whatever it holds
#[repr(C)]
pub struct Header {
    /// the count, and in bit 31 TRAP: a decrement must look at it (it may be part of a cycle, and
    /// is not a possible root yet); so a drop tests one thing, as an Rc's
    rc: Cell<u32>,
    bits: Cell<u32>,
    vt: Cell<&'static VTable>, // changes only from the VT of a type to its OPAQUE_VT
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
    pub fn may_cycle(&self) -> bool {
        self.bits.get() & MAY_CYCLE != 0
    }
    /// one more reference (what makes it must drop it, or forget this)
    #[inline]
    pub fn retain(&self) {
        debug_assert!(self.count() > 0, "a reference to a dead value");
        let rc = self.rc.get().wrapping_add(1);
        if rc & COUNT == 0 {
            std::process::abort();
        }
        self.rc.set(rc);
    }
    /// see Gc::set_weak
    #[inline]
    pub fn set_weak(&self, on: bool) {
        let b = self.bits.get();
        self.bits.set(if on { b | WEAK } else { b & !WEAK });
    }
    /// this value may be part of a cycle from now on, also when its type cannot: it became the key of
    /// a WeakMap, and holds its value there
    pub fn may_cycle_now(&self) {
        self.bits.set(self.bits.get() | MAY_CYCLE);
        self.update_trap();
    }
    /// the address of a value: that of its box
    #[inline]
    pub fn addr(&self) -> usize {
        self as *const Header as usize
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
    /// drop the value and its box
    free: unsafe fn(NonNull<Header>),
    acyclic: unsafe fn(NonNull<Header>) -> bool,
    /// in an OPAQUE_VT: the value as the trait object, and its type
    opaque: unsafe fn(NonNull<Header>) -> *const dyn Opaque,
    type_id: Option<TypeId>,
}

trait HasVTable {
    const VT: &'static VTable;
}
impl<T: Trace> HasVTable for T {
    const VT: &'static VTable = &VTable {
        trace: trace_of::<T>,
        clear: clear_of::<T>,
        free: free_of::<T>,
        acyclic: acyclic_of::<T>,
        opaque: not_opaque,
        type_id: None,
    };
}

trait HasOpaqueVTable {
    const OPAQUE_VT: &'static VTable;
}
impl<T: Opaque + Trace> HasOpaqueVTable for T {
    const OPAQUE_VT: &'static VTable =
        &VTable { opaque: opaque_of::<T>, type_id: Some(TypeId::of::<T>()), ..*<T as HasVTable>::VT };
}

unsafe fn trace_of<T: Trace>(h: NonNull<Header>, t: &mut Tracer) {
    let b = h.cast::<GcBox<T>>().as_ptr();
    (*b).value.trace(t);
    if (*b).h.bits.get() & WEAK != 0 {
        // as the key of a WeakMap it holds the value there
        crate::natives::weakmap::trace_owned((*b).h.addr(), t);
    }
}
unsafe fn clear_of<T: Trace>(h: NonNull<Header>) {
    let b = h.cast::<GcBox<T>>().as_ptr();
    (*b).value.clear_cells();
    if (*b).h.bits.get() & WEAK != 0 {
        crate::natives::weakmap::clear_owned((*b).h.addr());
    }
}
unsafe fn acyclic_of<T: Trace>(h: NonNull<Header>) -> bool {
    let b = h.cast::<GcBox<T>>().as_ptr();
    (*b).h.bits.get() & WEAK == 0 && (*b).value.acyclic()
}
unsafe fn free_of<T: Trace>(h: NonNull<Header>) {
    if h.as_ref().bits.get() & (ROOT | WEAK) != 0 {
        leaving(h);
    }
    let b = h.cast::<GcBox<T>>().as_ptr();
    let layout = layout_of::<T>((*b).value.bytes());
    ptr::drop_in_place(ptr::addr_of_mut!((*b).value));
    box_free(b.cast(), layout);
}
unsafe fn opaque_of<T: Opaque>(h: NonNull<Header>) -> *const dyn Opaque {
    ptr::addr_of!((*h.cast::<GcBox<T>>().as_ptr()).value)
}
unsafe fn not_opaque(_: NonNull<Header>) -> *const dyn Opaque {
    unreachable!("not an Opaque value")
}

/// a reference to h was dropped, and that needs a look: free it, or it is a possible root
#[inline]
unsafe fn dropped(h: NonNull<Header>, rc: u32) {
    if rc & COUNT == 0 {
        free(h)
    } else {
        possible_root(h)
    }
}

/// so many frees are in each other before the rest waits for the outermost one
const NESTED: u32 = 100;

/// a value that waits to be freed, and the entries it was unlinked from
type Waiting = (NonNull<Header>, Option<Box<Dead>>);

struct Freeing {
    nested: Cell<u32>,
    /// Dead values, each with the entries it had in WeakMaps. Nothing leads to one: its count is 0, so no
    /// value holds it, and before it is put here it is taken out of all WeakMaps, the only ones to hold
    /// without counting. Other values are still being freed, and code that runs then (dropping a WeakMap)
    /// could count it again, and so free it twice. What the entries held is dropped with the value, not
    /// before it waits: that would need the stack again.
    /// It can still be a possible root; no collection runs before the list is empty again
    waiting: UnsafeCell<ManuallyDrop<Vec<Waiting>>>, // see ROOTS
}
thread_local! {
    static FREEING: Freeing = const { Freeing { nested: Cell::new(0), waiting: UnsafeCell::new(ManuallyDrop::new(Vec::new())) } };
}

/// free a value, and what only it held, and so on: a long chain (a list in a list in a list ...) would
/// need as much of the host's stack, so from some depth on values wait until the outermost is freed.
/// All are freed when that returns
#[inline]
unsafe fn free(h: NonNull<Header>) {
    let nested = FREEING.with(|f| f.nested.get());
    if nested >= NESTED {
        return wait(h);
    }
    FREEING.with(|f| f.nested.set(nested + 1));
    (h.as_ref().vt.get().free)(h);
    if nested == 0 {
        free_waiting();
    }
    FREEING.with(|f| f.nested.set(nested));
}

#[cold]
#[inline(never)]
unsafe fn wait(h: NonNull<Header>) {
    let hd = h.as_ref();
    let weak = hd.bits.get() & WEAK != 0;
    let dead = weak.then(|| Box::new(crate::natives::weakmap::died(hd.addr())));
    hd.set_weak(false);
    FREEING.with(|f| (*f.waiting.get()).push((h, dead)));
}

unsafe fn free_waiting() {
    while let Some((h, dead)) = FREEING.with(|f| (*f.waiting.get()).pop()) {
        drop(dead);
        (h.as_ref().vt.get().free)(h);
    }
}

/// drop a reference to h. Not inlined, so dropping a Value is a test (is it counted) and a call, one
/// for all its kinds; inlined it is a jump by kind to copies of this
#[inline(never)]
unsafe fn release(h: NonNull<Header>) {
    let hd = h.as_ref();
    let rc = hd.rc.get().wrapping_sub(1);
    hd.rc.set(rc);
    // one test for both: the count is 0 (rc 0), or TRAP is set (rc >= TRAP)
    if rc.wrapping_sub(1) >= COUNT {
        dropped(h, rc)
    }
}

#[repr(C)]
struct GcBox<T> {
    h: Header,
    value: T,
}

/// the box of a T with so many bytes behind it
#[inline]
fn layout_of<T>(bytes: usize) -> Layout {
    let b = Layout::new::<GcBox<T>>();
    let size = b.size().checked_add(bytes).filter(|n| *n <= isize::MAX as usize - 16);
    // not larger than isize::MAX, and aligned as a GcBox
    unsafe { Layout::from_size_align_unchecked(size.expect("value too large"), b.align()) }
}

// the memory of the boxes: from a pool. In wasm all memory is
#[cfg(target_arch = "wasm32")]
use std::alloc::{alloc as box_alloc, dealloc as box_free};
#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    // a Gc never leaves its thread. Nothing to drop, so it works until the thread ends
    static POOL: Pool = const { Pool::new() };
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
unsafe fn box_alloc(layout: Layout) -> *mut u8 {
    POOL.with(|p| p.alloc(layout))
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
unsafe fn box_free(b: *mut u8, layout: Layout) {
    POOL.with(|p| p.dealloc(b, layout))
}

fn header_for<T: Trace>() -> Header {
    Header {
        rc: Cell::new(if T::MAY_CYCLE { TRAP | 1 } else { 1 }),
        bits: Cell::new(if T::MAY_CYCLE { MAY_CYCLE } else { 0 }),
        vt: Cell::new(T::VT),
    }
}

// ---- Gc ----

pub struct Gc<T> {
    ptr: NonNull<GcBox<T>>,
    _p: PhantomData<GcBox<T>>,
}

#[inline]
pub fn gc<T: Trace>(v: T) -> Gc<T> {
    Gc::new(v)
}

#[inline]
pub fn same<T>(a: &Gc<T>, b: &Gc<T>) -> bool {
    Gc::ptr_eq(a, b)
}

#[inline]
pub fn addr<T>(a: &Gc<T>) -> usize {
    a.header().addr()
}

impl<T: Trace> Gc<T> {
    #[inline]
    pub fn new(v: T) -> Gc<T> {
        debug_assert!(v.bytes() == 0);
        unsafe { Gc::alloc(v, 0) }
    }
    /// a value with bytes behind it, in one box; v.bytes() must give how many
    pub fn with_bytes(v: T, bytes: &[u8]) -> Gc<T> {
        assert!(v.bytes() == bytes.len());
        unsafe {
            let g = Gc::alloc(v, bytes.len());
            ptr::copy_nonoverlapping(bytes.as_ptr(), g.behind(), bytes.len());
            g
        }
    }
    /// the bytes put behind the value
    #[inline]
    pub fn bytes(a: &Gc<T>) -> &[u8] {
        unsafe { std::slice::from_raw_parts(a.behind(), (**a).bytes()) }
    }
    #[inline]
    unsafe fn behind(&self) -> *mut u8 {
        self.ptr.as_ptr().add(1).cast()
    }
    /// n must be v.bytes()
    #[inline]
    unsafe fn alloc(v: T, n: usize) -> Gc<T> {
        let layout = layout_of::<T>(n);
        let Some(ptr) = NonNull::new(box_alloc(layout).cast::<GcBox<T>>()) else { handle_alloc_error(layout) };
        ptr.write(GcBox { h: header_for::<T>(), value: v });
        Gc { ptr, _p: PhantomData }
    }
}

impl<T> Gc<T> {
    /// raw pointer to the header, keeping the full GcBox provenance for the collector
    #[inline(always)]
    pub fn header_ptr(&self) -> NonNull<Header> {
        self.ptr.cast()
    }

    /// raw pointer to the value in the box, without creating a reference
    #[inline(always)]
    pub fn data_ptr(&self) -> *const T {
        unsafe { ptr::addr_of!((*self.ptr.as_ptr()).value) }
    }

    #[inline]
    pub fn header(&self) -> &Header {
        // the header is at the start of the box
        unsafe { self.header_ptr().as_ref() }
    }

    #[inline]
    pub fn ptr_eq(a: &Gc<T>, b: &Gc<T>) -> bool {
        a.ptr == b.ptr
    }

    #[inline]
    pub fn strong_count(a: &Gc<T>) -> usize {
        a.header().count() as usize
    }

    /// can this value be part of a cycle (see `Trace::acyclic`)
    #[inline]
    pub fn may_cycle(a: &Gc<T>) -> bool {
        a.header().may_cycle()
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

    /// the same box as a Gc of another type
    ///
    /// # Safety
    /// the value in the box must be a U
    pub unsafe fn cast<U>(&self) -> Gc<U> {
        let g = self.clone();
        let ptr = g.ptr.cast::<GcBox<U>>();
        std::mem::forget(g);
        Gc { ptr, _p: PhantomData }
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

impl<T: Opaque + Trace> Gc<T> {
    /// as an Opaque of any type (what `Rc` does by coercion)
    pub fn into_opaque(self) -> AnyOpaque {
        self.header().vt.set(T::OPAQUE_VT);
        let ptr = self.ptr.cast();
        std::mem::forget(self);
        AnyOpaque(Gc { ptr, _p: PhantomData })
    }
}

/// a Gc of an Opaque value of any type: one pointer, where a `Gc<dyn Opaque>` would be two (and a
/// Value of three words instead of two); the header has the vtable. Made by into_opaque only
#[derive(Clone)]
pub struct AnyOpaque(Gc<Hidden>);
struct Hidden;

impl AnyOpaque {
    #[inline(always)]
    pub fn header_ptr(&self) -> NonNull<Header> {
        self.0.header_ptr()
    }
    #[inline]
    pub fn header(&self) -> &Header {
        self.0.header()
    }
    #[inline]
    pub fn is<T: Opaque>(&self) -> bool {
        self.header().vt.get().type_id == Some(TypeId::of::<T>())
    }
    #[inline]
    pub fn downcast_ref<T: Opaque>(&self) -> Option<&T> {
        // it is the box of a T
        self.is::<T>().then(|| unsafe { &(*self.0.ptr.cast::<GcBox<T>>().as_ptr()).value })
    }
    pub fn downcast<T: Opaque>(&self) -> Option<Gc<T>> {
        self.is::<T>().then(|| unsafe { self.0.cast::<T>() })
    }
}

impl Deref for AnyOpaque {
    type Target = dyn Opaque;
    #[inline]
    fn deref(&self) -> &dyn Opaque {
        unsafe { &*(self.header().vt.get().opaque)(self.0.ptr.cast()) }
    }
}

impl<T> Clone for Gc<T> {
    #[inline]
    fn clone(&self) -> Gc<T> {
        self.header().retain();
        Gc { ptr: self.ptr, _p: PhantomData }
    }
}

impl<T> Drop for Gc<T> {
    #[inline]
    fn drop(&mut self) {
        unsafe { release(self.ptr.cast()) }
    }
}

impl<T: Default + Trace> Default for Gc<T> {
    fn default() -> Gc<T> {
        Gc::new(T::default())
    }
}

impl<T> Deref for Gc<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        unsafe { &(*self.ptr.as_ptr()).value }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Gc<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

// ---- the roots ----

/// collect when there are this many roots, at first and at least, and at most
const MIN_THRESHOLD: usize = 10_000;
const MAX_THRESHOLD: usize = 1_000_000;

struct Roots {
    // never dropped, so values can be until the thread is gone (and no test for that each time)
    roots: ManuallyDrop<Vec<NonNull<Header>>>,
    threshold: usize,
}

thread_local! {
    // only ever borrowed for a moment, by code that runs nothing else meanwhile
    static ROOTS: UnsafeCell<Roots> = const { UnsafeCell::new(Roots { roots: ManuallyDrop::new(Vec::new()), threshold: MIN_THRESHOLD }) };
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
    ROOTS.with(|r| {
        let r = unsafe { &mut *r.get() };
        r.roots.push(h);
        hd.set_root(r.roots.len() as u32);
        hd.set_trap(false);
    });
}

/// a value that is a possible root, or that a WeakMap holds, is about to be freed
#[cold]
#[inline(never)]
fn leaving(h: NonNull<Header>) {
    let hd = unsafe { h.as_ref() };
    if hd.root() != 0 {
        remove_root(h);
    }
    if hd.bits.get() & WEAK != 0 {
        drop(crate::natives::weakmap::died(hd.addr()));
    }
}

/// a possible root that is freed leaves the roots
#[inline]
fn remove_root(h: NonNull<Header>) {
    ROOTS.with(|r| {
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
    unsafe { (hd(h).vt.get().trace)(h, &mut Tracer { out }) }
}

/// find the cycles among the possible roots that nothing outside holds, and free them
pub fn collect() {
    let roots = ROOTS.with(|r| std::mem::take(&mut *unsafe { &mut *r.get() }.roots));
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
    let mut black_stack: Vec<NonNull<Header>> = Vec::new();
    for &r in &roots {
        stack.push(r);
        while let Some(x) = stack.pop() {
            if color(x) != GRAY {
                continue;
            }
            if hd(x).count() > 0 {
                scan_black(x, &mut black_stack, &mut kids);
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
        if color(x) == BLACK && unsafe { (hd(x).vt.get().acyclic)(x) } {
            let h = hd(x);
            h.bits.set(h.bits.get() & !MAY_CYCLE);
            h.set_trap(false);
        }
    }
    drop(grayed);

    // free them: empty the cells (breaking the cycles), let go; the counts free them as usual (one
    // still held by another white value is freed with that one)
    for &w in &white {
        unsafe { (hd(w).vt.get().clear)(w) };
    }
    let freed = white.len() as u64;
    for &w in &white {
        unsafe { release(w) };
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
            (r.threshold.saturating_mul(3) / 2).min(MAX_THRESHOLD)
        };
    });
}

fn scan_black(x: NonNull<Header>, stack: &mut Vec<NonNull<Header>>, kids: &mut Vec<NonNull<Header>>) {
    set_color(x, BLACK);
    stack.clear();
    stack.push(x);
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
acyclic!(num_bigint::BigInt, String);

impl Trace for Vec<crate::value::Value> {
    fn trace(&self, t: &mut Tracer) {
        t.values(self)
    }
}

/// a new Opaque value
pub fn gc_opaque<T: Opaque + Trace>(v: T) -> AnyOpaque {
    Gc::new(v).into_opaque()
}

#[cfg(test)]
mod tests {
    use crate::collections::List;
    use crate::heap::{gc, Gc};
    use crate::value::Value;

    #[test]
    fn a_long_chain_is_freed_at_once() {
        let end = gc(List::new(vec![]));
        let mut chain = Value::List(end.clone());
        for _ in 0..1_000_000 {
            chain = Value::list(vec![chain]);
        }
        assert_eq!(Gc::strong_count(&end), 2);
        drop(chain);
        assert_eq!(Gc::strong_count(&end), 1);
    }

    #[test]
    fn threshold_stays_bounded() {
        use crate::collections::MList;
        let live = gc(MList::new(vec![]));
        for _ in 0..40 {
            let extra = live.clone();
            drop(extra); // enters ROOTS as a live mutable object (freed == 0 < touched)
            super::collect();
        }
        let threshold = super::ROOTS.with(|r| unsafe { &*r.get() }.threshold);
        assert!(threshold <= super::MAX_THRESHOLD, "threshold {} exceeded MAX_THRESHOLD", threshold);
    }
}
