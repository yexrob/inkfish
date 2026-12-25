//! Runs an interface one step at a time: input, updates, then a frame.

use std::rc::Rc;
use std::time::Duration;

use crate::cell::{Buffer, Pool};
use crate::element::Element;
use crate::event::{Code, Handled, KeyPress};
use crate::handle::ExitResult;
use crate::input::keypress::parse_keypress;
use crate::input::parser::{InputEvent, InputParser};
use crate::input::{MouseButton, MouseEvent, MouseKind};
use crate::list::Pull;
use crate::paint::{Painter, Target};
use crate::screen::{Mode, Output};
use crate::state::Store;
use crate::terminal::Terminal;
use crate::tree::{Kind, NodeId, Tree};
use crate::{ColorLevel, Error};

/// A lone escape byte is the Escape key once nothing follows it this long.
const ESCAPE_DELAY: Duration = Duration::from_millis(20);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Between scroll steps while the pointer drags outside a list.
const DRAG_SCROLL: Duration = Duration::from_millis(50);
/// How long the pointer is held at the edge of the screen before that scrolls.
/// Text there can be selected too.
const EDGE_DELAY: Duration = Duration::from_millis(300);
const WHEEL_ROWS: i32 = 3;
/// People who saw a question come up have stopped typing for this long.
const CALM: Duration = Duration::from_millis(500);

/// How to run an app.
#[derive(Clone, Debug)]
pub struct Options {
    /// How the interface is shown at first.
    pub mode: Mode,
    /// The most frames drawn per second.
    pub max_fps: u32,
    /// Ends the app when Ctrl+C reaches no handler that uses it up.
    pub exit_on_ctrl_c: bool,
    /// About how many rows of a long list go to the terminal's history when
    /// the app starts inline.
    pub history_rows: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Inline,
            max_fps: 60,
            exit_on_ctrl_c: true,
            history_rows: 1000,
        }
    }
}

/// When to call [`App::step`] again, unless input or an update comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Wait,
    At(Duration),
    Exit,
}

struct Press {
    at: (i32, i32),
    time: Duration,
    clicks: u32,
    moved: bool,
    /// The button is still down.
    held: bool,
    list: Option<NodeId>,
    drag_scroll: Option<DragScroll>,
}

/// The pointer is held where it scrolls the list.
struct DragScroll {
    pull: Pull,
    /// Where the pointer is.
    at: (i32, i32),
    since: Duration,
    /// When to scroll next.
    due: Duration,
}

/// A guarded view that has the focus.
struct Guard {
    view: NodeId,
    /// When it came up, or the last key was held back from it.
    since: Duration,
    is_up: bool,
}

pub(crate) struct App {
    // Dropped before the store its handles point into.
    tree: Tree,
    store: Rc<Store>,
    terminal: Box<dyn Terminal>,
    options: Options,
    level: ColorLevel,
    output: Output,
    pool: Pool,
    /// The mode the terminal is in.
    mode: Mode,
    /// The size the last frame was drawn for.
    drawn_size: (u16, u16),
    targets: Vec<Target>,
    parser: InputParser,
    escape_at: Option<Duration>,
    press: Option<Press>,
    guard: Option<Guard>,
    framed_at: Option<Duration>,
    /// When the size changed, until a frame has been drawn for it.
    resized_at: Option<Duration>,
    /// The terminal belongs to something else.
    suspended: bool,
    failure: Option<std::io::Error>,
}

impl App {
    pub(crate) fn new(
        root: Element,
        mut terminal: Box<dyn Terminal>,
        level: ColorLevel,
        options: Options,
    ) -> Self {
        let size = known_size(&*terminal);
        let store = Store::new(options.mode, size);
        terminal.set_raw_mode(true);
        store.gallery.borrow_mut().configure(&*terminal, level);
        let mut app = Self {
            tree: Tree::new(store.clone(), root),
            store,
            terminal,
            level,
            output: Output::default(),
            pool: Pool::default(),
            mode: Mode::Inline,
            drawn_size: size,
            targets: Vec::new(),
            parser: InputParser::default(),
            escape_at: None,
            press: None,
            guard: None,
            framed_at: None,
            resized_at: None,
            suspended: false,
            failure: None,
            options,
        };
        app.write(b"\x1b[?2004h".to_vec());
        app
    }

    pub(crate) fn queue(&self) -> &std::sync::Arc<crate::handle::UpdateQueue> {
        &self.store.queue
    }

    /// Whether writing to the terminal went wrong; [`Self::finish`] tells how.
    pub(crate) fn has_failed(&mut self) -> bool {
        if self.failure.is_none() {
            self.failure = self.terminal.take_error();
        }
        self.failure.is_some()
    }

    /// Hands out what is to run while the app is off the terminal, which it
    /// is until [`Self::resume`].
    pub(crate) fn take_suspension(&mut self) -> Option<Box<dyn FnOnce() + Send>> {
        // An answer of the terminal would go to whoever has it then.
        if self.store.queue.has_exit() || self.answer_due().is_some() {
            return None;
        }
        let callback = self.store.queue.take_suspension()?;
        self.suspend();
        Some(callback)
    }

    // Input

    pub(crate) fn input(&mut self, bytes: &[u8], now: Duration) {
        for event in self.parser.push(bytes) {
            self.see_guard(now, false);
            match event {
                InputEvent::Text(text) if self.is_answer(&text) => {}
                InputEvent::Text(text) => self.key_bytes(&text, now),
                InputEvent::Paste(text) => self.paste(&text, now),
                InputEvent::Mouse(event) => self.mouse(event, now),
                InputEvent::StringSequence(text) => {
                    self.is_answer(&text);
                }
            }
            // The next event meets what this one changed.
            self.tree.commit();
            self.see_guard(now, true);
        }
        self.escape_at = self
            .parser
            .has_pending_escape()
            .then_some(now + ESCAPE_DELAY);
    }

    /// Takes note of what the terminal answers to [`Self::ask`].
    fn is_answer(&self, text: &str) -> bool {
        let is_answer = self.store.gallery.borrow_mut().answer(text);
        if is_answer {
            self.store.mark_stale();
        }
        is_answer
    }

    /// Takes note of a guarded view that came to have the focus. It lets
    /// everything through if that is what a key or a click did.
    fn see_guard(&mut self, now: Duration, by_input: bool) {
        let view = self.tree.guard();
        if view != self.guard.as_ref().map(|guard| guard.view) {
            self.guard = view.map(|view| Guard {
                view,
                since: now,
                is_up: !by_input,
            });
        }
    }

    /// The view that a key pressed now must not reach.
    fn guarded(&mut self, now: Duration) -> Option<NodeId> {
        let guard = self.guard.as_mut().filter(|guard| guard.is_up)?;
        guard.is_up = now < guard.since + CALM;
        guard.since = now;
        guard.is_up.then_some(guard.view)
    }

    fn key_bytes(&mut self, bytes: &str, now: Duration) {
        let Some(key) = KeyPress::from_parsed(parse_keypress(bytes)) else {
            return;
        };
        let guarded = self.guarded(now);
        let handled = self.bubble(guarded, |look| look.on_key.as_ref().map(|f| f(&key)));
        if !handled && self.options.exit_on_ctrl_c && key.is("ctrl+c") {
            self.store.queue.request_exit(Ok(None));
        } else if !handled && key.is("ctrl+z") {
            // Where there is job control, this comes back as a stop.
            self.terminal.stop_process();
        }
    }

    fn paste(&mut self, text: &str, now: Duration) {
        // Terminals send a line break as the Enter key does.
        let text = &*text.replace("\r\n", "\n").replace('\r', "\n");
        let guarded = self.guarded(now);
        let handled = self.bubble(guarded, |look| look.on_paste.as_ref().map(|f| f(text)));
        if !handled {
            let key = KeyPress {
                code: Code::Text(text.to_owned()),
                ctrl: false,
                alt: false,
                shift: false,
            };
            self.bubble(guarded, |look| look.on_key.as_ref().map(|f| f(&key)));
        }
    }

    /// Offers an event to the focused view and then those around it, or only
    /// to those around the `guarded` one.
    fn bubble(
        &self,
        guarded: Option<NodeId>,
        offer: impl Fn(&super::element::Look) -> Option<Handled>,
    ) -> bool {
        let Some(focused) = self.tree.focused() else {
            return false;
        };
        self.tree
            .ancestors(guarded.unwrap_or(focused))
            .skip(usize::from(guarded.is_some()))
            .filter_map(|id| self.tree.look(id))
            .any(|look| offer(look) == Some(Handled::Yes))
    }

    fn mouse(&mut self, event: MouseEvent, now: Duration) {
        if self.mode != Mode::Fullscreen {
            return;
        }
        let at = (event.x, event.y);
        match event.kind {
            MouseKind::WheelUp => self.wheel(at, -WHEEL_ROWS),
            MouseKind::WheelDown => self.wheel(at, WHEEL_ROWS),
            MouseKind::Press(MouseButton::Left) => self.pressed(at, now),
            MouseKind::Drag(MouseButton::Left) => self.dragged(at, now),
            MouseKind::Release(_) => self.released(),
            _ => {}
        }
    }

    /// The topmost node at a place, and the list it is or belongs to.
    fn target(&self, (x, y): (i32, i32)) -> (Option<&Target>, Option<NodeId>) {
        let mut targets = self.targets.iter().rev();
        let target = targets.find(|target| target.rect.contains(x, y));
        let list = target.and_then(|target| {
            self.tree
                .ancestors(target.node)
                .find(|&id| matches!(self.tree.node(id).kind, Kind::List(_)))
        });
        (target, list)
    }

    /// Lets a list work on the tree it is part of, if it is still there.
    fn with_list<R>(
        &mut self,
        id: NodeId,
        f: impl FnOnce(&mut super::list::ListNode, &mut Tree) -> R,
    ) -> Option<R> {
        if !self.tree.lists.contains(&id) {
            return None;
        }
        let mut list = self.tree.take_list(id);
        let result = f(&mut list, &mut self.tree);
        self.tree.put_list(id, list);
        self.store.mark_stale();
        Some(result)
    }

    fn each_list(&mut self, mut f: impl FnMut(&mut super::list::ListNode, &mut Tree, NodeId)) {
        for id in self.tree.lists.clone() {
            let mut list = self.tree.take_list(id);
            f(&mut list, &mut self.tree, id);
            self.tree.put_list(id, list);
        }
    }

    fn wheel(&mut self, at: (i32, i32), rows: i32) {
        let held = self.press.as_mut().filter(|press| press.held);
        let dragged = held.and_then(|press| {
            press.moved = true;
            press.list
        });
        let (target, list) = self.target(at);
        let node = target.map(|target| target.node);
        if dragged.is_none() && node.is_some_and(|node| self.wheel_inside(node, rows)) {
            return;
        }
        // Away from any list, the wheel means the only one there is.
        let list = dragged.or(list).or(match *self.tree.lists {
            [list] => Some(list),
            _ => None,
        });
        if let Some(list) = list {
            self.with_list(list, |list, _| {
                list.scroll(rows);
                if dragged.is_some() {
                    list.follow(at.0, at.1);
                }
            });
        }
    }

    /// Lets a view that scrolls by itself have the wheel.
    fn wheel_inside(&mut self, node: NodeId, rows: i32) -> bool {
        let views: Vec<_> = self.tree.ancestors(node).collect();
        views.into_iter().any(|view| {
            let handler = self.tree.look(view).and_then(|look| look.on_wheel.clone());
            let Some(handler) = handler else {
                return false;
            };
            let row = self.tree.scroll_by(view, rows);
            row.map(|row| handler(row)).is_some()
        })
    }

    fn pressed(&mut self, at: (i32, i32), now: Duration) {
        let clicks = match &self.press {
            Some(last) if last.at == at && now < last.time + DOUBLE_CLICK => last.clicks % 3 + 1,
            _ => 1,
        };
        let list = self.target(at).1;
        for other in self.tree.lists.clone() {
            self.with_list(other, |node, tree| {
                if Some(other) == list {
                    node.press(tree, at.0, at.1, clicks);
                } else {
                    node.deselect();
                }
            });
        }
        self.press = Some(Press {
            at,
            time: now,
            clicks,
            moved: false,
            held: true,
            list,
            drag_scroll: None,
        });
    }

    fn dragged(&mut self, at: (i32, i32), now: Duration) {
        let Some(press) = self.press.as_mut().filter(|press| press.held) else {
            return;
        };
        if press.at == at && !press.moved {
            return;
        }
        press.moved = true;
        let started_on = press.at.1;
        let Some(list) = press.list else {
            return;
        };
        let screen = self.size().1 as i32;
        let pull = self.with_list(list, |list, tree| {
            list.extend(tree, at.0, at.1);
            list.pull(at.1, screen)
        });
        let Some(press) = &mut self.press else {
            return;
        };
        let previous = press.drag_scroll.take();
        press.drag_scroll = pull.flatten().and_then(|pull| {
            let delay = match pull {
                // Selecting on that row, not on the way out.
                Pull::Edge(_) if started_on == at.1 => return None,
                Pull::Edge(_) => EDGE_DELAY,
                Pull::Beyond(_) => Duration::ZERO,
            };
            let (since, due) = match previous {
                Some(scroll) => (scroll.since, scroll.due),
                None => (now, now + delay),
            };
            Some(DragScroll {
                pull,
                at,
                since,
                due,
            })
        });
    }

    /// Keeps scrolling while the pointer is held outside a list.
    fn scroll_with_drag(&mut self, now: Duration) {
        if let Some(press) = &mut self.press
            && let Some(list) = press.list
            && let Some(scroll) = &mut press.drag_scroll
            && scroll.due <= now
        {
            scroll.due = now + DRAG_SCROLL;
            let (at, held) = (scroll.at, now.saturating_sub(scroll.since));
            let rows = match scroll.pull {
                Pull::Beyond(rows) => rows,
                Pull::Edge(direction) => direction * (1 + held.as_secs().min(4) as i32),
            };
            self.with_list(list, |list, _| {
                list.scroll(rows);
                list.follow(at.0, at.1);
            });
        }
    }

    fn released(&mut self) {
        let Some(press) = self.press.as_mut().filter(|press| press.held) else {
            return;
        };
        press.held = false;
        press.drag_scroll = None;
        let (at, moved, clicks, list) = (press.at, press.moved, press.clicks, press.list);
        if let Some(list) = list {
            self.with_list(list, |node, _| node.release());
            self.copy_step();
        }
        let is_click = !moved && (clicks == 1 || list.is_none());
        if is_click && let Some(&Target { node, origin, .. }) = self.target(at).0 {
            let clicked = (at.0 - origin.0, at.1 - origin.1);
            let handler = self
                .tree
                .ancestors(node)
                .find_map(|id| self.tree.look(id)?.on_click.clone());
            if let Some((editing, offset)) = self.tree.edited_at(node, clicked) {
                (editing.on_click)(offset);
            } else if let Some(handler) = handler {
                handler();
            }
        }
    }

    /// Collects a bit more of what is being copied and hands over what is
    /// complete.
    fn copy_step(&mut self) {
        let mut complete = Vec::new();
        self.each_list(|list, tree, id| complete.extend(list.copy_step(tree, id)));
        for (handler, text) in complete {
            handler(&text);
        }
    }

    // Steps

    /// Checks the terminal's size after it may have changed.
    pub(crate) fn resized(&mut self, now: Duration) {
        if self.read_size() {
            self.resized_at = Some(now);
        }
    }

    fn read_size(&mut self) -> bool {
        let changed = self.store.screen.set_size(known_size(&*self.terminal));
        if changed {
            self.store.screen_changed();
        }
        let mut gallery = self.store.gallery.borrow_mut();
        if gallery.measure_cells(&*self.terminal) {
            self.store.mark_stale();
        }
        changed
    }

    /// When the next frame may be drawn, if there is anything to draw.
    fn frame_due(&self, now: Duration) -> Option<Duration> {
        if self.suspended || !self.store.has_work() {
            return None;
        }
        let interval = Duration::from_secs(1) / self.options.max_fps.max(1);
        let due = self.framed_at.map_or(now, |last| last + interval);
        Some(match self.resized_at {
            Some(at) if self.mode == Mode::Inline => due.max(at + SIZE_SETTLES),
            _ => due,
        })
    }

    pub(crate) fn step(&mut self, now: Duration) -> Next {
        self.store.timers.advance(now);
        if self.escape_at.is_some_and(|due| due <= now) {
            self.escape_at = None;
            if let Some(escape) = self.parser.flush_pending_escape() {
                self.see_guard(now, false);
                self.key_bytes(&escape, now);
                self.tree.commit();
                self.see_guard(now, true);
            }
        }
        self.store.queue.drain();
        self.tree.commit();
        self.ask(now);
        if self.store.queue.has_exit() {
            return self.exit_due(now).map_or(Next::Exit, Next::At);
        }
        self.scroll_with_drag(now);
        self.copy_step();
        self.each_list(|list, tree, _| list.search_step(tree));
        let is_due = |app: &Self| app.frame_due(now).is_some_and(|due| due <= now);
        if is_due(self) {
            // The signal may still be on its way, and a frame for the old size
            // would land on rows the terminal has moved.
            self.resized(now);
        }
        if is_due(self) {
            self.framed_at = Some(now);
            self.frame();
            // Items mounted by the frame run their effects now.
            self.tree.commit();
            // From now on people can see it.
            self.see_guard(now, false);
            self.ask(now);
        }
        let frame = self.frame_due(now);
        let mut work = self.store.queue.has_pending();
        self.each_list(|list, _, _| work |= list.is_searching() || list.is_copying());
        [
            frame,
            work.then_some(now),
            self.escape_at,
            self.answer_due(),
            self.store.timers.due(),
            self.press
                .as_ref()
                .and_then(|press| Some(press.drag_scroll.as_ref()?.due)),
        ]
        .into_iter()
        .flatten()
        .min()
        .map_or(Next::Wait, Next::At)
    }

    /// Asks the terminal how it can show pictures once there is one, and
    /// stops waiting for its answers when they take too long.
    fn ask(&mut self, now: Duration) {
        let mut gallery = self.store.gallery.borrow_mut();
        if gallery.answer_due().is_some_and(|due| due <= now) {
            gallery.stop_asking();
            self.store.mark_stale();
        }
        let questions = gallery.ask(now).filter(|_| !self.suspended);
        drop(gallery);
        if let Some(questions) = questions {
            self.write(questions);
        }
    }

    fn answer_due(&self) -> Option<Duration> {
        self.store.gallery.borrow().answer_due()
    }

    /// Until when to stay although the app is to exit: what the terminal
    /// answers would end up in the shell, and the last frame depends on it.
    fn exit_due(&mut self, now: Duration) -> Option<Duration> {
        if self.suspended || !self.store.gallery.borrow().is_undecided() {
            return None;
        }
        if self.store.has_work() {
            // List items, and pictures in them, only exist once drawn.
            self.frame();
            self.tree.commit();
            self.ask(now);
        }
        self.answer_due()
    }

    /// Whether pictures are being decoded or code is being colored.
    pub(crate) fn is_preparing(&self) -> bool {
        self.store.gallery.borrow().is_busy() || self.store.highlighter.borrow().is_busy()
    }

    // Frames

    fn frame(&mut self) {
        self.store.gallery.borrow_mut().start_frame();
        let mut bytes = Vec::new();
        self.fit(&mut bytes);
        if self.pool.trim() {
            self.output.clear(&mut bytes);
        }
        self.switch(self.store.screen.mode(), &mut bytes);
        match self.mode {
            Mode::Inline => self.frame_inline(false, &mut bytes),
            Mode::Fullscreen => self.frame_fullscreen(&mut bytes),
        }
        for text in self.store.screen.take_copied() {
            bytes.extend_from_slice(b"\x1b]52;c;");
            base64(text.as_bytes(), &mut bytes);
            bytes.extend_from_slice(b"\x1b\\");
        }
        self.present(bytes);
    }

    /// Runs `layout` until the interface no longer changes because of what
    /// layout found out, such as where a list stands.
    fn settle(&mut self, mut layout: impl FnMut(&mut Self)) {
        for _ in 0..4 {
            self.store.take_stale();
            if self.store.gallery.borrow_mut().take_needs_layout() {
                self.tree.outdate_images();
            }
            layout(self);
            if !self.store.has_dirty() && !self.store.gallery.borrow().needs_layout() {
                break;
            }
            self.tree.commit();
        }
    }

    fn frame_fullscreen(&mut self, bytes: &mut Vec<u8>) {
        let (columns, rows) = self.size();
        self.settle(|app| {
            app.tree.layout(app.tree.root, columns, Some(rows));
            app.each_list(|list, tree, id| {
                let rect = tree.rect(id);
                list.window(tree, id, rect.width(), rect.height());
            });
        });
        let (live, cursor) = self.paint(columns, rows, 0);
        self.output
            .render(&[], live, cursor, rows, (&self.pool, self.level), bytes);
    }

    fn frame_inline(&mut self, last: bool, bytes: &mut Vec<u8>) {
        let (columns, rows) = self.size();
        let limit = self.options.history_rows;
        let mut height = 0;
        self.settle(|app| {
            let mut show_live = |app: &mut Self| {
                app.each_list(|list, tree, id| list.show_live(tree, id));
                height = app.tree.layout(app.tree.root, columns, None) as usize;
            };
            show_live(app);
            let mut others = false;
            app.each_list(|list, tree, id| others |= list.find_final(tree, id, limit));
            if others {
                show_live(app);
            }
            let mut moved = false;
            app.each_list(|list, tree, _| moved |= list.hide_sealed(tree));
            if moved {
                height = app.tree.layout(app.tree.root, columns, None) as usize;
            }
        });
        let mut history = Vec::new();
        let mut pool = std::mem::take(&mut self.pool);
        self.each_list(|list, tree, id| {
            history.extend(list.draw_final(tree, id, &mut pool, columns));
        });
        self.pool = pool;
        // Rows above the screen could not be erased again, so they wait until
        // their items are final or the app ends.
        let rows = if last { usize::MAX } else { rows };
        let shown = height.clamp(1, rows);
        if last && height > self.output.height() {
            self.output.clear(bytes);
        }
        let (live, cursor) = self.paint(columns, shown, height.saturating_sub(shown));
        self.output.render(
            &history,
            live,
            cursor.filter(|_| !last),
            rows,
            (&self.pool, self.level),
            bytes,
        );
    }

    fn size(&self) -> (usize, usize) {
        let (columns, rows) = self.store.screen.size();
        (usize::from(columns), usize::from(rows))
    }

    fn paint(
        &mut self,
        columns: usize,
        rows: usize,
        above: usize,
    ) -> (Buffer, Option<(usize, usize)>) {
        let mut buffer = Buffer::new(columns, rows);
        let bounds = buffer.bounds();
        let root = self.tree.root;
        let mut painter = Painter::new(&mut self.tree, &mut self.pool, &mut buffer);
        painter.root(root, (0, -(above as i32)), bounds, &[]);
        let cursor = painter.cursor;
        self.targets = painter.targets;
        (buffer, cursor)
    }

    /// Accounts for what a new size did to the last frame.
    fn fit(&mut self, bytes: &mut Vec<u8>) {
        let size = self.store.screen.size();
        let previous = std::mem::replace(&mut self.drawn_size, size);
        // A size that changed and changed back may have moved rows too.
        if self.resized_at.take().is_none() && previous == size {
            return;
        }
        match self.mode {
            Mode::Inline => {
                let previous = (usize::from(previous.0), usize::from(previous.1));
                self.output.resize(previous, self.size(), bytes);
            }
            Mode::Fullscreen => {
                // Some terminals drop pictures on ED 2, but not on ED 0.
                bytes.extend_from_slice(b"\x1b[0m\x1b[H\x1b[J");
                self.output.forget();
            }
        }
    }

    /// Moves the terminal to the main or the alternate screen.
    fn switch(&mut self, mode: Mode, bytes: &mut Vec<u8>) {
        if self.mode == mode {
            return;
        }
        self.store.gallery.borrow_mut().leave_screen(bytes);
        match mode {
            Mode::Fullscreen => {
                self.output.clear(bytes);
                bytes.extend_from_slice(ENTER);
            }
            Mode::Inline => {
                // The cursor is back where the frame was. Terminals keep it
                // below the same text when the size changes meanwhile.
                bytes.extend_from_slice(LEAVE);
                self.output.forget();
            }
        }
        self.targets.clear();
        self.press = None;
        self.mode = mode;
        self.tree.set_mode(mode);
    }

    fn present(&mut self, bytes: Vec<u8>) {
        let mut gallery = self.store.gallery.borrow_mut();
        let mut output = gallery.take_outbox();
        if !bytes.is_empty() {
            output.extend_from_slice(b"\x1b[?2026h");
            output.extend(bytes);
            output.extend_from_slice(b"\x1b[?2026l");
        }
        gallery.end_frame(&mut output);
        drop(gallery);
        if !output.is_empty() {
            self.write(output);
        }
    }

    fn write(&mut self, bytes: Vec<u8>) {
        let mut restore = Vec::new();
        self.restore(&mut restore);
        self.terminal.write(&bytes, &restore);
    }

    /// Gives the terminal back as it was, wherever the app stops.
    fn restore(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(b"\x1b[?2026l\x1b[0m");
        if self.mode == Mode::Fullscreen {
            bytes.extend_from_slice(LEAVE);
            bytes.extend_from_slice(b"\x1b[?25h");
        } else {
            self.output.park(bytes);
        }
        bytes.extend_from_slice(b"\x1b[?2004l");
    }

    // The end, and pauses

    /// Hands the terminal over; the frame is gone until [`Self::resume`].
    pub(crate) fn suspend(&mut self) {
        if self.suspended {
            return;
        }
        let mut bytes = Vec::new();
        self.read_size();
        self.fit(&mut bytes);
        self.output.clear(&mut bytes);
        self.store.gallery.borrow_mut().suspend(&mut bytes);
        self.restore(&mut bytes);
        self.terminal.write(&bytes, &[]);
        self.terminal.set_raw_mode(false);
        // The rest of a key or paste goes to whoever has the terminal then.
        self.parser.reset();
        self.escape_at = None;
        self.suspended = true;
    }

    pub(crate) fn resume(&mut self) {
        if !self.suspended {
            return;
        }
        self.store.queue.resume();
        self.terminal.set_raw_mode(true);
        let mut bytes = b"\x1b[?2004h".to_vec();
        self.output = Output::default();
        if self.mode == Mode::Fullscreen {
            bytes.extend_from_slice(ENTER);
        }
        self.suspended = false;
        self.write(bytes);
        self.store.mark_stale();
        self.read_size();
        self.resized_at = None;
        self.drawn_size = self.store.screen.size();
    }

    /// Draws the last frame, unmounts and gives the terminal back.
    pub(crate) fn finish(mut self) -> ExitResult {
        let result = self.store.queue.take_exit().unwrap_or(Ok(None));
        self.store.queue.close();
        if !self.suspended {
            let mut bytes = Vec::new();
            let mut gallery = self.store.gallery.borrow_mut();
            gallery.start_frame();
            if self.options.mode == Mode::Fullscreen {
                gallery.leave_screen(&mut bytes);
            }
            gallery.is_last_frame();
            drop(gallery);
            self.store.highlighter.borrow_mut().is_last_frame();
            if self.options.mode == Mode::Inline {
                self.store.screen.set_mode(Mode::Inline);
                self.read_size();
                self.fit(&mut bytes);
                self.switch(Mode::Inline, &mut bytes);
                // Pictures go to the screen that is on when they arrive.
                self.present(std::mem::take(&mut bytes));
                self.frame_inline(true, &mut bytes);
            }
            self.present(bytes);
            let mut restore = Vec::new();
            self.restore(&mut restore);
            self.terminal.set_raw_mode(false);
            self.terminal.restore(&restore);
        }
        self.tree.unmount(self.tree.root);
        self.has_failed();
        match self.failure {
            Some(error) if result.is_ok() => Err(Error::Io(error)),
            _ => result,
        }
    }

    /// The rows of the last frame, as text.
    pub(crate) fn rows(&self) -> Vec<String> {
        self.output.text(&self.pool)
    }
}

/// How long the size has to hold still before an inline frame is drawn for it.
///
/// tmux keeps the bottom of the screen in place when it rewraps, so every
/// narrower frame moves up, and from the top of the screen into history, where
/// it cannot be erased. A dragged border draws once this way, not at each step.
/// tmux also tells about a size up to 250 ms after it changed the screen.
const SIZE_SETTLES: Duration = Duration::from_millis(300);

/// Alternate screen, mouse buttons with drags, coordinates in decimal.
const ENTER: &[u8] = b"\x1b[?1049h\x1b[2J\x1b[H\x1b[?1002h\x1b[?1006h";
const LEAVE: &[u8] = b"\x1b[?1006l\x1b[?1002l\x1b[?1049l";

fn known_size(terminal: &dyn Terminal) -> (u16, u16) {
    let (columns, rows) = terminal.size().unwrap_or_default();
    let known = |value, fallback| if value == 0 { fallback } else { value };
    (known(columns, 80), known(rows, 24))
}

pub(crate) fn base64(input: &[u8], output: &mut Vec<u8>) {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for chunk in input.chunks(3) {
        let bits = chunk
            .iter()
            .chain([&0, &0])
            .take(3)
            .fold(0, |bits, &byte| bits << 8 | u32::from(byte));
        for digit in 0..4 {
            output.push(if digit <= chunk.len() {
                DIGITS[(bits >> (18 - 6 * digit)) as usize & 63]
            } else {
                b'='
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_pads_short_ends() {
        let encode = |text: &str| {
            let mut output = Vec::new();
            super::base64(text.as_bytes(), &mut output);
            String::from_utf8(output).unwrap()
        };
        assert_eq!(encode("Man"), "TWFu");
        assert_eq!(encode("Ma"), "TWE=");
        assert_eq!(encode("M"), "TQ==");
        assert_eq!(encode("你好"), "5L2g5aW9");
    }
}
