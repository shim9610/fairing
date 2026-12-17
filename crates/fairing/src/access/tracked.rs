//! Recheck mutable registration names after every widget policy observation.
//! Only sealed keys can enter the stack. It never holds an application callback.
use super::{Gate, PermissionValue};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

trait ReadKey {
    fn read(&self) -> Gate;
}
impl<P: PermissionValue> ReadKey for Cell<P> {
    fn read(&self) -> Gate {
        self.get().grant()
    }
}

type Entry = (Rc<dyn ReadKey>, Gate);
thread_local! {
    static KEYS: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
}

#[must_use]
pub(super) struct Watch(std::marker::PhantomData<Rc<()>>);

pub(super) fn watch<P: PermissionValue>(
    source: Option<&Rc<Cell<P>>>,
    expected: &Gate,
) -> Option<Watch> {
    let source = source?;
    KEYS.with_borrow_mut(|keys| keys.push((source.clone(), expected.clone())));
    Some(Watch(std::marker::PhantomData))
}

impl Drop for Watch {
    fn drop(&mut self) {
        KEYS.with_borrow_mut(Vec::pop);
    }
}

pub(crate) fn current() -> bool {
    KEYS.with_borrow(|keys| {
        keys.iter()
            .all(|(source, expected)| source.read() == *expected)
    })
}
