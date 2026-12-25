//! Colors for source code. They change neither the text nor its lines, so
//! they are worked out in the background and everything else goes on without
//! them.

mod worker;

use std::cell::RefCell;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use super::state::find;
use super::style::{Attrs, Style};
use super::workshop::{Task, Workshop};
use crate::Color;
use crate::runtime::{AppHandle, UpdateQueue};
use worker::Progress;

/// How far ahead of what is on show to work, in bytes.
const AHEAD: usize = 8 << 10;
/// The most bytes to work on before showing how far it is.
const PORTION: usize = 32 << 10;
/// How many bytes of source to remember the colors of, and how many texts.
const BUDGET: usize = 4 << 20;
const MOST_SHEETS: usize = 256;

/// The color of the bytes up to `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ink {
    end: usize,
    fg: Option<Color>,
    attrs: Attrs,
}

/// The colors of one text, as far as they are known.
pub(super) struct Sheet {
    id: u64,
    language: Rc<str>,
    source: Rc<str>,
    inks: Vec<Ink>,
    /// Where the lines end that stay as they are when the text grows.
    settled: usize,
    /// How many bytes have colors, with a last line that may still grow.
    covered: usize,
    /// How to go on after `settled`; elsewhere while someone does.
    progress: Option<Progress>,
    /// Nobody knows the language.
    is_plain: bool,
}

pub(super) type SheetRef = Rc<RefCell<Sheet>>;

impl Sheet {
    fn new(id: u64, language: Rc<str>, source: Rc<str>) -> Self {
        Self {
            id,
            language,
            source,
            inks: Vec::new(),
            settled: 0,
            covered: 0,
            progress: Some(Progress::default()),
            is_plain: false,
        }
    }

    /// Whether the lines up to byte `end`, where one ends, have their colors.
    fn covers(&self, end: usize) -> bool {
        self.is_plain || end <= self.settled || (end == self.covered && end == self.source.len())
    }

    /// The end of the line with byte `at`, line feed included.
    fn line_end(&self, at: usize) -> usize {
        let at = super::text::floor_offset(&self.source, at);
        self.source[at..]
            .find('\n')
            .map_or(self.source.len(), |index| at + index + 1)
    }

    fn receive(&mut self, outcome: Option<Outcome>) {
        let Some(outcome) = outcome else {
            self.is_plain = true;
            self.inks.clear();
            return;
        };
        let known = self.inks.partition_point(|ink| ink.end <= self.settled);
        self.inks.truncate(known);
        self.inks.extend(outcome.inks);
        self.settled = outcome.settled;
        self.covered = outcome.covered;
        self.progress = Some(outcome.progress);
    }
}

/// The pieces of `range` with the colors of a sheet laid over `base`.
pub(super) fn styles(
    sheet: Option<&Sheet>,
    range: Range<usize>,
    base: Style,
) -> impl Iterator<Item = (Range<usize>, Style)> {
    let inks = sheet.map_or(&[][..], |sheet| {
        let first = sheet.inks.partition_point(|ink| ink.end <= range.start);
        &sheet.inks[first..]
    });
    let mut start = range.start;
    let mut inks = inks.iter();
    std::iter::from_fn(move || {
        if start >= range.end {
            return None;
        }
        let (end, style) = match inks.next() {
            Some(&Ink { end, fg, attrs }) => {
                let ink = Style {
                    fg,
                    attrs,
                    ..Style::new()
                };
                (end.min(range.end), base.under(&ink))
            }
            None => (range.end, base.clone()),
        };
        let piece = start..end;
        start = end;
        Some((piece, style))
    })
}

/// Source code to color.
#[derive(Clone, Copy)]
pub(super) struct Code<'a> {
    /// The name of the language, or of a file.
    pub(super) language: &'a Rc<str>,
    pub(super) source: &'a Rc<str>,
    /// Where it has gaps. What comes after one has nothing to do with what
    /// was open before.
    pub(super) gaps: &'a [usize],
}

/// The colors of all texts that have been on show lately.
pub(super) struct Highlighter {
    store: u64,
    queue: Arc<UpdateQueue>,
    /// Oldest first.
    sheets: Vec<SheetRef>,
    ids: u64,
    workshop: Workshop<Job>,
    /// Jobs given out and not back yet.
    awaited: usize,
    /// Work while the caller waits: this is the last frame.
    is_last: bool,
}

impl Highlighter {
    pub(super) fn new(store: u64, queue: Arc<UpdateQueue>) -> Self {
        Self {
            store,
            queue,
            sheets: Vec::new(),
            ids: 0,
            workshop: Workshop::default(),
            awaited: 0,
            is_last: false,
        }
    }

    /// Finds the colors of `code` and leaves them in `held`, where the text
    /// that has it keeps them. Returns whether all are there up to the line
    /// with byte `at`; if not, somebody is on it.
    pub(super) fn prepare(&mut self, held: &mut Option<SheetRef>, code: Code, at: usize) -> bool {
        let sheet = held
            .take()
            .filter(|sheet| goes_on(sheet, code))
            .unwrap_or_else(|| self.find(code));
        let is_ready = self.work_on(&mut sheet.borrow_mut(), code.gaps, at);
        *held = Some(sheet);
        is_ready
    }

    fn find(&mut self, code: Code) -> SheetRef {
        let known = self.sheets.iter().position(|sheet| {
            let sheet = sheet.borrow();
            sheet.source == *code.source && sheet.language == *code.language
        });
        let sheet = match known {
            Some(index) => self.sheets.remove(index),
            None => {
                self.ids += 1;
                let sheet = Sheet::new(self.ids, code.language.clone(), code.source.clone());
                Rc::new(RefCell::new(sheet))
            }
        };
        self.sheets.push(sheet.clone());
        self.make_room();
        sheet
    }

    /// Forgets the oldest sheets that no text holds on to.
    fn make_room(&mut self) {
        let weight = |sheet: &SheetRef| sheet.borrow().source.len();
        let mut total: usize = self.sheets.iter().map(weight).sum();
        let mut count = self.sheets.len();
        self.sheets.retain(|sheet| {
            let is_needed = Rc::strong_count(sheet) > 1;
            if is_needed || (total <= BUDGET && count <= MOST_SHEETS) {
                return true;
            }
            total -= weight(sheet);
            count -= 1;
            false
        });
    }

    fn work_on(&mut self, sheet: &mut Sheet, gaps: &[usize], at: usize) -> bool {
        let end = sheet.line_end(at);
        let ahead = sheet.line_end(end + AHEAD);
        if self.is_last {
            while !sheet.covers(end) {
                // What is under way elsewhere comes too late.
                if sheet.progress.is_none() {
                    *sheet = Sheet::new(sheet.id, sheet.language.clone(), sheet.source.clone());
                }
                if let Some(job) = self.job(sheet, gaps, end) {
                    sheet.receive(job.work());
                }
            }
        } else if !sheet.covers(ahead)
            && let Some(job) = self.job(sheet, gaps, ahead)
        {
            self.awaited += 1;
            self.workshop.submit(job);
        }
        sheet.covers(end)
    }

    /// The next portion of the way to `end`, unless someone is on it.
    fn job(&self, sheet: &mut Sheet, gaps: &[usize], end: usize) -> Option<Job> {
        let progress = sheet.progress.take()?;
        let start = sheet.settled;
        let end = sheet.line_end(start + PORTION).min(end);
        Some(Job {
            sheet: sheet.id,
            language: (&*sheet.language).into(),
            source: sheet.source[start..end].into(),
            start,
            gaps: gaps.into(),
            progress,
            store: self.store,
            app: self.queue.handle(),
        })
    }

    fn receive(&mut self, sheet: u64, outcome: Option<Outcome>) {
        self.awaited -= 1;
        let sheet = self.sheets.iter().find(|it| it.borrow().id == sheet);
        if let Some(sheet) = sheet {
            sheet.borrow_mut().receive(outcome);
        }
    }

    /// Whether colors are on their way.
    pub(super) fn is_busy(&self) -> bool {
        self.awaited > 0
    }

    /// From now on nothing is put off: there is no later.
    pub(super) fn is_last_frame(&mut self) {
        self.is_last = true;
        self.workshop.take_back(|_| true);
    }
}

/// Whether a text's sheet will do for what the text says now. When the text
/// has grown, so does the sheet, unless another text has the same.
fn goes_on(sheet: &SheetRef, code: Code) -> bool {
    const THIS_AND_THE_HIGHLIGHTER: usize = 2;
    let is_shared = Rc::strong_count(sheet) > THIS_AND_THE_HIGHLIGHTER;
    let mut sheet = sheet.borrow_mut();
    let source = code.source;
    if sheet.language != *code.language {
        return false;
    }
    if Rc::ptr_eq(&sheet.source, source) || sheet.source == *source {
        return true;
    }
    let goes_on = !is_shared && source.starts_with(&*sheet.source);
    if goes_on {
        sheet.source = source.clone();
    }
    goes_on
}

/// Lines to color, which begin at byte `start` of their text.
struct Job {
    sheet: u64,
    language: Box<str>,
    source: Box<str>,
    start: usize,
    gaps: Box<[usize]>,
    progress: Progress,
    store: u64,
    app: AppHandle,
}

struct Outcome {
    inks: Vec<Ink>,
    settled: usize,
    covered: usize,
    progress: Progress,
}

impl Job {
    /// `None` when nobody knows how.
    fn work(self) -> Option<Outcome> {
        // The grammars come from many hands.
        catch_unwind(AssertUnwindSafe(move || {
            let mut progress = self.progress;
            let (mut inks, mut at) = (Vec::new(), self.start);
            let mut settled = at;
            for line in self.source.split_inclusive('\n') {
                if self.gaps.binary_search(&at).is_ok() {
                    progress = Progress::default();
                }
                let is_whole = line.ends_with('\n');
                let mut unsettled = (!is_whole).then(|| progress.clone());
                let progress = unsettled.as_mut().unwrap_or(&mut progress);
                progress.line(&self.language, line, |length, fg, attrs| {
                    at += length;
                    inks.push(Ink { end: at, fg, attrs });
                })?;
                if is_whole {
                    settled = at;
                }
            }
            Some(Outcome {
                inks,
                settled,
                covered: at,
                progress,
            })
        }))
        .ok()
        .flatten()
    }
}

impl Task for Job {
    fn run(self) {
        let (sheet, store, app) = (self.sheet, self.store, self.app.clone());
        let outcome = self.work();
        app.update(move || {
            if let Some(store) = find(store) {
                store.highlighter.borrow_mut().receive(sheet, outcome);
                store.mark_stale();
            }
        });
    }
}
