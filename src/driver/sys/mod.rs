#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(super) use unix::*;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;
#[cfg(windows)]
pub(super) use windows::*;

/// The size of the terminal in cells, and that of a cell in pixels.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Size {
    pub(super) cells: (u16, u16),
    pub(super) cell_pixels: Option<(u16, u16)>,
}
