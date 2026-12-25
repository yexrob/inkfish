//! A long sequence that knows which of its items changed.

use std::cell::{RefCell, RefMut};
use std::collections::VecDeque;
use std::rc::Rc;

use crate::element::Element;
use crate::state::Handle;

/// Names an item for as long as its feed lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(pub(crate) i64);

/// What a list needs to know about an item without rendering it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Meta {
    pub(crate) id: i64,
    pub(crate) version: u64,
    pub(crate) sealed: bool,
}

struct Item<T> {
    meta: Meta,
    value: T,
}

/// Ids rise along the sequence, so an id finds its index by binary search.
pub(crate) struct Items<T> {
    items: VecDeque<Item<T>>,
    next: i64,
    previous: i64,
    /// Rises with every change; an item's version is the revision it last
    /// changed at.
    revision: u64,
}

impl<T> Default for Items<T> {
    fn default() -> Self {
        Self {
            items: VecDeque::new(),
            next: 0,
            previous: -1,
            revision: 0,
        }
    }
}

impl<T> Items<T> {
    fn item(&mut self, id: i64, sealed: bool, value: T) -> Item<T> {
        self.revision += 1;
        Item {
            meta: Meta {
                id,
                version: self.revision,
                sealed,
            },
            value,
        }
    }

    pub(crate) fn push(&mut self, value: T, sealed: bool) -> ItemId {
        let id = self.next;
        self.next += 1;
        let item = self.item(id, sealed, value);
        self.items.push_back(item);
        ItemId(id)
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// The index of `id`, or of the first item after it when it is gone.
    pub(crate) fn position(&self, id: i64) -> Result<usize, usize> {
        self.items.binary_search_by_key(&id, |item| item.meta.id)
    }

    fn find(&mut self, id: ItemId) -> Option<&mut Item<T>> {
        let index = self.position(id.0).ok()?;
        self.items.get_mut(index)
    }
}

/// The items of a [`super::List`], owned by a component.
///
/// Changing an item renders that item again, not the component. The handle is
/// `Copy` and `Send` like [`super::State`], and has the same rules: use it on
/// the UI thread; changes after the component unmounts are ignored.
pub struct Feed<T>(pub(crate) Handle<Items<T>>);

impl<T> Clone for Feed<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Feed<T> {}

impl<T> PartialEq for Feed<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T: 'static> Feed<T> {
    fn change<R>(self, f: impl FnOnce(RefMut<'_, Items<T>>) -> R) -> Option<R> {
        let slot = self.0.resolve()?;
        slot.store.mark_stale();
        slot.changed();
        Some(f(slot.value.borrow_mut()))
    }

    /// Appends an item that may still change.
    pub fn push(self, value: T) -> ItemId {
        self.change(|mut items| items.push(value, false))
            .unwrap_or(ItemId(i64::MIN))
    }

    /// Appends an item that is final from the start; see [`Self::seal`].
    pub fn push_sealed(self, value: T) -> ItemId {
        self.change(|mut items| items.push(value, true))
            .unwrap_or(ItemId(i64::MIN))
    }

    /// Puts a final item before the first one, as when older history loads.
    pub fn push_front(self, value: T) -> ItemId {
        self.change(|mut items| {
            let id = items.previous;
            items.previous -= 1;
            let item = items.item(id, true, value);
            items.items.push_front(item);
            ItemId(id)
        })
        .unwrap_or(ItemId(i64::MIN))
    }

    /// Changes an item in place. Returns `None` when it is gone.
    pub fn update<R>(self, id: ItemId, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.change(|mut items| {
            items.revision += 1;
            let revision = items.revision;
            let item = items.find(id)?;
            item.meta.version = revision;
            Some(f(&mut item.value))
        })?
    }

    /// Declares an item final. Inline, the final items at the start of the
    /// feed move into the terminal's own history, where later changes to them
    /// no longer show. [`super::View::sealed`] does so for part of an item.
    pub fn seal(self, id: ItemId) {
        self.change(|mut items| {
            if let Some(item) = items.find(id) {
                item.meta.sealed = true;
            }
        });
    }

    /// Takes an item out.
    pub fn remove(self, id: ItemId) -> Option<T> {
        self.change(|mut items| {
            let index = items.position(id.0).ok()?;
            items.revision += 1;
            items.items.remove(index).map(|item| item.value)
        })?
    }

    /// Takes every item out.
    ///
    /// Inline, what the terminal already has in its history stays there. Say
    /// in a new item that the conversation starts over, or people will think
    /// that nothing happened.
    pub fn clear(self) {
        let removed = self.change(|mut items| {
            items.revision += 1;
            std::mem::take(&mut items.items)
        });
        // The values' own Drop may use the feed.
        drop(removed);
    }

    /// Reads an item. Returns `None` when it is gone.
    pub fn with<R>(self, id: ItemId, f: impl FnOnce(&T) -> R) -> Option<R> {
        let slot = self.0.resolve()?.read();
        let items = slot.value.borrow();
        let index = items.position(id.0).ok()?;
        Some(f(&items.items[index].value))
    }

    /// Every item, from the first to the last. Ids rise along the feed, so
    /// comparing two tells which item comes first.
    pub fn ids(self) -> Vec<ItemId> {
        let slot = self.0.expect().read();
        let items = slot.value.borrow();
        items
            .items
            .iter()
            .map(|item| ItemId(item.meta.id))
            .collect()
    }

    /// How many items there are.
    pub fn len(self) -> usize {
        self.0.expect().read().value.borrow().len()
    }

    /// Whether there are no items.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// A feed as a list sees it, without the type of its items.
pub(crate) trait Source {
    fn len(&self) -> usize;
    fn meta(&self, index: usize) -> Meta;
    fn position(&self, id: i64) -> Result<usize, usize>;
    fn revision(&self) -> u64;
    fn render(&self, index: usize) -> Element;
    /// Which feed this is.
    fn identity(&self) -> *const ();
}

pub(crate) struct FeedSource<T, F> {
    pub(crate) items: Rc<RefCell<Items<T>>>,
    pub(crate) render: F,
}

impl<T: 'static, F: Fn(ItemId, &T) -> Element> Source for FeedSource<T, F> {
    fn len(&self) -> usize {
        self.items.borrow().len()
    }

    fn meta(&self, index: usize) -> Meta {
        self.items.borrow().items[index].meta
    }

    fn position(&self, id: i64) -> Result<usize, usize> {
        self.items.borrow().position(id)
    }

    fn revision(&self) -> u64 {
        self.items.borrow().revision
    }

    fn render(&self, index: usize) -> Element {
        let item = &self.items.borrow().items[index];
        (self.render)(ItemId(item.meta.id), &item.value)
    }

    fn identity(&self) -> *const () {
        Rc::as_ptr(&self.items).cast()
    }
}
