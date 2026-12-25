//! The next core, under construction. See `docs/next.md`.

#![cfg_attr(not(windows), forbid(unsafe_code))]
#![cfg_attr(windows, deny(unsafe_code))]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod border;
mod color;
mod driver;
mod error;
mod handle;
mod input;
mod terminal;
mod width;

pub mod next;
pub mod testing;

pub use border::{BorderStyle, BoxChars};
pub use color::{Color, ColorLevel, ParseColorError};
pub use driver::{Termination, TerminationLocked, set_termination};
pub use error::Error;
pub use handle::{AlreadySuspended, AppHandle};
pub use input::{MouseButton, MouseEvent, MouseKind};
