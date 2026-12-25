//! What the core needs from a terminal.

/// Failures are kept for [`Terminal::take_error`]; nothing is written after
/// the first.
pub(crate) trait Terminal {
    /// Writes a frame. `restore` is what gives the terminal back from there
    /// on, should the process end before the app does.
    fn write(&mut self, bytes: &[u8], restore: &[u8]);
    /// Gives the terminal back for good.
    fn restore(&mut self, bytes: &[u8]);
    fn set_raw_mode(&mut self, enabled: bool);
    /// Stops the process as Ctrl+Z does out of raw mode.
    fn stop_process(&mut self);
    fn take_error(&mut self) -> Option<std::io::Error>;
    /// Columns and rows.
    fn size(&self) -> Option<(u16, u16)>;
    /// Width and height of a cell, as the system knows them.
    fn cell_pixels(&self) -> Option<(u16, u16)>;
    fn tmux(&self) -> bool;
    /// Whether it may be asked for kitty graphics.
    fn graphics_allowed(&self) -> bool;
}
