//! The next core, under construction. See `docs/next.md`.

pub(crate) mod app;
mod cell;
mod components;
mod element;
mod event;
mod feed;
mod gutter;
// Without the grammars no code gets a color, so nothing here is reached.
#[cfg_attr(not(feature = "highlight"), allow(dead_code))]
mod highlight;
mod hooks;
// Without the codecs no picture can be made, so nothing here is reached.
#[cfg_attr(not(feature = "image"), allow(dead_code))]
mod image;
mod list;
mod paint;
mod screen;
mod seal;
mod search;
mod select;
mod state;
mod style;
pub mod testing;
mod text;
mod timer;
mod track;
mod tree;
mod workshop;

pub use crate::driver::next::run;
pub use app::Options;
pub use components::{Choice, Draft, Input, Select, Spinner};
#[cfg(feature = "markdown")]
pub use components::{Markdown, MarkdownTheme};
pub use element::{Align, Element, Inset, Justify, View, component};
pub use event::{Code, Handled, KeyPress};
pub use feed::{Feed, ItemId};
pub use hooks::Scope;
#[cfg(feature = "image")]
pub use image::{Image, Picture, PictureError};
pub use list::{List, ListHandle, ListInfo, SelectionStage};
pub use screen::{Mode, Screen};
pub use search::SearchInfo;
pub use state::State;
pub use style::{Attrs, Style};
pub use text::{Spans, Text, Wrap};
