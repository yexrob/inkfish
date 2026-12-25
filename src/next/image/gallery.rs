//! The pictures on show: decoded in the background, kept while there is room,
//! and handed to the terminal.

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use super::decode::{self, Blocks};
use super::probe::{Probe, Reply, questions};
use super::{Grid, Image, Limits, Picture, passthrough};
use crate::handle::{AppHandle, UpdateQueue};
use crate::next::state::find;
use crate::next::text::width;
use crate::next::workshop::{Task, Workshop};
use crate::terminal::Terminal;
use crate::{Color, ColorLevel};

/// How long to wait for a terminal that does not answer.
const PATIENCE: Duration = Duration::from_secs(1);
/// Bytes of decoded pixels to keep. Terminals drop pictures without a word
/// once they hold about 320 MB, so this stays well below.
const BUDGET: usize = 128 << 20;
/// Base64 digits in one command, by the protocol's own limit.
const CHUNK: usize = 4096;
/// The size of a cell in pixels where the terminal does not tell.
const USUAL_CELL: (u16, u16) = (10, 20);

/// How the terminal is shown a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    /// Its pixels, with the kitty graphics protocol.
    Pixels,
    /// Half blocks in two colors.
    Blocks,
    /// Its description.
    Words,
}

/// A picture at one size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    picture: u64,
    grid: Grid,
    cell: (u16, u16),
}

struct Rendition {
    content: Content,
    /// The last frame that had a use for it.
    seen: u64,
    /// Part of the terminal's history, which must keep it.
    in_history: bool,
}

enum Content {
    Loading,
    /// The terminal has it under this number.
    Sent(u32),
    Blocks(Rc<Blocks>),
}

impl Key {
    fn weight(&self) -> usize {
        let (width, height) = self.grid.pixels(self.cell);
        width as usize * height as usize * 4
    }
}

/// What to draw for a picture.
pub(in crate::next) enum Shown {
    /// Nothing yet.
    Blank,
    /// Its description.
    Words,
    /// Placeholders in this color, with `mark` as their third mark, for as
    /// many columns and rows.
    Pixels {
        color: Color,
        mark: u8,
        columns: u16,
        rows: u16,
    },
    /// The upper and lower color of each cell, row by row.
    Blocks(Rc<Blocks>),
}

impl Blocks {
    pub(in crate::next) fn rows(&self) -> impl Iterator<Item = &[[Option<Color>; 2]]> {
        self.cells.chunks(self.columns)
    }
}

pub(in crate::next) struct Gallery {
    store: u64,
    queue: Arc<UpdateQueue>,
    level: ColorLevel,
    tmux: bool,
    /// Unknown until the terminal has been asked.
    method: Option<Method>,
    /// The answers, and until when to wait for more.
    probe: Option<(Probe, Duration)>,
    /// The size of a cell as the system tells it, and as the terminal does.
    system_cell: Option<(u16, u16)>,
    terminal_cell: Option<(u16, u16)>,
    /// The interface has had a picture.
    is_used: bool,
    renditions: HashMap<Key, Rendition>,
    /// Pictures that could not be decoded.
    broken: HashSet<u64>,
    /// Sizes of pictures changed.
    needs_layout: bool,
    /// Decode while the caller waits: this is the last frame.
    is_last: bool,
    frame: u64,
    /// Goes up when all renditions are forgotten.
    epoch: u64,
    ids: u32,
    /// Commands for the terminal, to be sent ahead of the next frame.
    outbox: Vec<u8>,
    workshop: Workshop<Job>,
}

impl Gallery {
    pub(in crate::next) fn new(store: u64, queue: Arc<UpdateQueue>) -> Self {
        Self {
            store,
            queue,
            level: ColorLevel::None,
            tmux: false,
            method: Some(Method::Words),
            probe: None,
            system_cell: None,
            terminal_cell: None,
            is_used: false,
            renditions: HashMap::new(),
            broken: HashSet::new(),
            needs_layout: false,
            is_last: false,
            frame: 0,
            epoch: 0,
            // Pictures in the history of this terminal may be from another
            // program or an earlier run. Theirs are other numbers.
            ids: RandomState::new().hash_one(store) as u32,
            outbox: Vec::new(),
            workshop: Workshop::default(),
        }
    }

    pub(in crate::next) fn configure(&mut self, terminal: &dyn Terminal, level: ColorLevel) {
        self.level = level;
        self.tmux = terminal.tmux();
        self.method = match level {
            ColorLevel::None | ColorLevel::Basic => Some(Method::Words),
            _ if !cfg!(feature = "image") || !terminal.graphics_allowed() => Some(Method::Blocks),
            _ => None,
        };
        self.measure_cells(terminal);
    }

    /// Reads the size of a cell again. Returns whether it changed.
    pub(in crate::next) fn measure_cells(&mut self, terminal: &dyn Terminal) -> bool {
        let previous = self.cell();
        self.system_cell = terminal.cell_pixels();
        self.needs_layout |= self.cell() != previous;
        self.cell() != previous
    }

    fn cell(&self) -> (u16, u16) {
        [self.system_cell, self.terminal_cell]
            .into_iter()
            .flatten()
            .find(|&(width, height)| width > 0 && height > 0)
            .unwrap_or(USUAL_CELL)
    }

    // Asking the terminal

    /// The interface has a picture now.
    pub(in crate::next) fn is_needed(&mut self) {
        self.is_used = true;
    }

    /// What to ask the terminal, the first time it matters.
    pub(in crate::next) fn ask(&mut self, now: Duration) -> Option<Vec<u8>> {
        if !self.is_used || self.method.is_some() || self.probe.is_some() {
            return None;
        }
        self.probe = Some((Probe::default(), now + PATIENCE));
        Some(questions(self.tmux))
    }

    /// Whether `reply` answers a question, however late.
    pub(in crate::next) fn answer(&mut self, reply: &str) -> bool {
        let mut nobody = Probe::default();
        let probe = self.probe.as_mut().map_or(&mut nobody, |(probe, _)| probe);
        match probe.read(reply) {
            Reply::Other => return false,
            Reply::Answer => {}
            Reply::CellSize(width, height) => {
                let previous = self.cell();
                self.terminal_cell = Some((width, height));
                self.needs_layout |= self.cell() != previous;
            }
            Reply::Last => self.stop_asking(),
        }
        true
    }

    /// Until when an answer may come.
    pub(in crate::next) fn answer_due(&self) -> Option<Duration> {
        self.probe.as_ref().map(|&(_, due)| due)
    }

    /// Makes do with the answers there are.
    pub(in crate::next) fn stop_asking(&mut self) {
        if let Some((probe, _)) = self.probe.take() {
            self.method = Some(if probe.supports_placeholders() {
                Method::Pixels
            } else {
                Method::Blocks
            });
        }
    }

    /// Whether how pictures are shown is still open.
    pub(in crate::next) fn is_undecided(&self) -> bool {
        self.method.is_none()
    }

    // Layout

    pub(in crate::next) fn needs_layout(&self) -> bool {
        self.needs_layout
    }

    pub(in crate::next) fn take_needs_layout(&mut self) -> bool {
        std::mem::take(&mut self.needs_layout)
    }

    /// The columns and rows an image takes up, given at most so many.
    pub(super) fn room(
        &self,
        image: &Image,
        columns: Option<usize>,
        rows: Option<usize>,
    ) -> (usize, usize) {
        if self.has_only_words(image) {
            let width = width(&image.alt, 0..image.alt.len());
            return (columns.map_or(width, |columns| columns.min(width)), 1);
        }
        let limit = |cells: usize| u16::try_from(cells).unwrap_or(u16::MAX);
        let grid = self.grid(image, (columns.map(limit), rows.map(limit)));
        (usize::from(grid.columns), usize::from(grid.rows))
    }

    fn has_only_words(&self, image: &Image) -> bool {
        self.method == Some(Method::Words) || self.broken.contains(&image.picture.0.id)
    }

    fn grid(&self, image: &Image, given: Limits) -> Grid {
        let least = |a: Option<u16>, b: Option<u16>| a.into_iter().chain(b).min();
        let limits = (least(image.max.0, given.0), least(image.max.1, given.1));
        Grid::fit(image.picture.size(), self.cell(), limits)
    }

    // Drawing

    /// Whether the image can be drawn into `columns` by `rows` cells. Starts
    /// on it if not.
    pub(in crate::next) fn prepare(&mut self, image: &Image, area: (i32, i32)) -> bool {
        if self.has_only_words(image) {
            return true;
        }
        let Some(method) = self.method else {
            return false;
        };
        let key = self.request(image, area, method);
        self.renditions
            .get(&key)
            .is_none_or(|rendition| !matches!(rendition.content, Content::Loading))
    }

    /// What to draw for an image in `columns` by `rows` cells, into the
    /// terminal's history or on the screen.
    pub(in crate::next) fn show(
        &mut self,
        image: &Image,
        area: (i32, i32),
        in_history: bool,
    ) -> Shown {
        if self.has_only_words(image) {
            return Shown::Words;
        }
        let Some(method) = self.method else {
            return Shown::Blank;
        };
        let mut key = self.request(image, area, method);
        if let Some(Content::Loading) = self.renditions.get(&key).map(|it| &it.content) {
            // Until then, what there was before the size changed will do.
            let other = self
                .renditions
                .iter()
                .filter(|(other, _)| other.picture == key.picture)
                .filter(|(other, _)| other.grid.is_near(key.grid))
                .filter(|(_, it)| !matches!(it.content, Content::Loading))
                .max_by_key(|(_, it)| it.seen);
            if let Some((&other, _)) = other {
                key = other;
            }
        }
        let level = self.level;
        let Some(rendition) = self.renditions.get_mut(&key) else {
            // Found out to be broken just now.
            return Shown::Words;
        };
        rendition.seen = self.frame;
        rendition.in_history |= in_history;
        match &rendition.content {
            Content::Loading => Shown::Blank,
            Content::Blocks(blocks) => Shown::Blocks(blocks.clone()),
            &Content::Sent(id) => {
                let [mark, r, g, b] = id.to_be_bytes();
                Shown::Pixels {
                    color: match level {
                        ColorLevel::TrueColor => Color::Rgb(r, g, b),
                        _ => Color::Ansi256(b),
                    },
                    mark,
                    columns: key.grid.columns,
                    rows: key.grid.rows,
                }
            }
        }
    }

    /// Notes that an image is wanted, and starts on it if it is new.
    fn request(&mut self, image: &Image, area: (i32, i32), method: Method) -> Key {
        let limit = |cells: i32| Some(u16::try_from(cells).unwrap_or(0));
        let key = Key {
            picture: image.picture.0.id,
            grid: self.grid(image, (limit(area.0), limit(area.1))),
            cell: self.cell(),
        };
        if let Some(rendition) = self.renditions.get_mut(&key) {
            rendition.seen = self.frame;
            return key;
        }
        let rendition = Rendition {
            content: Content::Loading,
            seen: self.frame,
            in_history: false,
        };
        self.renditions.insert(key, rendition);
        let job = Job {
            key,
            method,
            picture: image.picture.clone(),
            epoch: self.epoch,
            store: self.store,
            app: self.queue.handle(),
        };
        if self.is_last {
            self.receive(job.epoch, key, job.work());
        } else {
            self.workshop.submit(job);
        }
        key
    }

    fn receive(&mut self, epoch: u64, key: Key, work: Option<Work>) {
        let is_awaited = self
            .renditions
            .get(&key)
            .is_some_and(|rendition| matches!(rendition.content, Content::Loading));
        if epoch != self.epoch || !is_awaited {
            return;
        }
        let content = match work {
            Some(Work::Pixels(png)) => {
                let id = self.new_id();
                self.send(id, key.grid, &png);
                Content::Sent(id)
            }
            Some(Work::Blocks(blocks)) => Content::Blocks(Rc::new(blocks)),
            None => {
                self.renditions.remove(&key);
                self.broken.insert(key.picture);
                self.needs_layout = true;
                return;
            }
        };
        if let Some(rendition) = self.renditions.get_mut(&key) {
            rendition.content = content;
        }
    }

    /// Whether something is being decoded.
    pub(in crate::next) fn is_busy(&self) -> bool {
        self.renditions
            .values()
            .any(|rendition| matches!(rendition.content, Content::Loading))
    }

    // Sending

    /// A number no picture had before. The color of a placeholder holds the
    /// lower 24 bits, or 8 where there are no more colors; a third mark holds
    /// the upper 8.
    fn new_id(&mut self) -> u32 {
        self.ids = self.ids.wrapping_add(1);
        match self.level {
            // Numbers below 256 belong to programs with fewer colors.
            ColorLevel::TrueColor => 256 + self.ids % (0x100_0000 - 256),
            _ => (1 + self.ids / 255 % 255) << 24 | (1 + self.ids % 255),
        }
    }

    fn command(&mut self, command: &[u8]) {
        self.outbox.extend(passthrough(command, self.tmux));
    }

    fn send(&mut self, id: u32, grid: Grid, png: &[u8]) {
        let mut data = Vec::new();
        crate::next::app::base64(png, &mut data);
        let mut chunks = data.chunks(CHUNK).peekable();
        let mut keys = format!("a=t,t=d,f=100,i={id},q=2");
        while let Some(chunk) = chunks.next() {
            let more = u8::from(chunks.peek().is_some());
            let mut command = format!("\x1b_G{keys},m={more};").into_bytes();
            command.extend_from_slice(chunk);
            command.extend_from_slice(b"\x1b\\");
            self.command(&command);
            keys = "q=2".to_owned();
        }
        let Grid { columns, rows } = grid;
        let place = format!("\x1b_Ga=p,U=1,i={id},p=1,c={columns},r={rows},q=2\x1b\\");
        self.command(place.as_bytes());
    }

    /// Commands to send ahead of the frame that needs them.
    pub(in crate::next) fn take_outbox(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.outbox)
    }

    fn drop_from_terminal(&self, rendition: &Rendition, output: &mut Vec<u8>) {
        if let Content::Sent(id) = rendition.content
            && !rendition.in_history
        {
            let command = format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\");
            output.extend(passthrough(command.as_bytes(), self.tmux));
        }
    }

    // Frames

    pub(in crate::next) fn start_frame(&mut self) {
        self.frame += 1;
    }

    /// Lets go of what has not been needed for longest, now that the frame no
    /// longer shows it. `output` gets the commands for the terminal.
    pub(in crate::next) fn end_frame(&mut self, output: &mut Vec<u8>) {
        let frame = self.frame;
        for job in self.workshop.take_back(|job| {
            let rendition = self.renditions.get(&job.key);
            rendition.is_none_or(|rendition| rendition.seen < frame)
        }) {
            self.renditions.remove(&job.key);
        }
        let mut weight: usize = self.renditions.keys().map(Key::weight).sum();
        while weight > BUDGET {
            let oldest = self
                .renditions
                .iter()
                .filter(|(_, it)| it.seen < frame && !matches!(it.content, Content::Loading))
                .min_by_key(|(_, it)| it.seen);
            let Some((&key, _)) = oldest else { break };
            if let Some(rendition) = self.renditions.remove(&key) {
                self.drop_from_terminal(&rendition, output);
            }
            weight -= key.weight();
        }
    }

    /// Starts over on another screen, which has pictures of its own. `output`
    /// gets the commands for the one that is left.
    pub(in crate::next) fn leave_screen(&mut self, output: &mut Vec<u8>) {
        for rendition in self.renditions.values() {
            self.drop_from_terminal(rendition, output);
        }
        self.renditions.clear();
        self.outbox.clear();
        self.workshop.take_back(|_| true);
        self.epoch += 1;
    }

    /// The terminal goes to somebody else, along with answers under way.
    pub(in crate::next) fn suspend(&mut self, output: &mut Vec<u8>) {
        self.leave_screen(output);
        self.probe = None;
    }

    /// From now on a picture is decoded when it is drawn: there is no later.
    pub(in crate::next) fn is_last_frame(&mut self) {
        self.stop_asking();
        self.method.get_or_insert(Method::Blocks);
        self.leave_unfinished();
        self.is_last = true;
    }

    fn leave_unfinished(&mut self) {
        self.workshop.take_back(|_| true);
        self.renditions
            .retain(|_, rendition| !matches!(rendition.content, Content::Loading));
    }
}

/// A picture to decode for a size.
struct Job {
    key: Key,
    method: Method,
    picture: Picture,
    epoch: u64,
    store: u64,
    app: AppHandle,
}

enum Work {
    Pixels(Vec<u8>),
    Blocks(Blocks),
}

impl Job {
    /// `None` when the picture is broken.
    fn work(&self) -> Option<Work> {
        let Key { grid, cell, .. } = self.key;
        let data = &self.picture.0;
        // Decoders read what anybody may have written.
        catch_unwind(AssertUnwindSafe(|| match self.method {
            Method::Pixels => decode::png(data, grid, cell).map(Work::Pixels),
            _ => decode::blocks(data, grid, cell).map(Work::Blocks),
        }))
        .ok()
        .flatten()
    }
}

impl Task for Job {
    fn run(self) {
        let work = self.work();
        let Self {
            key, epoch, store, ..
        } = self;
        self.app.update(move || {
            if let Some(store) = find(store) {
                store.gallery.borrow_mut().receive(epoch, key, work);
                store.mark_stale();
            }
        });
    }
}
