//! Pictures and the element that shows them.

mod decode;
mod diacritics;
mod gallery;
mod probe;

use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use taffy::prelude::{AvailableSpace, LengthPercentageAuto, Size, TaffyZero};

use super::element::{Element, Key};

pub(super) use diacritics::DIACRITICS;
pub(super) use gallery::{Gallery, Shown};

/// An encoded picture: PNG, JPEG, WebP, or the first frame of a GIF.
///
/// Making one only reads its header. The rest is decoded in the background
/// once an [`Image`] shows it, at the size it is shown at. Make it once and
/// clone it: clones are the same picture and share what was decoded, two made
/// from the same bytes do not.
#[derive(Clone, Debug)]
pub struct Picture(Arc<Data>);

#[derive(Debug)]
struct Data {
    id: u64,
    source: Source,
    size: (u32, u32),
}

enum Source {
    Bytes(Arc<[u8]>),
    File(PathBuf),
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(f, "{} bytes", bytes.len()),
            Self::File(path) => path.fmt(f),
        }
    }
}

impl Picture {
    /// The width and height in pixels, the right way up.
    pub fn size(&self) -> (u32, u32) {
        self.0.size
    }
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl Eq for Picture {}

/// Why there is no [`Picture`].
#[derive(Debug)]
#[non_exhaustive]
pub enum PictureError {
    /// The file could not be read.
    Read(std::io::Error),
    /// Not a picture of a known format, damaged, or far too large.
    Decode(String),
}

impl fmt::Display for PictureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::Decode(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for PictureError {}

/// Shows a [`Picture`], as large as it is or as there is room for, and never
/// larger.
///
/// Terminals with kitty graphics show its pixels, others two colors per cell.
/// With fewer than 256 colors, or when it cannot be decoded, its description
/// stands in for it.
#[derive(Clone)]
pub struct Image {
    picture: Picture,
    alt: Rc<str>,
    max: Limits,
}

/// The most columns and rows to use.
type Limits = (Option<u16>, Option<u16>);

impl Image {
    /// Shows `picture`.
    pub fn new(picture: &Picture) -> Self {
        Self {
            picture: picture.clone(),
            alt: "[image]".into(),
            max: (None, None),
        }
    }

    /// Describes the picture in a few words, for when it cannot be shown.
    pub fn alt(mut self, text: impl fmt::Display) -> Self {
        self.alt = format!("[{text}]").into();
        self
    }

    /// Limits the width in columns.
    pub fn max_width(mut self, columns: u16) -> Self {
        self.max.0 = Some(columns);
        self
    }

    /// Limits the height in rows.
    pub fn max_height(mut self, rows: u16) -> Self {
        self.max.1 = Some(rows);
        self
    }

    /// Tells the image apart from its siblings, whatever the order.
    pub fn key(self, key: impl Into<Key>) -> Element {
        Element::from(self).key(key)
    }

    pub(super) fn description(&self) -> &str {
        &self.alt
    }

    /// Whether `other` takes up the same room.
    pub(super) fn same_shape(&self, other: &Self) -> bool {
        (&self.picture, &self.alt, self.max) == (&other.picture, &other.alt, other.max)
    }

    pub(super) fn style() -> taffy::Style {
        taffy::Style {
            min_size: Size {
                width: LengthPercentageAuto::ZERO,
                height: LengthPercentageAuto::ZERO,
            },
            ..Default::default()
        }
    }

    pub(super) fn measure(
        &self,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
        gallery: &Gallery,
    ) -> Size<f32> {
        let columns = match (known.width, available.width) {
            (Some(width), _) | (None, AvailableSpace::Definite(width)) => Some(width as usize),
            (None, AvailableSpace::MaxContent) => None,
            (None, AvailableSpace::MinContent) => Some(1),
        };
        let rows = known.height.map(|height| height as usize);
        let (columns, rows) = gallery.room(self, columns, rows);
        Size {
            width: known.width.unwrap_or(columns as f32),
            height: known.height.unwrap_or(rows as f32),
        }
    }
}

/// The cells a picture covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Grid {
    columns: u16,
    rows: u16,
}

/// The cells of a placeholder are numbered with that many marks.
const MOST_CELLS: u16 = DIACRITICS.len() as u16;

impl Grid {
    /// The cells that a picture of `size` pixels takes up within `limits`.
    fn fit(size: (u32, u32), cell: (u16, u16), limits: Limits) -> Self {
        let most = |limit: Option<u16>| limit.unwrap_or(MOST_CELLS).clamp(1, MOST_CELLS);
        let bounds = Self {
            columns: most(limits.0),
            rows: most(limits.1),
        };
        let (width, height) = contain(size, bounds.pixels(cell));
        Self {
            columns: width.div_ceil(u32::from(cell.0)) as u16,
            rows: height.div_ceil(u32::from(cell.1)) as u16,
        }
    }

    /// Whether one can stand in for the other: less than twice as large.
    fn is_near(self, other: Self) -> bool {
        let (small, large) = (
            self.columns.min(other.columns),
            self.columns.max(other.columns),
        );
        large < 2 * small
    }

    fn pixels(self, cell: (u16, u16)) -> (u32, u32) {
        (
            u32::from(self.columns) * u32::from(cell.0),
            u32::from(self.rows) * u32::from(cell.1),
        )
    }
}

/// `size` scaled down until it is inside `bounds`.
fn contain(size: (u32, u32), bounds: (u32, u32)) -> (u32, u32) {
    let ratio = |size: u32, bound: u32| f64::from(bound) / f64::from(size.max(1));
    let scale = ratio(size.0, bounds.0)
        .min(ratio(size.1, bounds.1))
        .min(1.0);
    let scaled = |size: u32, bound| ((f64::from(size) * scale).round() as u32).clamp(1, bound);
    (scaled(size.0, bounds.0), scaled(size.1, bounds.1))
}

/// Hands `bytes` through tmux to the terminal around it.
fn passthrough(bytes: &[u8], tmux: bool) -> Vec<u8> {
    if !tmux {
        return bytes.to_vec();
    }
    let mut wrapped = b"\x1bPtmux;".to_vec();
    for &byte in bytes {
        wrapped.push(byte);
        if byte == 0x1b {
            wrapped.push(byte);
        }
    }
    wrapped.extend_from_slice(b"\x1b\\");
    wrapped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_proportions_and_is_never_enlarged() {
        let fit = |size, columns, rows| {
            let grid = Grid::fit(size, (10, 20), (columns, rows));
            (grid.columns, grid.rows)
        };
        assert_eq!(fit((35, 45), None, None), (4, 3));
        assert_eq!(fit((400, 400), None, None), (40, 20));
        assert_eq!(fit((400, 400), Some(10), None), (10, 5));
        assert_eq!(fit((400, 400), Some(10), Some(2)), (4, 2));
        assert_eq!(fit((90_000, 10), None, None), (297, 1));
    }

    #[test]
    fn a_picture_fits_again_into_the_cells_it_was_given() {
        for size in [(1234, 777), (35, 1999), (3000, 41), (1, 1), (641, 480)] {
            for limit in 1..60 {
                let limits = (Some(limit), Some(23));
                let grid = Grid::fit(size, (9, 19), limits);
                let given = (Some(grid.columns), Some(grid.rows));
                assert_eq!(Grid::fit(size, (9, 19), given), grid);
            }
        }
    }
}
