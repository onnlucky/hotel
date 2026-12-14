// The hotel heap.
//
// For now every heap value is reference counted (`Gc<T>` is an `Rc<T>`). Hotel creates cycles
// often (a recursive function holds the env that holds it), so a cycle collector will follow; to
// keep that local, heap values are only ever made and shared through `Gc`, and each heap type
// will implement `Trace` to name the values it holds. Nothing here may assume `Gc` is an `Rc`.

pub type Gc<T> = std::rc::Rc<T>;
pub type WeakGc<T> = std::rc::Weak<T>;

#[inline]
pub fn gc<T>(v: T) -> Gc<T> {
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
