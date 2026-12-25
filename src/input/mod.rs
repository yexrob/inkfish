//! Turns what a terminal sends into keys, pastes and mouse events.

pub(crate) mod keypress;
pub(crate) mod parser;

/// A mouse button reported by the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    /// Left button.
    Left,
    /// Middle button.
    Middle,
    /// Right button.
    Right,
}

/// The action in an SGR mouse report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    /// A button was pressed.
    Press(MouseButton),
    /// A button was released. Reports with no button identity use Left.
    Release(MouseButton),
    /// Pointer motion while a button is held.
    Drag(MouseButton),
    /// Pointer motion with no button held.
    Move,
    /// The wheel moved up.
    WheelUp,
    /// The wheel moved down.
    WheelDown,
    /// The wheel moved left.
    WheelLeft,
    /// The wheel moved right.
    WheelRight,
}

/// What the mouse did, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    /// The reported action.
    pub kind: MouseKind,
    /// Columns from the left edge, from zero.
    pub x: i32,
    /// Rows from the top, from zero.
    pub y: i32,
    /// Set when the Control modifier is present.
    pub ctrl: bool,
    /// Set when Shift is present.
    pub shift: bool,
    /// Set for Meta or Alt/Option.
    pub meta: bool,
}

/// The event kind reported by the kitty keyboard protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyEventType {
    /// The key was pressed.
    Press,
    /// The held key repeated.
    Repeat,
    /// The key was released.
    Release,
}
