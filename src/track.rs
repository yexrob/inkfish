//! Who read what while rendering.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::tree::NodeId;

/// Something that can change under those who drew it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Watched {
    /// A value in the store, by its slot.
    Slot(u32),
    /// The size and the mode of the screen.
    Screen,
}

/// Remembers readers until the source changes or the reader unmounts.
#[derive(Default)]
pub(crate) struct Readers {
    /// The node whose render function runs now.
    rendering: Cell<Option<NodeId>>,
    of: RefCell<HashMap<Watched, Vec<NodeId>>>,
    by: RefCell<HashMap<NodeId, Vec<Watched>>>,
}

impl Readers {
    /// Runs a render function of `node`. Element trees are built without
    /// rendering what they contain, so these never nest.
    pub(crate) fn render<R>(&self, node: NodeId, f: impl FnOnce() -> R) -> R {
        self.rendering.set(Some(node));
        let result = f();
        self.rendering.set(None);
        result
    }

    /// Records a read, if it happens during a render.
    pub(crate) fn read(&self, source: Watched) {
        let Some(node) = self.rendering.get() else {
            return;
        };
        let mut by = self.by.borrow_mut();
        let sources = by.entry(node).or_default();
        if !sources.contains(&source) {
            sources.push(source);
            self.of.borrow_mut().entry(source).or_default().push(node);
        }
    }

    /// Ends the subscriptions to `source` and returns who had one. They read
    /// it again when they render.
    pub(crate) fn take(&self, source: Watched) -> Vec<NodeId> {
        let nodes = self.of.borrow_mut().remove(&source).unwrap_or_default();
        let mut by = self.by.borrow_mut();
        for node in &nodes {
            if let Some(sources) = by.get_mut(node) {
                sources.retain(|other| *other != source);
            }
        }
        nodes
    }

    /// Forgets a node that unmounts.
    pub(crate) fn forget(&self, node: NodeId) {
        let sources = self.by.borrow_mut().remove(&node).unwrap_or_default();
        let mut of = self.of.borrow_mut();
        for source in sources {
            if let Some(nodes) = of.get_mut(&source) {
                nodes.retain(|other| *other != node);
            }
        }
    }
}
