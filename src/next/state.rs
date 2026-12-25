//! Values that outlive a render, reached through copyable handles.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::highlight::Highlighter;
use super::image::Gallery;
use super::screen::{Mode, ScreenState};
use super::timer::Timers;
use super::track::{Readers, Watched};
use super::tree::NodeId;
use crate::runtime::UpdateQueue;

thread_local! {
    static STORES: RefCell<HashMap<u64, Weak<Store>>> = RefCell::default();
}
static NEXT_STORE: AtomicU64 = AtomicU64::new(1);

/// What handles reach without borrowing the tree.
pub(super) struct Store {
    pub(super) id: u64,
    slots: RefCell<Vec<Slot>>,
    free: RefCell<Vec<u32>>,
    dirty: RefCell<Vec<NodeId>>,
    /// A feed, a list request or the screen changed: layout has work even
    /// though no component does.
    stale: Cell<bool>,
    pub(super) readers: Readers,
    pub(super) screen: ScreenState,
    pub(super) timers: Timers,
    pub(super) queue: Arc<UpdateQueue>,
    pub(super) gallery: RefCell<Gallery>,
    pub(super) highlighter: RefCell<Highlighter>,
}

struct Slot {
    generation: u32,
    value: Option<Rc<dyn Any>>,
}

impl Store {
    pub(super) fn new(mode: Mode, size: (u16, u16)) -> Rc<Self> {
        let id = NEXT_STORE.fetch_add(1, Ordering::Relaxed);
        let queue: Arc<UpdateQueue> = Arc::default();
        let store = Rc::new(Self {
            id,
            slots: RefCell::default(),
            free: RefCell::default(),
            dirty: RefCell::default(),
            stale: Cell::new(true),
            readers: Readers::default(),
            screen: ScreenState::new(mode, size),
            timers: Timers::default(),
            gallery: RefCell::new(Gallery::new(id, queue.clone())),
            highlighter: RefCell::new(Highlighter::new(id, queue.clone())),
            queue,
        });
        STORES.with(|stores| stores.borrow_mut().insert(store.id, Rc::downgrade(&store)));
        store
    }

    /// Has everyone who read `watched` while rendering render again.
    pub(super) fn changed(&self, watched: Watched) {
        self.dirty.borrow_mut().extend(self.readers.take(watched));
    }

    pub(super) fn mark_stale(&self) {
        self.stale.set(true);
    }

    /// The size or the mode changed: that alone asks for a layout.
    pub(super) fn screen_changed(&self) {
        self.mark_stale();
        self.changed(Watched::Screen);
    }

    pub(super) fn take_dirty(&self) -> Vec<NodeId> {
        std::mem::take(&mut self.dirty.borrow_mut())
    }

    pub(super) fn take_stale(&self) -> bool {
        self.stale.take()
    }

    pub(super) fn has_dirty(&self) -> bool {
        !self.dirty.borrow().is_empty()
    }

    pub(super) fn has_work(&self) -> bool {
        self.stale.get() || self.has_dirty()
    }

    pub(super) fn allocate<T: 'static>(self: &Rc<Self>, value: T) -> Lease<T> {
        let value: Rc<dyn Any> = Rc::new(RefCell::new(value));
        let mut slots = self.slots.borrow_mut();
        let slot = self.free.borrow_mut().pop().unwrap_or_else(|| {
            slots.push(Slot {
                generation: 0,
                value: None,
            });
            slots.len() as u32 - 1
        });
        let entry = &mut slots[slot as usize];
        entry.value = Some(value);
        Lease {
            store: self.clone(),
            handle: Handle {
                store: self.id,
                slot,
                generation: entry.generation,
                kind: PhantomData,
            },
        }
    }

    fn release(&self, slot: u32) {
        let value = {
            let entry = &mut self.slots.borrow_mut()[slot as usize];
            entry.generation = entry.generation.wrapping_add(1);
            entry.value.take()
        };
        self.free.borrow_mut().push(slot);
        self.readers.take(Watched::Slot(slot));
        // The value's own Drop may use other handles.
        drop(value);
    }
}

/// The live store with this id on this thread.
pub(super) fn find(id: u64) -> Option<Rc<Store>> {
    STORES.with(|stores| stores.borrow().get(&id).and_then(Weak::upgrade))
}

impl Drop for Store {
    fn drop(&mut self) {
        // Absent while the thread shuts down.
        let _ = STORES.try_with(|stores| stores.borrow_mut().remove(&self.id));
    }
}

/// Keeps a slot alive; the owning hook holds it.
pub(super) struct Lease<T> {
    store: Rc<Store>,
    pub(super) handle: Handle<T>,
}

impl<T> Drop for Lease<T> {
    fn drop(&mut self) {
        self.store.release(self.handle.slot);
    }
}

/// Names a slot. Usable on the UI thread while its component is mounted.
pub(super) struct Handle<T> {
    store: u64,
    slot: u32,
    generation: u32,
    kind: PhantomData<fn() -> T>,
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Handle<T> {}

impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.store, self.slot, self.generation) == (other.store, other.slot, other.generation)
    }
}

impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}.{}", self.store, self.slot, self.generation)
    }
}

pub(super) struct Resolved<T> {
    pub(super) store: Rc<Store>,
    slot: u32,
    pub(super) value: Rc<RefCell<T>>,
}

impl<T> Resolved<T> {
    /// Notes that the value is read: a render that does so runs again when
    /// the value changes.
    pub(super) fn read(self) -> Self {
        self.store.readers.read(Watched::Slot(self.slot));
        self
    }

    /// Tells the readers that the value changed.
    pub(super) fn changed(&self) {
        self.store.changed(Watched::Slot(self.slot));
    }
}

impl<T: 'static> Handle<T> {
    pub(super) fn resolve(self) -> Option<Resolved<T>> {
        let store = find(self.store)?;
        let value = {
            let slots = store.slots.borrow();
            let slot = slots.get(self.slot as usize)?;
            if slot.generation != self.generation {
                return None;
            }
            slot.value.clone()?
        };
        let value = value.downcast().expect("slot type");
        Some(Resolved {
            store,
            slot: self.slot,
            value,
        })
    }

    pub(super) fn expect(self) -> Resolved<T> {
        self.resolve()
            .expect("handle read off the UI thread or after its component unmounted")
    }
}

/// A value owned by a component. Writing it renders every component that read
/// it while rendering, wherever the handle was passed.
///
/// The handle is `Copy` and `Send`, so a background thread can carry it into
/// [`crate::AppHandle::update`]; reads and writes happen on the UI thread.
/// Writes after the component unmounts are ignored, reads panic.
pub struct State<T>(pub(super) Handle<T>);

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for State<T> {}

impl<T> PartialEq for State<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T: 'static> State<T> {
    /// Reads the value in place.
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.0.expect().read().value.borrow())
    }

    /// Copies the value out.
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    /// Replaces the value.
    pub fn set(self, value: T) {
        self.update(|current| *current = value);
    }

    /// Changes the value in place.
    pub fn update(self, f: impl FnOnce(&mut T)) {
        if let Some(slot) = self.0.resolve() {
            f(&mut slot.value.borrow_mut());
            slot.changed();
        }
    }
}

impl<T: 'static> State<T> {
    /// Changes the value in place, unless `f` returns that it did not.
    pub(super) fn change(self, f: impl FnOnce(&mut T) -> bool) -> bool {
        self.0.resolve().is_some_and(|slot| {
            let changed = f(&mut slot.value.borrow_mut());
            if changed {
                slot.changed();
            }
            changed
        })
    }
}

impl State<u64> {
    /// Counts on. Returns whether the counter is still there.
    pub(super) fn add(self, more: u64) -> bool {
        self.update(|count| *count += more);
        self.0.resolve().is_some()
    }
}
