// Free blocks, kept by size, in front of the standard allocator.
//
// A running script takes and frees small blocks all the time (calls, envs, strings), nearly always of
// a size it just freed: a list per size gives such a block back in a few instructions, where an
// allocator for everything has more to find out (dlmalloc, that of wasm, looks for the best fit and
// joins neighbours). Each list keeps at most KEEP bytes and gives what is more back, so after a peak
// the memory can be used for other sizes again. Values are freed as immediately as without it: this
// only holds blocks with nothing in them.
//
// In wasm this is the allocator of everything (wasm/src/lib.rs); in tl, which has threads, only of the
// boxes of the heap, a pool per thread (heap.rs).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;

const STEP: usize = 8; // sizes are rounded up to this
const CLASSES: usize = 33; // up to 256 bytes
const KEEP: usize = 64 * 1024;

struct Free {
    next: *mut Free,
}
struct List {
    first: *mut Free,
    room: usize, // how many more blocks it takes
}

pub struct Pool {
    lists: UnsafeCell<[List; CLASSES]>,
}

// for the one of wasm32-unknown-unknown, which without atomics has one thread
#[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
unsafe impl Sync for Pool {}

impl Default for Pool {
    fn default() -> Pool {
        Pool::new()
    }
}

impl Pool {
    pub const fn new() -> Pool {
        let mut lists = [const { List { first: null_mut(), room: 0 } }; CLASSES];
        let mut c = 1;
        while c < CLASSES {
            lists[c].room = KEEP / (c * STEP);
            c += 1;
        }
        Pool { lists: UnsafeCell::new(lists) }
    }
    /// the list for blocks of this size; None: the allocator's
    #[inline(always)]
    fn class(layout: &Layout) -> Option<usize> {
        // a size is never 0 here (GlobalAlloc)
        #[expect(clippy::manual_div_ceil, reason = "div_ceil has a branch more, which costs all scripts 1%")]
        let class = (layout.size() + STEP - 1) / STEP;
        (layout.size() <= (CLASSES - 1) * STEP && layout.align() <= STEP).then_some(class)
    }
    #[inline(always)]
    fn block(class: usize) -> Layout {
        unsafe { Layout::from_size_align_unchecked(class * STEP, STEP) }
    }
}

unsafe impl GlobalAlloc for Pool {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(c) = Pool::class(&layout) else { return System.alloc(layout) };
        let list = &mut (*self.lists.get())[c];
        let b = list.first;
        if b.is_null() {
            return System.alloc(Pool::block(c));
        }
        list.first = (*b).next;
        list.room += 1;
        b.cast()
    }
    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let Some(c) = Pool::class(&layout) else { return System.dealloc(ptr, layout) };
        let list = &mut (*self.lists.get())[c];
        if list.room == 0 {
            return System.dealloc(ptr, Pool::block(c));
        }
        list.room -= 1;
        let b = ptr.cast::<Free>();
        (*b).next = list.first;
        list.first = b;
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, layout.align());
        match (Pool::class(&layout), Pool::class(&new)) {
            (None, None) => System.realloc(ptr, layout, size),
            (Some(a), Some(b)) if a == b => ptr,
            _ => {
                let to = self.alloc(new);
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(ptr, to, layout.size().min(size));
                    self.dealloc(ptr, layout);
                }
                to
            }
        }
    }
}
