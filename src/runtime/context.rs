use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::{Rc, Weak};

use super::{Dirty, Scope, component};
use crate::Element;

#[derive(Clone, Default)]
pub(super) struct Contexts(Option<Rc<Link>>);

struct Link {
    kind: TypeId,
    provider: Rc<Provider>,
    parent: Contexts,
}

impl Contexts {
    pub(super) fn push(&mut self, kind: TypeId, provider: Rc<Provider>) {
        self.0 = Some(Rc::new(Link {
            kind,
            provider,
            parent: self.clone(),
        }));
    }

    pub(super) fn find(&self, kind: TypeId) -> Option<Rc<Provider>> {
        self.links()
            .find(|link| link.kind == kind)
            .map(|link| link.provider.clone())
    }

    /// The links from the nearest provider to the root.
    fn links(&self) -> impl Iterator<Item = &Link> {
        std::iter::successors(self.0.as_deref(), |link| link.parent.0.as_deref())
    }
}

/// A context value whose type is erased, compared without knowing it.
pub(super) trait ContextValue: Any {
    fn same(&self, other: &dyn ContextValue) -> bool;
    fn as_any(&self) -> &dyn Any;
}

impl<T: PartialEq + 'static> ContextValue for T {
    fn same(&self, other: &dyn ContextValue) -> bool {
        other.as_any().downcast_ref::<T>() == Some(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub(super) type Shared = Rc<dyn ContextValue>;

pub(super) struct Provider {
    // Replaced on change, not mutated, so a snapshot can share the value.
    value: RefCell<Shared>,
    readers: RefCell<Vec<Weak<Dirty>>>,
}

impl Provider {
    pub(super) fn new<T: PartialEq + 'static>(value: T) -> Rc<Self> {
        Self::shared(Rc::new(value))
    }

    pub(super) fn shared(value: Shared) -> Rc<Self> {
        Rc::new(Self {
            value: RefCell::new(value),
            readers: RefCell::new(Vec::new()),
        })
    }

    pub(super) fn current(&self) -> Shared {
        self.value.borrow().clone()
    }

    pub(super) fn read<T: Clone + 'static>(&self) -> T {
        self.value
            .borrow()
            .as_any()
            .downcast_ref::<T>()
            .expect("context hook type")
            .clone()
    }

    pub(super) fn add_reader(&self, dirty: &Rc<Dirty>) {
        let mut readers = self.readers.borrow_mut();
        // Prune before the list grows, so mounts under an unchanging provider
        // keep it bounded by the mounted readers.
        if readers.len() == readers.capacity() {
            readers.retain(|reader| reader.upgrade().is_some_and(|dirty| dirty.mounted.get()));
        }
        readers.push(Rc::downgrade(dirty));
    }

    pub(super) fn update<T: PartialEq + 'static>(&self, value: T) {
        if !self.value.borrow().same(&value) {
            self.replace(Rc::new(value));
        }
    }

    pub(super) fn update_shared(&self, value: &Shared) {
        let current = self.current();
        if !Rc::ptr_eq(&current, value) && !current.same(value.as_ref()) {
            self.replace(value.clone());
        }
    }

    fn replace(&self, value: Shared) {
        let previous = std::mem::replace(&mut *self.value.borrow_mut(), value);
        self.readers.borrow_mut().retain(|reader| {
            let Some(dirty) = reader.upgrade().filter(|dirty| dirty.mounted.get()) else {
                return false;
            };
            dirty.mark();
            true
        });
        drop(previous);
    }
}

/// The context values a component's children see at one point of its render,
/// from [`Scope::contexts`]. Use [`Self::provide`] to hand them to another tree,
/// such as the root of [`crate::render_to_string`] or [`crate::render_to_rows`].
///
/// The snapshot keeps the values of the moment it was taken: a later change
/// of a provider does not reach it, and trees under [`Self::provide`] do not
/// subscribe to the providers it was taken from. Snapshots are equal when they
/// hold the same context types with equal values, so one can sit in props.
#[derive(Clone)]
pub struct ContextSnapshot(Rc<[(TypeId, Shared)]>);

impl ContextSnapshot {
    /// Captures `own`, nearest first, ahead of the providers of `ancestors`,
    /// keeping the nearest value of each type.
    pub(super) fn capture(
        own: impl Iterator<Item = (TypeId, Shared)>,
        ancestors: &Contexts,
    ) -> Self {
        let inherited = ancestors
            .links()
            .map(|link| (link.kind, link.provider.current()));
        let mut entries: Vec<(TypeId, Shared)> = Vec::new();
        for (kind, value) in own.chain(inherited) {
            if entries.iter().all(|(seen, _)| *seen != kind) {
                entries.push((kind, value));
            }
        }
        Self(entries.into())
    }

    /// An element that provides every value of this snapshot to `child`,
    /// as [`Scope::provide`] would. A `provide` inside `child` wins over the
    /// snapshot for its type. In a live tree, a snapshot with other values
    /// schedules the readers; one with another set of types remounts `child`.
    pub fn provide(&self, child: impl Into<Element>) -> Element {
        let snapshot = component(
            provide_snapshot,
            Provided {
                snapshot: self.clone(),
                child: child.into(),
            },
        );
        // A key the caller sets lands on the fragment, not on the shape key.
        Element::fragment([snapshot.key(self.shape())])
    }

    /// This snapshot without the context whose value type is `T`. Under
    /// [`Self::provide`] in the live tree, the ancestors of that place keep
    /// providing their own value of `T`.
    pub fn without<T: 'static>(self) -> Self {
        let kind = TypeId::of::<T>();
        Self(self.0.iter().filter(|(k, _)| *k != kind).cloned().collect())
    }

    /// Identifies the ordered context types, which fix the hooks
    /// [`provide_snapshot`] calls. A collision of two shapes needs equal
    /// 64-bit hashes.
    fn shape(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for (kind, _) in self.0.iter() {
            kind.hash(&mut hasher);
        }
        hasher.finish()
    }
}

impl PartialEq for ContextSnapshot {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
            || (self.0.len() == other.0.len()
                && self
                    .0
                    .iter()
                    .zip(other.0.iter())
                    .all(|(a, b)| a.0 == b.0 && (Rc::ptr_eq(&a.1, &b.1) || a.1.same(b.1.as_ref()))))
    }
}

#[derive(PartialEq)]
struct Provided {
    snapshot: ContextSnapshot,
    child: Element,
}

fn provide_snapshot(cx: &mut Scope, props: &Provided) -> Element {
    for (kind, value) in props.snapshot.0.iter() {
        cx.provide_shared(*kind, value);
    }
    props.child.clone()
}
