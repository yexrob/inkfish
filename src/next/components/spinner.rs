use std::time::Duration;

use crate::next::{Element, Scope, Style, Text, component};

/// A sign that something is going on.
#[derive(Clone, Debug, PartialEq)]
pub struct Spinner {
    frames: &'static [&'static str],
    every: Duration,
    style: Style,
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Spinner {
    /// Dots that go around.
    pub fn new() -> Self {
        Self {
            frames: &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
            every: Duration::from_millis(80),
            style: Style::new(),
        }
    }

    /// Shows these instead, one after the other, each for so long.
    pub fn frames(mut self, frames: &'static [&'static str], every: Duration) -> Self {
        self.frames = frames;
        self.every = every;
        self
    }

    /// Sets how the frames look.
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }
}

impl From<Spinner> for Element {
    fn from(spinner: Spinner) -> Self {
        component(show, spinner)
    }
}

fn show(cx: &mut Scope, spinner: &Spinner) -> Element {
    let ticks = cx.use_ticks(spinner.every) as usize;
    let frame = ticks
        .checked_rem(spinner.frames.len())
        .map_or("", |at| spinner.frames[at]);
    Text::new(frame)
        .style(spinner.style.clone())
        .selectable(false)
        .rigid()
        .into()
}
