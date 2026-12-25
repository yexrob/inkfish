//! The next core, under construction. See `docs/next.md`.

pub(crate) mod app;
mod cell;
mod element;
mod event;
mod feed;
mod hooks;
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
mod track;
mod tree;

pub use crate::driver::next::run;
pub use app::Options;
pub use element::{Align, Element, Inset, Justify, View, component};
pub use event::{Code, Handled, KeyPress};
pub use feed::{Feed, ItemId};
pub use hooks::Scope;
pub use list::{List, ListHandle, ListInfo, SelectionStage};
pub use screen::{Mode, Screen};
pub use search::SearchInfo;
pub use state::State;
pub use style::{Attrs, Style};
pub use text::{Spans, Text, Wrap};
