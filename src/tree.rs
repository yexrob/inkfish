//! The mounted interface: which components, views and texts exist, and where
//! they are.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use taffy::prelude::{
    AvailableSpace, Dimension, FlexDirection, LengthPercentageAuto, Size, TaffyAuto, TaffyTree,
    TaffyZero,
};

use crate::cell::Rect;
use crate::element::{Component, Content, Element, Key, Look, View};
use crate::highlight::SheetRef;
use crate::hooks::{Hook, Scope};
use crate::image::Image;
use crate::list::ListNode;
use crate::screen::Mode;
use crate::state::Store;
use crate::text::{Editing, Lines, Shape, Text, floor_offset};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NodeId {
    index: u32,
    generation: u32,
}

struct Slot {
    generation: u32,
    node: Option<Node>,
}

pub(crate) struct Node {
    pub(crate) parent: Option<NodeId>,
    pub(crate) children: Vec<NodeId>,
    key: Option<Key>,
    pub(crate) kind: Kind,
    /// Components and fragments have none; layout sees through them.
    layout: Option<taffy::NodeId>,
    /// Rows a clipped view has moved its content up by.
    scroll: i32,
}

pub(crate) enum Kind {
    Empty,
    Fragment,
    View(Look),
    Text(TextNode),
    Image(Image),
    /// Taken out while the list works on the tree.
    List(Option<Box<ListNode>>),
    Component(ComponentNode),
}

pub(crate) struct TextNode {
    pub(crate) text: Text,
    pub(crate) shape: Shape,
    /// Its place among the selectable texts of its list item.
    pub(crate) ordinal: Option<u32>,
    /// The colors of source code.
    pub(crate) sheet: Option<SheetRef>,
}

pub(crate) struct ComponentNode {
    component: Rc<dyn Component>,
    hooks: Vec<Hook>,
    dirty: bool,
}

/// A selectable text of a list item, placed relative to the item.
pub(crate) struct TextBox {
    pub(crate) node: NodeId,
    pub(crate) rect: Rect,
}

/// Where the text of a list item is.
#[derive(Default)]
pub(crate) struct TextBoxes {
    pub(crate) texts: Vec<TextBox>,
    /// The rows of each rule and each text that is not selectable.
    pub(crate) decor: Vec<Range<i32>>,
}

pub(crate) struct Tree {
    nodes: Vec<Slot>,
    free: Vec<u32>,
    taffy: TaffyTree<NodeId>,
    pub(crate) store: Rc<Store>,
    /// Hosts whose layout children may have changed.
    relink: Vec<NodeId>,
    /// Components with effects to run.
    effects: Vec<NodeId>,
    pub(crate) lists: Vec<NodeId>,
    pub(crate) root: NodeId,
    mode: Mode,
}

fn text_style(text: &Text) -> taffy::Style {
    taffy::Style {
        flex_shrink: if text.is_rigid() { 0.0 } else { 1.0 },
        ..Default::default()
    }
}

/// The style of a list: a flexible window in fullscreen, as tall as its live
/// items inline.
fn list_style(mode: Mode, gap: u16) -> taffy::Style {
    let mut style = taffy::Style {
        flex_direction: FlexDirection::Column,
        ..Default::default()
    };
    match mode {
        Mode::Fullscreen => {
            style.flex_grow = 1.0;
            style.flex_basis = Dimension::length(0.0);
            style.min_size = Size {
                width: LengthPercentageAuto::ZERO,
                height: LengthPercentageAuto::ZERO,
            };
        }
        Mode::Inline => style.gap.height = taffy::LengthPercentage::length(f32::from(gap)),
    }
    style
}

fn root_style(mode: Mode) -> taffy::Style {
    taffy::Style {
        flex_direction: FlexDirection::Column,
        size: Size {
            width: Dimension::percent(1.0),
            height: match mode {
                Mode::Fullscreen => Dimension::percent(1.0),
                Mode::Inline => Dimension::AUTO,
            },
        },
        ..Default::default()
    }
}

impl Tree {
    pub(crate) fn new(store: Rc<Store>, element: Element) -> Self {
        let mode = store.screen.mode();
        let mut tree = Self {
            nodes: Vec::new(),
            free: Vec::new(),
            taffy: TaffyTree::new(),
            store,
            relink: Vec::new(),
            effects: Vec::new(),
            lists: Vec::new(),
            root: NodeId {
                index: 0,
                generation: 0,
            },
            mode,
        };
        tree.root = tree.mount_root(None, root_style(mode), element);
        tree
    }

    fn get(&self, id: NodeId) -> Option<&Node> {
        let slot = self.nodes.get(id.index as usize)?;
        (slot.generation == id.generation)
            .then_some(slot.node.as_ref())
            .flatten()
    }

    pub(crate) fn node(&self, id: NodeId) -> &Node {
        self.get(id).expect("mounted node")
    }

    pub(crate) fn node_mut(&mut self, id: NodeId) -> &mut Node {
        let slot = &mut self.nodes[id.index as usize];
        debug_assert_eq!(slot.generation, id.generation);
        slot.node.as_mut().expect("mounted node")
    }

    pub(crate) fn text_mut(&mut self, id: NodeId) -> &mut TextNode {
        match &mut self.node_mut(id).kind {
            Kind::Text(text) => text,
            _ => unreachable!("a text box points at a text"),
        }
    }

    pub(crate) fn text(&self, id: NodeId) -> &Text {
        match &self.node(id).kind {
            Kind::Text(text) => &text.text,
            _ => unreachable!("a text box points at a text"),
        }
    }

    fn insert(&mut self, node: Node) -> NodeId {
        let index = self.free.pop().unwrap_or_else(|| {
            self.nodes.push(Slot {
                generation: 0,
                node: None,
            });
            self.nodes.len() as u32 - 1
        });
        let slot = &mut self.nodes[index as usize];
        slot.node = Some(node);
        NodeId {
            index,
            generation: slot.generation,
        }
    }

    fn new_layout(&mut self, id: NodeId, style: taffy::Style) {
        let layout = self
            .taffy
            .new_leaf_with_context(style, id)
            .expect("taffy only fails on unknown nodes");
        self.node_mut(id).layout = Some(layout);
    }

    /// Returns whether the style is another one than before.
    fn set_style(&mut self, id: NodeId, style: taffy::Style) -> bool {
        let layout = self.node(id).layout.expect("a host has a layout node");
        let changed = self.taffy.style(layout).ok() != Some(&style);
        if changed {
            self.taffy.set_style(layout, style).expect("known node");
        }
        changed
    }

    /// Has a leaf measured again.
    fn outdate_layout(&mut self, id: NodeId) {
        let layout = self.node(id).layout.expect("a leaf has a layout node");
        self.taffy.mark_dirty(layout).expect("known node");
    }

    /// Has all images measured again: the size of a cell, or how they are
    /// shown, is another one than before.
    pub(crate) fn outdate_images(&mut self) {
        let is_image = |node: &Node| matches!(node.kind, Kind::Image(_));
        for slot in &self.nodes {
            if let Some(layout) = slot.node.as_ref().filter(|node| is_image(node)) {
                let layout = layout.layout.expect("a leaf has a layout node");
                self.taffy.mark_dirty(layout).expect("known node");
            }
        }
    }

    /// Whether the first `rows` rows of a laid out item can be drawn as they
    /// are to look: images are decoded, code has its colors. Starts on what
    /// is missing.
    pub(crate) fn prepare(&mut self, item: NodeId, rows: i32) -> bool {
        let store = self.store.clone();
        let mut ready = true;
        for index in 0..self.node(item).children.len() {
            let child = self.node(item).children[index];
            let rect = self.is_host(child).then(|| self.rect(child));
            let rows = rows - rect.map_or(0, |rect| rect.y0);
            if rows <= 0 {
                continue;
            }
            ready &= match (&mut self.node_mut(child).kind, rect) {
                (Kind::Image(image), Some(rect)) => {
                    let area = (rect.width(), rect.height());
                    store.gallery.borrow_mut().prepare(image, area)
                }
                (Kind::Text(text), Some(rect)) => text.prepare(rect, rows, &store),
                _ => self.prepare(child, rows),
            };
        }
        ready
    }

    /// A column that holds one element and is laid out on its own.
    fn mount_root(
        &mut self,
        parent: Option<NodeId>,
        style: taffy::Style,
        element: Element,
    ) -> NodeId {
        let id = self.insert(Node {
            parent,
            children: Vec::new(),
            key: None,
            kind: Kind::View(Look::default()),
            layout: None,
            scroll: 0,
        });
        self.new_layout(id, style);
        self.reconcile(id, vec![element]);
        id
    }

    pub(crate) fn mount_item(&mut self, list: NodeId, element: Element) -> NodeId {
        self.mount_root(Some(list), root_style(Mode::Inline), element)
    }

    pub(crate) fn update_item(&mut self, item: NodeId, element: Element) {
        self.reconcile(item, vec![element]);
    }

    fn mount(&mut self, parent: NodeId, element: Element) -> NodeId {
        let id = self.insert(Node {
            parent: Some(parent),
            children: Vec::new(),
            key: element.key,
            kind: Kind::Empty,
            layout: None,
            scroll: 0,
        });
        match element.content {
            Content::Empty => {}
            Content::Fragment(children) => {
                self.node_mut(id).kind = Kind::Fragment;
                self.reconcile(id, children);
            }
            Content::View(view) => {
                let View {
                    layout,
                    look,
                    children,
                } = *view;
                self.node_mut(id).kind = Kind::View(look);
                self.new_layout(id, layout);
                self.reconcile(id, children);
            }
            Content::Text(text) => {
                let style = text_style(&text);
                self.node_mut(id).kind = Kind::Text(TextNode {
                    text,
                    shape: Shape::default(),
                    ordinal: None,
                    sheet: None,
                });
                self.new_layout(id, style);
            }
            Content::Image(image) => {
                self.node_mut(id).kind = Kind::Image(image);
                self.new_layout(id, Image::style());
                self.store.gallery.borrow_mut().is_needed();
            }
            Content::List(list) => {
                let style = list_style(self.mode, list.gap);
                self.node_mut(id).kind = Kind::List(Some(Box::new(ListNode::new(list))));
                self.new_layout(id, style);
                self.lists.push(id);
            }
            Content::Component(component) => {
                self.node_mut(id).kind = Kind::Component(ComponentNode {
                    component,
                    hooks: Vec::new(),
                    dirty: true,
                });
                self.render(id);
            }
        }
        id
    }

    fn accepts(&self, id: NodeId, content: &Content) -> bool {
        match (&self.node(id).kind, content) {
            (Kind::Empty, Content::Empty)
            | (Kind::Fragment, Content::Fragment(_))
            | (Kind::View(_), Content::View(_))
            | (Kind::Text(_), Content::Text(_))
            | (Kind::Image(_), Content::Image(_))
            | (Kind::List(_), Content::List(_)) => true,
            (Kind::Component(node), Content::Component(component)) => {
                node.component.identity() == component.identity()
            }
            _ => false,
        }
    }

    fn update(&mut self, id: NodeId, content: Content) {
        match content {
            Content::Empty => {}
            Content::Fragment(children) => self.reconcile(id, children),
            Content::View(view) => {
                self.node_mut(id).kind = Kind::View(view.look);
                self.set_style(id, view.layout);
                self.reconcile(id, view.children);
            }
            Content::Text(text) => {
                self.set_style(id, text_style(&text));
                let node = self.text_mut(id);
                let same = node.text.same_shape(&text)
                    && node.text.is_selectable() == text.is_selectable();
                node.text = text;
                if !same {
                    node.shape = Shape::default();
                }
                if node.text.code().is_none() {
                    node.sheet = None;
                }
                if !same {
                    self.outdate_layout(id);
                }
            }
            Content::Image(image) => {
                let kind = &mut self.node_mut(id).kind;
                let same = matches!(kind, Kind::Image(old) if old.same_shape(&image));
                *kind = Kind::Image(image);
                if !same {
                    self.outdate_layout(id);
                }
            }
            Content::List(list) => {
                if let Kind::List(Some(node)) = &mut self.node_mut(id).kind {
                    node.update(list);
                }
                self.store.mark_stale();
            }
            Content::Component(component) => {
                let Kind::Component(node) = &mut self.node_mut(id).kind else {
                    unreachable!("checked by accepts");
                };
                if node.component.same_props(&*component) {
                    // Rendered on its own if its state changed.
                    return;
                }
                node.component = component;
                self.render(id);
            }
        }
    }

    fn render(&mut self, id: NodeId) {
        let store = self.store.clone();
        let Kind::Component(node) = &mut self.node_mut(id).kind else {
            return;
        };
        node.dirty = false;
        let component = node.component.clone();
        let mut cx = Scope::new(store.clone(), std::mem::take(&mut node.hooks));
        let element = store.readers.render(id, || component.render(&mut cx));
        let (hooks, pending) = cx.finish();
        if let Kind::Component(node) = &mut self.node_mut(id).kind {
            node.hooks = hooks;
        }
        if pending {
            self.effects.push(id);
        }
        self.reconcile(id, vec![element]);
    }

    /// Gives `parent` these children, keeping the state of those that match
    /// by key, or by position when they have none.
    fn reconcile(&mut self, parent: NodeId, elements: Vec<Element>) {
        let previous = std::mem::take(&mut self.node_mut(parent).children);
        let mut old: Vec<Option<NodeId>> = previous.iter().copied().map(Some).collect();
        let keyed: HashMap<Key, usize> = if elements.iter().any(|element| element.key.is_some()) {
            (0..previous.len())
                .filter_map(|index| Some((self.node(previous[index]).key.clone()?, index)))
                .collect()
        } else {
            HashMap::new()
        };
        let mut children = Vec::with_capacity(elements.len());
        for (position, element) in elements.into_iter().enumerate() {
            let index = match &element.key {
                Some(key) => keyed.get(key).copied(),
                None => (position < previous.len()
                    && old[position].is_some_and(|id| self.node(id).key.is_none()))
                .then_some(position),
            };
            let reused = index
                .and_then(|index| old[index].map(|id| (index, id)))
                .filter(|&(_, id)| self.accepts(id, &element.content));
            children.push(match reused {
                Some((index, id)) => {
                    old[index] = None;
                    self.update(id, element.content);
                    id
                }
                None => self.mount(parent, element),
            });
        }
        for id in old.into_iter().flatten() {
            self.unmount(id);
        }
        let changed = children != previous;
        self.node_mut(parent).children = children;
        if changed {
            let mut host = parent;
            while self.node(host).layout.is_none() {
                host = self.node(host).parent.expect("roots are hosts");
            }
            self.relink.push(host);
        }
    }

    pub(crate) fn unmount(&mut self, id: NodeId) {
        for child in std::mem::take(&mut self.node_mut(id).children) {
            self.unmount(child);
        }
        let slot = &mut self.nodes[id.index as usize];
        slot.generation = slot.generation.wrapping_add(1);
        let mut node = slot.node.take().expect("mounted node");
        self.free.push(id.index);
        self.store.readers.forget(id);
        if let Some(layout) = node.layout {
            self.taffy.remove(layout).expect("known node");
        }
        match &mut node.kind {
            // Guards may use state declared above them.
            Kind::Component(component) => while component.hooks.pop().is_some() {},
            Kind::List(list) => {
                self.lists.retain(|&other| other != id);
                for item in list
                    .iter()
                    .flat_map(|list| list.roots())
                    .collect::<Vec<_>>()
                {
                    self.unmount(item);
                }
            }
            _ => {}
        }
    }

    /// Renders what changed and runs effects until nothing is left to do.
    /// Effects that keep changing state go on in the next step, so the
    /// interface stays responsive.
    pub(crate) fn commit(&mut self) {
        for _ in 0..50 {
            let mut dirty: Vec<(usize, NodeId)> = Vec::new();
            for id in self.store.take_dirty() {
                if self.get(id).is_none() {
                    continue;
                }
                match &mut self.node_mut(id).kind {
                    Kind::Component(node) if !node.dirty => {
                        node.dirty = true;
                        dirty.push((self.depth(id), id));
                    }
                    Kind::List(Some(list)) => {
                        list.outdate();
                        self.store.mark_stale();
                    }
                    _ => {}
                }
            }
            if dirty.is_empty() && self.effects.is_empty() {
                break;
            }
            if !dirty.is_empty() {
                self.store.mark_stale();
            }
            dirty.sort_by_key(|&(depth, _)| depth);
            for (_, id) in dirty {
                let stale = matches!(
                    self.get(id).map(|node| &node.kind),
                    Some(Kind::Component(node)) if node.dirty
                );
                if stale {
                    self.render(id);
                }
            }
            self.run_effects();
        }
    }

    fn depth(&self, id: NodeId) -> usize {
        std::iter::successors(self.node(id).parent, |&id| self.node(id).parent).count()
    }

    fn run_effects(&mut self) {
        for id in std::mem::take(&mut self.effects) {
            let Some(Kind::Component(_)) = self.get(id).map(|node| &node.kind) else {
                continue;
            };
            let Kind::Component(node) = &mut self.node_mut(id).kind else {
                continue;
            };
            let mut hooks = std::mem::take(&mut node.hooks);
            hooks.iter_mut().for_each(Hook::run);
            if let Kind::Component(node) = &mut self.node_mut(id).kind {
                node.hooks = hooks;
            }
        }
    }

    fn link(&mut self) {
        for id in std::mem::take(&mut self.relink) {
            let Some(layout) = self.get(id).and_then(|node| node.layout) else {
                continue;
            };
            let mut children = Vec::new();
            self.collect_layout(id, &mut children);
            if self.taffy.children(layout).ok().as_ref() != Some(&children) {
                self.taffy
                    .set_children(layout, &children)
                    .expect("known nodes");
            }
        }
    }

    fn collect_layout(&self, id: NodeId, output: &mut Vec<taffy::NodeId>) {
        for &child in &self.node(id).children {
            match self.node(child).layout {
                Some(layout) => output.push(layout),
                None => self.collect_layout(child, output),
            }
        }
    }

    /// Whether `root` needs [`Self::layout`] again.
    pub(crate) fn needs_layout(&mut self, root: NodeId) -> bool {
        self.link();
        let layout = self.node(root).layout.expect("roots are hosts");
        self.taffy.dirty(layout).unwrap_or(true)
    }

    /// Lays out a root and returns its height.
    pub(crate) fn layout(&mut self, root: NodeId, width: usize, height: Option<usize>) -> i32 {
        self.link();
        let layout = self.node(root).layout.expect("roots are hosts");
        let available = Size {
            width: AvailableSpace::Definite(width as f32),
            height: height.map_or(AvailableSpace::MaxContent, |rows| {
                AvailableSpace::Definite(rows as f32)
            }),
        };
        let nodes = &mut self.nodes;
        let gallery = self.store.gallery.borrow();
        self.taffy
            .compute_layout_with_measure(layout, available, |inputs, _, id, style| {
                let node = id.and_then(|id| nodes[id.index as usize].node.as_mut());
                taffy::compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known, available| match node.map(|node| &mut node.kind) {
                        Some(Kind::Text(text)) => text.measure(known, available),
                        Some(Kind::Image(image)) => image.measure(known, available, &gallery),
                        _ => known.unwrap_or(Size::ZERO),
                    },
                )
            })
            .expect("known node");
        drop(gallery);
        self.rect(root).height()
    }

    /// Whether the node takes part in layout itself.
    pub(crate) fn is_host(&self, id: NodeId) -> bool {
        self.node(id).layout.is_some()
    }

    /// Where a host is, relative to its parent host.
    pub(crate) fn rect(&self, id: NodeId) -> Rect {
        let layout = self.node(id).layout.expect("a host has a layout node");
        let layout = self.taffy.layout(layout).expect("known node");
        Rect::sized(
            layout.location.x as i32,
            layout.location.y as i32,
            layout.size.width as i32,
            layout.size.height as i32,
        )
    }

    /// Numbers the selectable texts below an item and returns their places.
    pub(crate) fn text_boxes(&mut self, root: NodeId) -> TextBoxes {
        let mut boxes = TextBoxes::default();
        self.collect_boxes(root, (0, 0), &mut boxes);
        for (ordinal, text) in boxes.texts.iter().enumerate() {
            self.text_mut(text.node).ordinal = Some(ordinal as u32);
        }
        boxes
    }

    fn collect_boxes(&mut self, id: NodeId, (x, y): (i32, i32), boxes: &mut TextBoxes) {
        for index in 0..self.node(id).children.len() {
            let child = self.node(id).children[index];
            let origin = if self.node(child).layout.is_some() {
                let rect = self.rect(child);
                (x + rect.x0, y + rect.y0)
            } else {
                (x, y)
            };
            if self.look(child).is_some_and(|look| look.rule.is_some()) {
                boxes.decor.push(origin.1..origin.1 + 1);
            }
            if let Kind::Text(text) = &mut self.node_mut(child).kind {
                text.ordinal = None;
                let is_selectable = text.text.is_selectable();
                let rect = self.rect(child);
                let rect = Rect::sized(origin.0, origin.1, rect.width(), rect.height());
                if is_selectable {
                    let rect = self.text(child).inside(rect);
                    boxes.texts.push(TextBox { node: child, rect });
                } else {
                    boxes.decor.push(rect.y0..rect.y1);
                }
            }
            self.collect_boxes(child, origin, boxes);
        }
    }

    /// The part of a host inside its border, relative to the host.
    pub(crate) fn inside(&self, id: NodeId) -> Rect {
        let layout = self.node(id).layout.expect("a host has a layout node");
        let layout = self.taffy.layout(layout).expect("known node");
        Rect {
            x0: layout.border.left as i32,
            y0: layout.border.top as i32,
            x1: (layout.size.width - layout.border.right) as i32,
            y1: (layout.size.height - layout.border.bottom) as i32,
        }
    }

    /// Rows to move the content of a clipped view up by so that what matters
    /// in it shows: as before, or no further than it takes. Also returns how
    /// many rows the content has.
    pub(crate) fn scroll_into_view(&mut self, view: NodeId) -> (i32, i32) {
        let inside = self.inside(view);
        let height = inside.height();
        let wanted = self
            .find_row(view, -inside.y0, &|tree, id| tree.cursor_rows(id))
            .or_else(|| self.find_row(view, -inside.y0, &|tree, id| tree.revealed_rows(id)));
        let bottom = self.content_rows(view);
        let scroll = wanted.map_or(0, |rows| {
            let scroll = self.node(view).scroll;
            // Of more than fits, the beginning shows.
            let scroll = scroll.max(rows.end - height).min(rows.start);
            scroll.min(bottom - height)
        });
        let scroll = scroll.max(0);
        self.node_mut(view).scroll = scroll;
        (scroll, bottom)
    }

    /// Moves the content of a clipped view for as long as something keeps the
    /// row in sight that this returns. There is none if all of it shows.
    pub(crate) fn scroll_by(&mut self, view: NodeId, rows: i32) -> Option<usize> {
        let height = self.inside(view).height();
        let hidden = self.content_rows(view) - height;
        if hidden <= 0 {
            return None;
        }
        let scroll = (self.node(view).scroll + rows).clamp(0, hidden);
        self.node_mut(view).scroll = scroll;
        let edge = if rows < 0 { 0 } else { height - 1 };
        usize::try_from(scroll + edge).ok()
    }

    fn content_rows(&self, view: NodeId) -> i32 {
        self.bottom(&self.node(view).children).unwrap_or(0) - self.inside(view).y0
    }

    /// The first rows `find` names below a node, which is at `y`. It names
    /// them from the top of the node it is given.
    fn find_row(
        &mut self,
        id: NodeId,
        y: i32,
        find: &impl Fn(&mut Self, NodeId) -> Option<Range<i32>>,
    ) -> Option<Range<i32>> {
        (0..self.node(id).children.len()).find_map(|index| {
            let child = self.node(id).children[index];
            let mut y = y;
            if self.is_host(child) {
                y += self.rect(child).y0;
                if let Some(rows) = find(self, child) {
                    return Some(y + rows.start..y + rows.end);
                }
            }
            self.find_row(child, y, find)
        })
    }

    /// The place in the text of an input box that is shown at `(x, y)`.
    pub(crate) fn edited_at(
        &mut self,
        id: NodeId,
        (x, y): (i32, i32),
    ) -> Option<(Rc<Editing>, usize)> {
        // It may be gone since it was drawn.
        self.get(id)?;
        let rect = self.rect(id);
        let Kind::Text(text) = &mut self.node_mut(id).kind else {
            return None;
        };
        let editing = text.text.edited()?.clone();
        let columns = text.text.inside(rect).width() as usize;
        let lines = text.shape.at(&text.text, columns);
        let x = x.max(0) + text.text.scroll(lines, columns);
        let offset = lines.cursor_at(text.text.content(), y.max(0) as usize, x as usize);
        Some((editing, offset))
    }

    /// The row the cursor is on, if it is in this text.
    fn cursor_rows(&mut self, id: NodeId) -> Option<Range<i32>> {
        let rect = self.rect(id);
        let Kind::Text(text) = &mut self.node_mut(id).kind else {
            return None;
        };
        let offset = text.text.cursor_offset()?;
        let (lines, content) = text.lines(text.text.inside(rect).width());
        let row = lines.row_of(floor_offset(content, offset)) as i32;
        Some(row..row + 1)
    }

    fn revealed_rows(&mut self, id: NodeId) -> Option<Range<i32>> {
        let is_revealed = self.look(id).is_some_and(|look| look.reveal);
        is_revealed.then(|| 0..self.rect(id).height())
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.set_style(self.root, root_style(mode));
        for id in self.lists.clone() {
            let list = self.take_list(id);
            self.set_style(id, list_style(mode, list.gap()));
            self.put_list(id, list);
            self.set_items(id, &[]);
        }
    }

    /// Inline, puts items into the list's own layout.
    pub(crate) fn set_live_items(&mut self, list: NodeId, items: &[NodeId], gap: u16) {
        self.set_style(list, list_style(Mode::Inline, gap));
        self.set_items(list, items);
    }

    /// Leaves rows free above a live item, or takes as many off its top.
    /// Returns whether that changed the layout.
    pub(crate) fn set_lead(&mut self, item: NodeId, rows: i32) -> bool {
        let mut style = root_style(Mode::Inline);
        style.margin.top = LengthPercentageAuto::length(rows as f32);
        self.set_style(item, style)
    }

    fn set_items(&mut self, list: NodeId, items: &[NodeId]) {
        let layout = self.node(list).layout.expect("a list has a layout node");
        let items: Vec<_> = items
            .iter()
            .filter_map(|&item| self.node(item).layout)
            .collect();
        if self.taffy.children(layout).ok().as_ref() != Some(&items) {
            self.taffy
                .set_children(layout, &items)
                .expect("known nodes");
        }
    }

    pub(crate) fn take_list(&mut self, id: NodeId) -> Box<ListNode> {
        match &mut self.node_mut(id).kind {
            Kind::List(list) => list.take().expect("one user at a time"),
            _ => unreachable!("registered as a list"),
        }
    }

    pub(crate) fn put_list(&mut self, id: NodeId, list: Box<ListNode>) {
        self.node_mut(id).kind = Kind::List(Some(list));
    }

    /// `id` and everything around it, innermost first.
    pub(crate) fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(self.get(id).map(|_| id), |&id| self.node(id).parent)
    }

    /// The view key presses start from: the last focused one, or else the
    /// first that listens.
    pub(crate) fn focused(&self) -> Option<NodeId> {
        let (mut focused, mut listening) = (None, None);
        self.find_focus(self.root, &mut focused, &mut listening);
        focused.or(listening)
    }

    /// The outermost view that guards what is focused.
    pub(crate) fn guard(&self) -> Option<NodeId> {
        let guards = |&id: &NodeId| self.look(id).is_some_and(|look| look.guard);
        self.ancestors(self.focused()?).filter(guards).last()
    }

    fn find_focus(&self, id: NodeId, focused: &mut Option<NodeId>, listening: &mut Option<NodeId>) {
        if let Kind::View(look) = &self.node(id).kind {
            if look.focus {
                *focused = Some(id);
            }
            if listening.is_none() && (look.on_key.is_some() || look.on_paste.is_some()) {
                *listening = Some(id);
            }
        }
        for &child in &self.node(id).children {
            self.find_focus(child, focused, listening);
        }
    }

    pub(crate) fn look(&self, id: NodeId) -> Option<&Look> {
        match &self.node(id).kind {
            Kind::View(look) => Some(look),
            _ => None,
        }
    }
}

impl TextNode {
    /// The rows at the width layout gave the text beside its gutter, and the
    /// text itself.
    pub(crate) fn lines(&mut self, width: i32) -> (&Lines, &str) {
        (
            self.shape.at(&self.text, width as usize),
            self.text.content(),
        )
    }

    /// Whether the first `rows` rows of the text at `rect` have their colors.
    fn prepare(&mut self, rect: Rect, rows: i32, store: &Store) -> bool {
        let width = self.text.inside(rect).width() as usize;
        let lines = self.shape.at(&self.text, width);
        let last = lines.rows.iter().take(rows as usize).next_back();
        match (self.text.code(), last) {
            (Some(code), Some(line)) => {
                let mut highlighter = store.highlighter.borrow_mut();
                highlighter.prepare(&mut self.sheet, code, line.range().end)
            }
            _ => true,
        }
    }

    fn measure(&mut self, known: Size<Option<f32>>, available: Size<AvailableSpace>) -> Size<f32> {
        let (left, right) = self.text.margins();
        let margins = left + right;
        let columns = match (known.width, available.width) {
            (Some(width), _) => (width as usize).saturating_sub(margins),
            (None, AvailableSpace::Definite(width)) => (width as usize)
                .saturating_sub(margins)
                .min(self.shape.natural_width(&self.text)),
            (None, AvailableSpace::MaxContent) => self.shape.natural_width(&self.text),
            (None, AvailableSpace::MinContent) => self.shape.min_width(&self.text),
        };
        Size {
            width: known.width.unwrap_or((margins + columns) as f32),
            height: known
                .height
                .unwrap_or_else(|| self.shape.at(&self.text, columns).rows.len() as f32),
        }
    }
}

/// The selectable texts of an element that is not mounted, in tree order.
/// Its components render once, without effects.
pub(crate) fn loose_texts(store: &Rc<Store>, element: Element, output: &mut Vec<Text>) {
    match element.content {
        Content::Empty | Content::Image(_) | Content::List(_) => {}
        Content::Text(text) => {
            if text.is_selectable() {
                output.push(text);
            }
        }
        Content::Fragment(children) => {
            for child in children {
                loose_texts(store, child, output);
            }
        }
        Content::View(view) => {
            for child in view.children {
                loose_texts(store, child, output);
            }
        }
        Content::Component(component) => {
            let mut cx = Scope::new(store.clone(), Vec::new());
            let element = component.render(&mut cx);
            loose_texts(store, element, output);
        }
    }
}
