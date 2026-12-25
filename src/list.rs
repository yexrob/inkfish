//! A window onto a feed.
//!
//! The scroll position names an item, not a distance from the start, so only
//! items that come into view are ever measured and nothing is estimated.

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use crate::Color;
use crate::cell::{Buffer, Pool, Rect};
use crate::element::{Element, Key};
use crate::feed::{Feed, FeedSource, ItemId, Source};
use crate::paint::{Painter, SCROLLBAR};
use crate::screen::Mode;
use crate::seal::Place;
use crate::search::{Hit, Search, SearchInfo, Toward};
use crate::select::{CopyTo, Copying, Point, Selection, Unit};
use crate::state::Handle;
use crate::style::{Attrs, Style};
use crate::text::{Text, line_around, word_around};
use crate::tree::{NodeId, TextBox, Tree, loose_texts};

/// Items kept mounted on each side of the window.
const KEPT: usize = 16;

/// Shows a [`Feed`], following its end until the reader scrolls away.
///
/// In fullscreen mode it is a window with the wheel, selection by dragging
/// (words and lines by double and triple click) and search. Inline, final
/// items go to the terminal's own history and the rest is drawn in full.
///
/// Items out of view are unmounted; what they must remember belongs in the
/// feed. Lists do not nest.
pub struct List {
    source: Rc<dyn Source>,
    pub(crate) gap: u16,
    handle: Option<ListHandle>,
    scrollbar: bool,
    selection: Style,
    matches: Style,
    current_match: Style,
    on_select: Option<SelectHandler>,
    omitted: Option<Rc<dyn Fn(usize) -> Element>>,
}

pub(crate) type SelectHandler = Rc<dyn Fn(&str)>;

impl List {
    /// Shows every item of `feed` as `render` draws it. The [`ItemId`] is for
    /// handlers that change the item, as a click that folds it does.
    pub fn new<T: 'static, E: Into<Element>>(
        feed: Feed<T>,
        render: impl Fn(ItemId, &T) -> E + 'static,
    ) -> Self {
        Self {
            source: Rc::new(FeedSource {
                items: feed.0.expect().value,
                render: move |id, item: &T| render(id, item).into(),
            }),
            gap: 0,
            handle: None,
            scrollbar: false,
            selection: Style::new().attrs(Attrs::INVERSE),
            // The lines are for terminals without color.
            matches: Style::new().fg(Color::Black).bg(Color::Yellow).underline(),
            current_match: Style::new()
                .fg(Color::Black)
                .bg(Color::Magenta)
                .underline()
                .bold(),
            on_select: None,
            omitted: None,
        }
    }

    /// Blank rows between items.
    pub fn gap(mut self, rows: u16) -> Self {
        self.gap = rows;
        self
    }

    /// What goes to the terminal's history in place of the items that are left
    /// out when the app starts inline, given their number; see
    /// [`super::Options::history_rows`].
    pub fn omitted<E: Into<Element>>(mut self, render: impl Fn(usize) -> E + 'static) -> Self {
        self.omitted = Some(Rc::new(move |count| render(count).into()));
        self
    }

    /// Lets `handle` scroll and search this list.
    pub fn handle(mut self, handle: ListHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Shows a scrollbar in the last column, in fullscreen mode.
    pub fn scrollbar(mut self, scrollbar: bool) -> Self {
        self.scrollbar = scrollbar;
        self
    }

    /// Style laid over selected text; inverse by default.
    pub fn selection_style(mut self, style: Style) -> Self {
        self.selection = style;
        self
    }

    /// Styles laid over search matches and the current one.
    pub fn match_style(mut self, matches: Style, current: Style) -> Self {
        self.matches = matches;
        self.current_match = current;
        self
    }

    /// Receives the text once a selection is finished.
    pub fn on_select(mut self, f: impl Fn(&str) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    /// See [`Element::key`].
    pub fn key(self, key: impl Into<Key>) -> Element {
        Element::from(self).key(key)
    }
}

/// Where a list stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListInfo {
    /// The window follows the end of the feed.
    pub at_end: bool,
    /// The item on the first row of the window, in fullscreen mode.
    pub first: Option<ItemId>,
    /// How far a selection has got.
    pub selection: SelectionStage,
    /// The search under way.
    pub search: Option<SearchInfo>,
}

/// How far selecting text in a [`List`] has got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionStage {
    /// Nothing is selected.
    #[default]
    None,
    /// The button is still down.
    Dragging,
    /// The text is being put together, which takes a while if there is a lot.
    Collecting,
    /// Some text is selected, and [`List::on_select`] knows it.
    Done,
}

enum Request {
    Scroll(i32),
    Pages(f32),
    Start,
    End,
    Item(ItemId),
    Search(String),
    Match(Toward),
    Copy,
    ClearSelection,
}

#[derive(Default)]
pub(crate) struct ListShared {
    requests: Vec<Request>,
    info: ListInfo,
}

/// Controls a [`List`]. `Copy`, with the rules of [`super::State`].
pub struct ListHandle(pub(crate) Handle<ListShared>);

impl Clone for ListHandle {
    fn clone(&self) -> Self {
        *self
    }
}

impl Copy for ListHandle {}

impl PartialEq for ListHandle {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl ListHandle {
    fn request(self, request: Request) {
        if let Some(slot) = self.0.resolve() {
            slot.value.borrow_mut().requests.push(request);
            slot.store.mark_stale();
        }
    }

    /// Moves the window down by `rows`, or up when negative.
    pub fn scroll(self, rows: i32) {
        self.request(Request::Scroll(rows));
    }

    /// Moves the window by its own height times `pages`, less two rows.
    pub fn scroll_pages(self, pages: f32) {
        self.request(Request::Pages(pages));
    }

    /// Goes to the first item.
    pub fn to_start(self) {
        self.request(Request::Start);
    }

    /// Goes to the end and follows it.
    pub fn to_end(self) {
        self.request(Request::End);
    }

    /// Puts the start of an item on the first row, or as near to it as the end
    /// of the feed allows.
    pub fn to_item(self, id: ItemId) {
        self.request(Request::Item(id));
    }

    /// Searches for `query` from the window upwards and goes to the first
    /// match. A query in lower case matches capitals too; an empty one ends
    /// the search.
    pub fn search(self, query: impl Into<String>) {
        self.request(Request::Search(query.into()));
    }

    /// Goes to the next match towards the end.
    pub fn next_match(self) {
        self.request(Request::Match(Toward::End));
    }

    /// Goes to the next match towards the start.
    pub fn previous_match(self) {
        self.request(Request::Match(Toward::Start));
    }

    /// Copies the selected text to the clipboard.
    pub fn copy_selection(self) {
        self.request(Request::Copy);
    }

    /// Selects nothing.
    pub fn clear_selection(self) {
        self.request(Request::ClearSelection);
    }

    /// Where the list stands: what its window shows, what is selected and how
    /// a search goes. Components that read it while rendering render
    /// again when it changes.
    pub fn info(self) -> ListInfo {
        self.0
            .resolve()
            .map(|slot| slot.read().value.borrow().info.clone())
            .unwrap_or_default()
    }

    fn publish(self, info: ListInfo) {
        let Some(slot) = self.0.resolve() else {
            return;
        };
        let mut shared = slot.value.borrow_mut();
        if shared.info != info {
            shared.info = info;
            slot.changed();
        }
    }
}

/// Style laid over part of a text of an item.
pub(crate) struct Mark {
    pub(crate) text: u32,
    pub(crate) range: Range<usize>,
    pub(crate) style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Position {
    /// The last row shows the end of the feed.
    End,
    /// The first row shows this row of this item.
    At { id: i64, row: i32 },
}

struct Item {
    root: NodeId,
    version: u64,
    epoch: u64,
    /// The width it was laid out at on its own.
    width: Option<usize>,
    height: i32,
    texts: Vec<TextBox>,
    decor: Vec<Range<i32>>,
    /// Final, but not all of its pictures can be drawn yet.
    waits: bool,
}

/// Text to keep where it is when the width changes.
#[derive(Clone, Copy)]
struct Pin {
    item: i64,
    text: u32,
    offset: usize,
    /// The row that shows it, counted from the top of the window.
    y: i32,
}

struct Visible {
    id: i64,
    index: usize,
    /// Its first row, counted from the top of the window.
    y: i32,
}

/// The button is down on the list.
struct Held {
    grip: Grip,
    /// The window followed the end and nobody has moved it since.
    follows: bool,
}

enum Grip {
    /// Text, where a drag starts a selection.
    Text(Option<Point>),
    Scrollbar,
}

/// How a drag moves the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pull {
    /// By this many rows at a time: the pointer is that far outside.
    Beyond(i32),
    /// Up or down, the longer the faster: the pointer is at the edge of the
    /// screen.
    Edge(i32),
}

pub(crate) struct ListNode {
    spec: Rc<List>,
    /// Rises when the element changes: every item renders again.
    epoch: u64,
    /// The element shows another feed; what is known about the old one is
    /// void.
    replaced: bool,
    items: BTreeMap<i64, Item>,
    position: Position,
    width: usize,
    height: i32,
    visible: Vec<Visible>,
    pin: Option<Pin>,
    rect: Rect,
    /// Its live items are laid out in place, below the terminal's history.
    inline: bool,
    /// The last item written to the terminal's history, or left out of it.
    written: Option<i64>,
    /// Something is in the history.
    has_history: bool,
    /// How many items were left out, until the history says so.
    skipped: Option<usize>,
    /// The item after it, when it is not final yet but its beginning is in
    /// the history too: down to this place.
    begun: Option<(i64, Place)>,
    held: Option<Held>,
    selection: Option<Selection>,
    copying: Option<Copying>,
    /// The pointer dragged the window along; the selection follows.
    following: Option<(i32, i32)>,
    search: Option<Search>,
    reveal: Option<(i64, Hit)>,
    live: Vec<NodeId>,
}

impl ListNode {
    pub(crate) fn new(spec: Rc<List>) -> Self {
        Self {
            spec,
            epoch: 0,
            replaced: false,
            items: BTreeMap::new(),
            position: Position::End,
            width: 0,
            height: 0,
            visible: Vec::new(),
            pin: None,
            rect: Rect::default(),
            inline: false,
            written: None,
            has_history: false,
            skipped: None,
            begun: None,
            held: None,
            selection: None,
            copying: None,
            following: None,
            search: None,
            reveal: None,
            live: Vec::new(),
        }
    }

    pub(crate) fn update(&mut self, spec: Rc<List>) {
        self.replaced |= self.spec.source.identity() != spec.source.identity();
        self.spec = spec;
        self.outdate();
    }

    /// Has every item render again: something its render function read
    /// changed.
    pub(crate) fn outdate(&mut self) {
        self.epoch += 1;
    }

    pub(crate) fn gap(&self) -> u16 {
        self.spec.gap
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = NodeId> {
        self.items.values().map(|item| item.root)
    }

    /// Unmounts the items `keep` rejects.
    fn retain(&mut self, tree: &mut Tree, keep: impl Fn(i64) -> bool) {
        self.items.retain(|&id, item| {
            let kept = keep(id);
            if !kept {
                tree.unmount(item.root);
            }
            kept
        });
    }

    fn check_source(&mut self, tree: &mut Tree) {
        if self.replaced {
            self.retain(tree, |_| false);
            let epoch = self.epoch;
            *self = Self::new(self.spec.clone());
            self.epoch = epoch;
        }
    }

    /// Mounts the item at `index`, or renders it again if it changed.
    fn mount(&mut self, tree: &mut Tree, me: NodeId, index: usize) -> i64 {
        let meta = self.spec.source.meta(index);
        let store = tree.store.clone();
        let render = || {
            let source = &self.spec.source;
            store.readers.render(me, || source.render(index))
        };
        match self.items.get_mut(&meta.id) {
            Some(item) if (item.version, item.epoch) == (meta.version, self.epoch) => {}
            Some(item) => {
                tree.update_item(item.root, render());
                item.version = meta.version;
                item.epoch = self.epoch;
            }
            None => {
                let root = tree.mount_item(me, render());
                self.items.insert(
                    meta.id,
                    Item {
                        root,
                        version: meta.version,
                        epoch: self.epoch,
                        width: None,
                        height: 0,
                        texts: Vec::new(),
                        decor: Vec::new(),
                        waits: false,
                    },
                );
            }
        }
        meta.id
    }

    /// Mounts and measures the item at `index`.
    fn measure(&mut self, tree: &mut Tree, me: NodeId, index: usize) -> &Item {
        let id = self.mount(tree, me, index);
        let item = self.items.get_mut(&id).expect("just mounted");
        if tree.needs_layout(item.root) || item.width != Some(self.width) {
            item.height = tree.layout(item.root, self.width, None);
            item.width = Some(self.width);
            let boxes = tree.text_boxes(item.root);
            (item.texts, item.decor) = (boxes.texts, boxes.decor);
        }
        item
    }

    /// Rows from the top of the item at `index` to the top of the next.
    fn extent(&mut self, tree: &mut Tree, me: NodeId, index: usize) -> i32 {
        let gap = if index + 1 < self.spec.source.len() {
            i32::from(self.spec.gap)
        } else {
            0
        };
        self.measure(tree, me, index).height + gap
    }

    /// The place `rows` above row `row` of `index`, or the very start.
    fn climb(
        &mut self,
        tree: &mut Tree,
        me: NodeId,
        mut index: usize,
        mut row: i32,
        rows: i32,
    ) -> (usize, i32) {
        row -= rows;
        while row < 0 && index > 0 {
            index -= 1;
            row += self.extent(tree, me, index);
        }
        (index, row.max(0))
    }

    /// Lines up items from row `row` of `index` down. Returns the rows they
    /// fill, at most the height of the window.
    fn fill(&mut self, tree: &mut Tree, me: NodeId, index: usize, row: i32) -> i32 {
        self.visible.clear();
        let mut y = -row;
        for index in index..self.spec.source.len() {
            if y >= self.height {
                return self.height + 1;
            }
            let extent = self.extent(tree, me, index);
            if y + extent > 0 {
                let id = self.spec.source.meta(index).id;
                self.visible.push(Visible { id, index, y });
            }
            y += extent;
        }
        y
    }

    /// Carries out requests, places the window and mounts what it shows.
    pub(crate) fn window(&mut self, tree: &mut Tree, me: NodeId, width: i32, height: i32) {
        self.check_source(tree);
        self.inline = false;
        let bar = usize::from(self.spec.scrollbar);
        let width = (width.max(0) as usize).saturating_sub(bar);
        let resized = std::mem::replace(&mut self.width, width) != width;
        self.height = height;
        if resized
            && matches!(self.position, Position::At { .. })
            && let Some((id, row)) = self.pinned_row(tree, me)
        {
            self.position = Position::At { id, row };
        }
        // What the pointer is on stays there while the button is down.
        if self.is_text_held()
            && self.position == Position::End
            && let Some(top) = self.visible.first()
        {
            self.position = Position::At {
                id: top.id,
                row: -top.y,
            };
        }
        self.serve();
        self.reveal(tree, me);

        let count = self.spec.source.len();
        let (index, row) = match self.position {
            Position::End => self.climb(tree, me, count, 0, height),
            Position::At { id, row } => match self.spec.source.position(id) {
                Ok(index) => self.climb(tree, me, index, row, 0),
                Err(index) => (index, 0),
            },
        };
        let filled = self.fill(tree, me, index, row);
        if filled < height && self.position != Position::End {
            let (index, row) = self.climb(tree, me, count, 0, height);
            self.fill(tree, me, index, row);
        }
        let top = self.visible.first().map(|top| (top.id, -top.y));
        self.position = match top {
            Some((id, row)) if filled > height => Position::At { id, row },
            _ => Position::End,
        };
        self.pin = top.and_then(|(id, row)| self.find_pin(tree, me, id, row));

        let source = self.spec.source.clone();
        let kept = match (self.visible.first(), self.visible.last()) {
            (Some(first), Some(last)) => first.index.saturating_sub(KEPT)..last.index + KEPT + 1,
            _ => 0..0,
        };
        self.retain(tree, |id| {
            source.position(id).is_ok_and(|index| kept.contains(&index))
        });
        if let Some((x, y)) = self.following.take() {
            self.extend(tree, x, y);
        }
        self.publish();
    }

    fn publish(&self) {
        if let Some(handle) = self.spec.handle {
            let first = self.visible.first().filter(|_| !self.inline);
            handle.publish(ListInfo {
                at_end: self.position == Position::End,
                first: first.map(|top| ItemId(top.id)),
                selection: self.selection_stage(),
                search: self.search.as_ref().map(Search::info),
            });
        }
    }

    /// Pins the first text shown when row `row` of an item is on top.
    fn find_pin(&mut self, tree: &mut Tree, me: NodeId, item: i64, row: i32) -> Option<Pin> {
        // While nothing else moves the window, the pin stays the same through
        // any number of widths; taking a new one each time would drift.
        if let Some(pin) = self.pin
            && self.pinned_row(tree, me) == Some((item, row))
        {
            return Some(pin);
        }
        let texts = &self.items.get(&item)?.texts;
        let (ordinal, text) = texts
            .iter()
            .enumerate()
            .find(|(_, text)| text.rect.y1 > row)?;
        let (lines, _) = tree.text_mut(text.node).lines(text.rect.width());
        let line = (row - text.rect.y0).max(0);
        Some(Pin {
            item,
            text: ordinal as u32,
            offset: lines.rows.get(line as usize)?.range().start,
            y: text.rect.y0 + line - row,
        })
    }

    /// The item and its row that belong on top for the pin to be in place.
    fn pinned_row(&mut self, tree: &mut Tree, me: NodeId) -> Option<(i64, i32)> {
        let pin = self.pin?;
        let index = self.spec.source.position(pin.item).ok()?;
        let row = self.row_of(tree, me, index, pin.text, pin.offset)?;
        Some((pin.item, row - pin.y))
    }

    /// The row of an item that shows byte `offset` of one of its texts.
    fn row_of(
        &mut self,
        tree: &mut Tree,
        me: NodeId,
        index: usize,
        ordinal: u32,
        offset: usize,
    ) -> Option<i32> {
        let text = self.measure(tree, me, index).texts.get(ordinal as usize)?;
        let (lines, _) = tree.text_mut(text.node).lines(text.rect.width());
        Some(text.rect.y0 + lines.row_of(offset) as i32)
    }

    fn serve(&mut self) {
        let requests = self
            .spec
            .handle
            .and_then(|handle| handle.0.resolve())
            .map(|slot| std::mem::take(&mut slot.value.borrow_mut().requests))
            .unwrap_or_default();
        for request in requests {
            match request {
                // The terminal scrolls its history itself.
                Request::Scroll(_)
                | Request::Pages(_)
                | Request::Start
                | Request::End
                | Request::Item(_)
                    if self.inline => {}
                Request::Scroll(rows) => self.scroll(rows),
                Request::Pages(pages) => {
                    self.scroll(((self.height - 2).max(1) as f32 * pages) as i32);
                }
                Request::Start => {
                    if self.spec.source.len() > 0 {
                        self.go_to(self.spec.source.meta(0).id, 0);
                    }
                }
                Request::Item(ItemId(id)) => {
                    if self.spec.source.position(id).is_ok() {
                        self.go_to(id, 0);
                    }
                }
                Request::End => {
                    self.position = Position::End;
                    if let Some(held) = &mut self.held {
                        held.follows = true;
                    }
                }
                Request::Search(query) => self.start_search(query),
                Request::Match(toward) => {
                    if let Some(search) = &mut self.search {
                        search.want(toward);
                    }
                }
                Request::Copy => self.start_copy(CopyTo::Clipboard),
                Request::ClearSelection => self.deselect(),
            }
        }
    }

    /// Moves the window; what it shows is worked out by [`Self::window`].
    pub(crate) fn scroll(&mut self, rows: i32) {
        let from = match self.position {
            Position::At { id, row } => Some((id, row)),
            Position::End if rows >= 0 => None,
            Position::End => self.visible.first().map(|top| (top.id, -top.y)),
        };
        if let Some((id, row)) = from {
            self.go_to(id, row.saturating_add(rows));
        }
    }

    fn go_to(&mut self, id: i64, row: i32) {
        self.position = Position::At { id, row };
        if let Some(held) = &mut self.held {
            held.follows = false;
        }
    }

    // Inline mode

    /// Mounts the items that may still change into the list's own layout.
    pub(crate) fn show_live(&mut self, tree: &mut Tree, me: NodeId) {
        self.check_source(tree);
        self.inline = true;
        self.held = None;
        self.serve();
        if let Some((id, _)) = &self.begun
            && self.spec.source.position(*id).is_err()
        {
            // Taken out; what is in the history stays there.
            self.written = Some(*id);
            self.begun = None;
        }
        let live = self.first_live();
        self.live.clear();
        for index in live..self.spec.source.len() {
            let id = self.mount(tree, me, index);
            let item = self.items.get_mut(&id).expect("just mounted");
            item.width = None;
            self.live.push(item.root);
        }
        tree.set_live_items(me, &self.live, self.spec.gap);
        self.publish();
    }

    /// Once the live items are laid out, hides the rows of the first one that
    /// belong in the history. Returns whether that asks for another layout.
    pub(crate) fn hide_sealed(&mut self, tree: &mut Tree) -> bool {
        let Some(&first) = self.live.first() else {
            return false;
        };
        let hidden = self.sealed_part(tree).map_or(0, |(_, rows)| rows);
        let follows = self.has_history || self.unwritten().start < self.first_live();
        let lead = match hidden {
            0 if follows => i32::from(self.spec.gap),
            _ => -hidden,
        };
        tree.set_lead(first, lead)
    }

    /// How far the first live item is final, and how many rows that is. Never
    /// less than what is in the history.
    fn sealed_part(&self, tree: &mut Tree) -> Option<(Place, i32)> {
        let root = *self.live.first()?;
        let id = self.spec.source.meta(self.first_live()).id;
        let begun = self.begun_part(tree, id, root);
        let reached = begun.as_ref().map_or(0, |part| part.1);
        tree.sealed_place(root)
            .and_then(|place| Some((tree.rows_above(root, &place)?, place)))
            .filter(|&(rows, _)| rows > reached && tree.prepare(root, rows))
            .map(|(rows, place)| (place, rows))
            .or(begun)
    }

    /// The part of an item that is in the history already.
    fn begun_part(&self, tree: &mut Tree, id: i64, root: NodeId) -> Option<(Place, i32)> {
        let (begun, place) = self.begun.as_ref()?;
        let rows = (*begun == id).then(|| tree.rows_above(root, place))??;
        Some((place.clone(), rows))
    }

    /// Items not in the terminal's history yet.
    fn unwritten(&self) -> Range<usize> {
        let start = self.written.map_or(0, |id| {
            let source = &self.spec.source;
            source.position(id).map_or_else(|next| next, |at| at + 1)
        });
        start..self.spec.source.len()
    }

    /// The first item to show below the history: one that may still change,
    /// or waits for its pictures or colors.
    fn first_live(&self) -> usize {
        let waits = |id| self.items.get(&id).is_some_and(|item| item.waits);
        self.first_unwritten(|index| {
            let meta = self.spec.source.meta(index);
            !meta.sealed || waits(meta.id)
        })
    }

    fn first_unwritten(&self, is_it: impl Fn(usize) -> bool) -> usize {
        let mut unwritten = self.unwritten();
        let end = unwritten.end;
        unwritten.find(|&index| is_it(index)).unwrap_or(end)
    }

    /// Once the live items are laid out, finds out which of the final ones
    /// can go to the history. What is there never changes again, so an item
    /// is live until its pictures and colors are there. The first time, only about
    /// the last `limit` rows go there. Returns whether other items are live
    /// than before.
    pub(crate) fn find_final(&mut self, tree: &mut Tree, me: NodeId, limit: usize) -> bool {
        self.width = tree.rect(me).width() as usize;
        let live = self.first_live();
        let end = self.first_unwritten(|index| !self.spec.source.meta(index).sealed);
        let lay_out = |list: &mut Self, tree: &mut Tree, index| {
            if index < live {
                let item = list.measure(tree, me, index);
                (item.root, item.height)
            } else {
                // Laid out among the others.
                let root = list.live[index - live];
                (root, tree.rect(root).height())
            }
        };
        if self.written.is_none() && self.begun.is_none() {
            let first = self.unwritten().start;
            let (mut start, mut rows) = (end, 0);
            while start > first && rows < limit {
                start -= 1;
                rows += lay_out(self, tree, start).1 as usize + usize::from(self.spec.gap);
            }
            if start > first {
                self.written = Some(self.spec.source.meta(start - 1).id);
                self.skipped = Some(start - first);
            }
        }
        for index in self.unwritten().start..end {
            let (root, height) = lay_out(self, tree, index);
            let id = self.spec.source.meta(index).id;
            let item = self.items.get_mut(&id).expect("laid out");
            item.waits = !tree.prepare(root, height);
        }
        self.first_live() != live
    }

    /// Draws what is final and not in the terminal's history yet.
    pub(crate) fn draw_final(
        &mut self,
        tree: &mut Tree,
        me: NodeId,
        pool: &mut Pool,
        columns: usize,
    ) -> Vec<Buffer> {
        let (start, end) = (self.unwritten().start, self.first_live());
        let hosts: Vec<_> = tree.ancestors(me).collect();
        let x = hosts
            .into_iter()
            .filter(|&id| tree.is_host(id))
            .map(|id| tree.rect(id).x0)
            .sum();
        let gap = i32::from(self.spec.gap);
        let mut follows = self.has_history;
        let mut drawn = Vec::with_capacity(end - start);
        let mut draw = |tree: &mut Tree, root, rows: Range<i32>| {
            // The rest of an item goes right below its beginning.
            let lead = if follows && rows.start == 0 { gap } else { 0 };
            let mut buffer = Buffer::new(columns, (lead + rows.end - rows.start) as usize);
            let (bounds, origin) = (buffer.bounds(), (x, lead - rows.start));
            let mut painter = Painter::new(tree, pool, &mut buffer);
            painter.for_history = true;
            painter.root(root, origin, bounds, &[]);
            drawn.push(buffer);
            follows = true;
        };
        if let Some(count) = self.skipped.take()
            && let Some(render) = &self.spec.omitted
        {
            let root = tree.mount_item(me, render(count));
            let height = tree.layout(root, self.width, None);
            draw(tree, root, 0..height);
            tree.unmount(root);
        }
        for index in start..end {
            let id = self.spec.source.meta(index).id;
            let item = self.measure(tree, me, index);
            let (root, height) = (item.root, item.height);
            let begun = self.begun_part(tree, id, root).map_or(0, |part| part.1);
            draw(tree, root, begun..height);
            self.written = Some(id);
            self.begun = None;
        }
        if let Some(&root) = self.live.first()
            && let Some((place, rows)) = self.sealed_part(tree)
        {
            let id = self.spec.source.meta(end).id;
            let begun = self.begun_part(tree, id, root).map_or(0, |part| part.1);
            if rows > begun {
                draw(tree, root, begun..rows);
                self.begun = Some((id, place));
            }
        }
        self.has_history = follows;
        let live = self.first_live();
        let source = self.spec.source.clone();
        self.retain(tree, |id| source.position(id).is_ok_and(|at| at >= live));
        self.publish();
        drawn
    }

    // Drawing

    pub(crate) fn paint(&mut self, painter: &mut Painter, rect: Rect, seen: Rect) {
        self.rect = rect;
        if painter.tree.store.screen.mode() == Mode::Inline {
            for &root in &self.live {
                let local = painter.tree.rect(root);
                let origin = (rect.x0 + local.x0, rect.y0 + local.y0);
                painter.root(root, origin, seen, &[]);
            }
            return;
        }
        let window = Rect {
            x1: rect.x0 + self.width as i32,
            ..rect
        };
        for visible in &self.visible {
            let marks = self.marks(painter.tree, visible.id);
            let origin = (rect.x0, rect.y0 + visible.y);
            let root = self.items[&visible.id].root;
            painter.root(root, origin, window.intersect(seen), &marks);
        }
        if self.spec.scrollbar {
            self.paint_scrollbar(painter, rect, seen);
        }
    }

    /// The bar measures in items: rows are not known for those never shown.
    fn paint_scrollbar(&self, painter: &mut Painter, rect: Rect, seen: Rect) {
        let (Some(first), Some(last)) = (self.visible.first(), self.visible.last()) else {
            return;
        };
        let count = self.spec.source.len() as f32;
        let part = |visible: &Visible, y: i32| {
            let height = self.items[&visible.id].height.max(1) as f32;
            let inside = ((y - visible.y) as f32 / height).clamp(0.0, 1.0);
            (visible.index as f32 + inside) / count
        };
        let (start, end) = (part(first, 0), part(last, self.height));
        if start <= 0.0 && end >= 1.0 {
            return;
        }
        let rows = self.height as f32;
        let size = ((rows * (end - start)).round() as i32).clamp(1, self.height);
        let free = self.height - size;
        let top = match self.position {
            Position::End => free,
            _ => ((rows * start).round() as i32).min((free - 1).max(0)),
        };
        for y in top..top + size {
            let at = (rect.x1 - 1, rect.y0 + y);
            painter.glyph(at, SCROLLBAR, &Style::new().dim(), seen);
        }
    }

    fn marks(&self, tree: &Tree, id: i64) -> Vec<Mark> {
        let mut marks = Vec::new();
        let texts = &self.items[&id].texts;
        if let Some(selection) = &self.selection {
            let (first, last) = selection.items();
            if (first..=last).contains(&id) {
                marks.extend(texts.iter().enumerate().filter_map(|(ordinal, text)| {
                    let content = tree.text(text.node).content();
                    let range = selection.slice(id, ordinal as u32, content)?;
                    Some(Mark {
                        text: ordinal as u32,
                        range,
                        style: self.spec.selection.clone(),
                    })
                }));
            }
        }
        // Matches stay visible inside the selection.
        if let Some(search) = &self.search {
            for (index, hit) in search.hits(id).iter().enumerate() {
                let Some(text) = texts.get(hit.text as usize) else {
                    continue;
                };
                let content = tree.text(text.node).content();
                let floor = |offset| super::text::floor_offset(content, offset);
                marks.push(Mark {
                    text: hit.text,
                    range: floor(hit.range.start)..floor(hit.range.end),
                    style: if search.is_current(id, index) {
                        self.spec.current_match.clone()
                    } else {
                        self.spec.matches.clone()
                    },
                });
            }
        }
        marks
    }

    // Selection

    /// The text at a place on the screen, or the nearest one above it.
    fn point_at(&self, tree: &mut Tree, x: i32, y: i32) -> Option<Point> {
        let x = x - self.rect.x0;
        let y = (y - self.rect.y0).clamp(0, (self.height - 1).max(0));
        let visible = self.visible.iter().rev().find(|item| item.y <= y)?;
        let y = y - visible.y;
        let texts = &self.items.get(&visible.id)?.texts;
        let on_row = |text: &&TextBox| (text.rect.y0..text.rect.y1).contains(&y);
        let beside = texts
            .iter()
            .filter(on_row)
            .rfind(|text| text.rect.x0 <= x)
            .or_else(|| texts.iter().find(on_row));
        let above = || {
            texts
                .iter()
                .filter(|text| text.rect.y1 <= y)
                .max_by_key(|text| text.rect.y1)
        };
        let point = |text: u32, range| Point {
            item: visible.id,
            text,
            range,
        };
        let Some(text) = beside.or_else(above) else {
            return Some(point(0, 0..0));
        };
        let node = tree.text_mut(text.node);
        let ordinal = node.ordinal.unwrap_or(0);
        let (lines, content) = node.lines(text.rect.width());
        Some(if y < text.rect.y1 {
            let row = (y - text.rect.y0) as usize;
            let column = (x - text.rect.x0).max(0) as usize;
            point(ordinal, lines.cluster_at(content, row, column))
        } else {
            point(ordinal, content.len()..content.len())
        })
    }

    fn widen(&self, tree: &Tree, mut point: Point, unit: Unit) -> Point {
        let text = self
            .items
            .get(&point.item)
            .and_then(|item| item.texts.get(point.text as usize));
        if let Some(text) = text {
            let content = tree.text(text.node).content();
            match unit {
                Unit::Cell => {}
                Unit::Word => point.range = word_around(content, point.range.start),
                Unit::Line => point.range = line_around(content, point.range.start),
            }
        }
        point
    }

    /// A press at a place on the screen; `clicks` counts quick repeats.
    pub(crate) fn press(&mut self, tree: &mut Tree, x: i32, y: i32, clicks: u32) {
        let mut held = Held {
            grip: Grip::Scrollbar,
            follows: false,
        };
        if self.spec.scrollbar && x == self.rect.x1 - 1 {
            self.jump(y);
            self.held = Some(held);
            return;
        }
        self.deselect();
        let mut start = self.point_at(tree, x, y);
        let unit = match clicks {
            1 => None,
            2 => Some(Unit::Word),
            _ => Some(Unit::Line),
        };
        if let Some(unit) = unit
            && let Some(point) = start.take()
        {
            let point = self.widen(tree, point, unit);
            self.selection = Some(Selection {
                unit,
                anchor: point.clone(),
                head: point,
            });
        }
        held.grip = Grip::Text(start);
        held.follows = self.position == Position::End;
        self.held = Some(held);
    }

    /// The pointer moved with the button held, or the window under it.
    pub(crate) fn extend(&mut self, tree: &mut Tree, x: i32, y: i32) {
        let start = match &mut self.held {
            Some(held) => match &mut held.grip {
                Grip::Text(start) => start.take(),
                Grip::Scrollbar => return self.jump(y),
            },
            None => return,
        };
        let Some(head) = self.point_at(tree, x, y) else {
            return;
        };
        let head = match &self.selection {
            Some(selection) => self.widen(tree, head, selection.unit),
            None => head,
        };
        match &mut self.selection {
            Some(selection) => selection.head = head,
            None => {
                self.selection = start.map(|anchor| Selection {
                    unit: Unit::Cell,
                    anchor,
                    head,
                });
            }
        }
    }

    /// The button went up: the selection, if there is one, is complete.
    pub(crate) fn release(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if held.follows {
            self.position = Position::End;
        }
        if matches!(held.grip, Grip::Text(_)) && self.spec.on_select.is_some() {
            self.start_copy(CopyTo::Handler);
        }
    }

    pub(crate) fn deselect(&mut self) {
        self.selection = None;
        self.copying = None;
    }

    fn is_text_held(&self) -> bool {
        matches!(&self.held, Some(held) if matches!(held.grip, Grip::Text(_)))
    }

    fn selection_stage(&self) -> SelectionStage {
        if self.selection.as_ref().is_none_or(Selection::is_empty) {
            SelectionStage::None
        } else if self.is_text_held() {
            SelectionStage::Dragging
        } else if self.copying.is_some() {
            SelectionStage::Collecting
        } else {
            SelectionStage::Done
        }
    }

    /// How a drag at row `y` of the screen moves the window. The first and
    /// the last row of the screen stand for all beyond: the pointer gets no
    /// further.
    pub(crate) fn pull(&self, y: i32, screen: i32) -> Option<Pull> {
        if !self.is_text_held() {
            return None;
        }
        let Rect { y0, y1, .. } = self.rect;
        if y < y0 {
            Some(Pull::Beyond((y - y0).max(-5)))
        } else if y >= y1 {
            Some(Pull::Beyond((y - y1 + 1).min(5)))
        } else if y == 0 {
            Some(Pull::Edge(-1))
        } else if y == screen - 1 {
            Some(Pull::Edge(1))
        } else {
            None
        }
    }

    /// Takes the selection along to the pointer once the window has moved.
    pub(crate) fn follow(&mut self, x: i32, y: i32) {
        self.following = Some((x, y));
    }

    /// Moves the window to where row `y` of the screen is on the scrollbar.
    fn jump(&mut self, y: i32) {
        let count = self.spec.source.len();
        let y = (y - self.rect.y0).clamp(0, (self.height - 1).max(0));
        self.position = if y + 1 >= self.height || count == 0 {
            Position::End
        } else {
            let index = y as usize * count / self.height as usize;
            Position::At {
                id: self.spec.source.meta(index).id,
                row: 0,
            }
        };
    }

    // Copying

    fn start_copy(&mut self, to: CopyTo) {
        let selection = self.selection.clone().filter(|s| !s.is_empty());
        self.copying = selection.map(|selection| Copying::new(selection, to));
    }

    pub(crate) fn is_copying(&self) -> bool {
        self.copying.is_some()
    }

    /// Collects a bit more of the text to copy. Returns what to call with it
    /// once it is complete.
    pub(crate) fn copy_step(
        &mut self,
        tree: &mut Tree,
        me: NodeId,
    ) -> Option<(SelectHandler, String)> {
        let mut copying = self.copying.take()?;
        let source = self.spec.source.clone();
        let place = |id| source.position(id).unwrap_or_else(|next| next);
        let end = place(copying.selection.items().1 + 1);
        for index in place(copying.next)..end {
            let id = source.meta(index).id;
            // Inline, a mounted item is part of the list's own layout.
            let live = self.inline.then(|| self.items.remove(&id)).flatten();
            let is_mounted = self.items.contains_key(&id);
            let extent = self.extent(tree, me, index);
            let item = &self.items[&id];
            for (ordinal, text) in item.texts.iter().enumerate() {
                let content = tree.text(text.node);
                let range = (copying.selection).slice(id, ordinal as u32, content.content());
                if let Some(range) = range {
                    copying.push(text.rect, &item.decor, &content.copied(range));
                }
            }
            if !is_mounted && let Some(item) = self.items.remove(&id) {
                tree.unmount(item.root);
            }
            self.items.extend(live.map(|live| (id, live)));
            if copying.end_item(id, extent) && index + 1 < end {
                self.copying = Some(copying);
                return None;
            }
        }
        tree.store.mark_stale();
        let to = copying.to;
        let text = Some(copying.finish()).filter(|text| !text.is_empty())?;
        match to {
            CopyTo::Handler => Some((self.spec.on_select.clone()?, text)),
            CopyTo::Clipboard => {
                tree.store.screen.copy(text);
                None
            }
        }
    }

    // Search

    fn start_search(&mut self, query: String) {
        if query.is_empty() {
            self.search = None;
            self.reveal = None;
            return;
        }
        if self.search.as_ref().is_some_and(|s| s.query == query) {
            return;
        }
        let source = &self.spec.source;
        let from = match (&self.search, self.visible.last()) {
            (Some(search), _) => search.origin(),
            (None, Some(item)) => item.id,
            // Nothing was shown yet.
            (None, None) => source.len().checked_sub(1).map_or(0, |i| source.meta(i).id),
        };
        self.search = Some(Search::new(query, from, source.revision()));
    }

    /// Whether a search has items to look at.
    pub(crate) fn is_searching(&self) -> bool {
        let source = &*self.spec.source;
        let search = self.search.as_ref();
        search.is_some_and(|search| !search.is_done() || search.is_behind(source))
    }

    /// Searches a bit further.
    pub(crate) fn search_step(&mut self, tree: &mut Tree) {
        if !self.is_searching() {
            return;
        }
        let source = self.spec.source.clone();
        let Some(search) = &mut self.search else {
            return;
        };
        let store = tree.store.clone();
        let found = search.step(&*source, |index| {
            let mut texts: Vec<Text> = Vec::new();
            loose_texts(&store, source.render(index), &mut texts);
            texts
        });
        if found.is_some() {
            self.reveal = found;
        }
        tree.store.mark_stale();
    }

    /// Brings the current match into view, in the middle if it was not there.
    fn reveal(&mut self, tree: &mut Tree, me: NodeId) {
        let Some((id, hit)) = self.reveal.take() else {
            return;
        };
        let Ok(index) = self.spec.source.position(id) else {
            return;
        };
        let Some(row) = self.row_of(tree, me, index, hit.text, hit.range.start) else {
            return;
        };
        let seen = self
            .visible
            .iter()
            .any(|item| item.id == id && (0..self.height).contains(&(item.y + row)));
        if !seen {
            let row = row - self.height / 2;
            self.position = Position::At { id, row };
        }
    }
}
