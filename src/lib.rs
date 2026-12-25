//! Terminal apps whose content streams in and grows long.
//!
//! [`run`] shows a tree of [`Element`]s until the app ends. The tree is made of
//! [`View`]s, which lay out what is in them, [`Text`]s, and components: functions
//! that get a [`Scope`] and their props, wrapped by [`component`].
//!
//! - **State** comes from the hooks of [`Scope`]. A component that reads a
//!   [`State`] or a [`Feed`] renders again when it changes. Both are `Copy` and
//!   belong to the thread of the app; other threads change them inside of
//!   [`AppHandle::update`].
//! - **Long content** lives in a [`Feed`] and is shown by a [`List`], which
//!   renders only what is on the screen. [`Feed::seal`] says that an entry is
//!   final. [`Mode::Inline`] then writes it to the terminal's own history.
//! - **Keys** go to the view that has the focus and from there outwards, until a
//!   handler returns [`Handled::Yes`]. See [`View::focus`] and [`View::on_key`].
//! - **Tests** run an app with [`testing::Harness`].

#![cfg_attr(not(windows), forbid(unsafe_code))]
#![cfg_attr(windows, deny(unsafe_code))]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod app;
mod border;
mod cell;
mod color;
mod components;
mod driver;
mod element;
mod error;
mod event;
mod feed;
mod gutter;
mod handle;
// Without the grammars no code gets a color, so nothing here is reached.
#[cfg_attr(not(feature = "highlight"), allow(dead_code))]
mod highlight;
mod hooks;
// Without the codecs no picture can be made, so nothing here is reached.
#[cfg_attr(not(feature = "image"), allow(dead_code))]
mod image;
mod input;
mod list;
mod paint;
mod screen;
mod seal;
mod search;
mod select;
mod state;
mod style;
mod terminal;
pub mod testing;
mod text;
mod timer;
mod track;
mod tree;
mod width;
mod workshop;

pub use app::Options;
pub use border::{BorderStyle, BoxChars};
pub use color::{Color, ColorLevel, ParseColorError};
pub use components::{Choice, Draft, Input, Select, Spinner};
#[cfg(feature = "markdown")]
pub use components::{Markdown, MarkdownTheme};
pub use driver::{Termination, TerminationLocked, run, set_termination};
pub use element::{Align, Element, Inset, Justify, Key, View, component};
pub use error::Error;
pub use event::{Code, Handled, KeyPress};
pub use feed::{Feed, ItemId};
pub use gutter::PatchError;
pub use handle::{AlreadySuspended, AppHandle};
pub use hooks::Scope;
#[cfg(feature = "image")]
pub use image::{Image, Picture, PictureError};
pub use input::{MouseButton, MouseEvent, MouseKind};
pub use list::{List, ListHandle, ListInfo, SelectionStage};
pub use screen::{Mode, Screen};
pub use search::SearchInfo;
pub use state::State;
pub use style::{Attrs, Style};
pub use text::{Spans, Text, Wrap};

/// Compiles the code in the README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
