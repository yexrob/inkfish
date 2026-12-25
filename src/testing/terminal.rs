//! A terminal in memory.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::terminal::Terminal;

/// A terminal that keeps what is written to it. Clones share it.
#[derive(Clone)]
pub struct TestTerminal {
    writes: Rc<RefCell<Vec<String>>>,
    size: Rc<Cell<(u16, u16)>>,
    cell_pixels: Rc<Cell<Option<(u16, u16)>>>,
    tmux: bool,
}

impl TestTerminal {
    /// Creates a terminal with these dimensions.
    pub fn new(columns: u16, rows: u16) -> Self {
        Self {
            writes: Rc::default(),
            size: Rc::new(Cell::new((columns, rows))),
            cell_pixels: Rc::default(),
            tmux: false,
        }
    }

    /// Sets the width and height of a cell in pixels, unknown by default.
    pub fn with_cell_pixels(self, width: u16, height: u16) -> Self {
        self.cell_pixels.set(Some((width, height)));
        self
    }

    /// Runs inside tmux.
    pub fn with_tmux(mut self) -> Self {
        self.tmux = true;
        self
    }

    /// Changes the size. Apps hear of it from the driver.
    pub(crate) fn resize(&self, columns: u16, rows: u16) {
        self.size.set((columns, rows));
    }

    /// One string per write, in order.
    pub fn writes(&self) -> Vec<String> {
        self.writes.borrow().clone()
    }
}

impl Terminal for TestTerminal {
    fn write(&mut self, bytes: &[u8], _restore: &[u8]) {
        if !bytes.is_empty() {
            let text = std::str::from_utf8(bytes).expect("terminal output is UTF-8");
            self.writes.borrow_mut().push(text.to_owned());
        }
    }

    fn restore(&mut self, bytes: &[u8]) {
        self.write(bytes, &[]);
    }

    fn set_raw_mode(&mut self, _enabled: bool) {}

    fn stop_process(&mut self) {}

    fn take_error(&mut self) -> Option<std::io::Error> {
        None
    }

    fn size(&self) -> Option<(u16, u16)> {
        Some(self.size.get())
    }

    fn cell_pixels(&self) -> Option<(u16, u16)> {
        self.cell_pixels.get()
    }

    fn tmux(&self) -> bool {
        self.tmux
    }

    fn graphics_allowed(&self) -> bool {
        true
    }
}
