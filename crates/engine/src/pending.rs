//! Own fallible setup resources until their final owner is ready.
use gpu::{Buffer, Gpu, Heap, Result};

use std::ops::{Deref, DerefMut};

pub(crate) struct Pending<T, F: FnOnce(T)>(Option<(T, F)>);

impl<T, F: FnOnce(T)> Pending<T, F> {
    pub(crate) fn new(value: T, free: F) -> Self {
        Self(Some((value, free)))
    }
    pub(crate) fn commit(mut self) -> T {
        self.0.take().unwrap().0
    }
}
impl<T, F: FnOnce(T)> Deref for Pending<T, F> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0.as_ref().unwrap().0
    }
}
impl<T, F: FnOnce(T)> DerefMut for Pending<T, F> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0.as_mut().unwrap().0
    }
}
impl<T, F: FnOnce(T)> Drop for Pending<T, F> {
    fn drop(&mut self) {
        if let Some((value, free)) = self.0.take() {
            free(value);
        }
    }
}

pub(crate) fn buffer(
    g: &Gpu,
    heap: Heap,
    bytes: u64,
) -> Result<Pending<Buffer, impl FnOnce(Buffer) + '_>> {
    Ok(Pending::new(g.buffer(heap, bytes)?, |b| g.free(b)))
}
