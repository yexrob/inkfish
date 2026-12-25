use std::ops::BitOr;
use std::rc::Rc;

use crate::Color;

/// Text attributes as a bit set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Attrs(u16);

impl Attrs {
    /// No attributes.
    pub const NONE: Self = Self(0);
    /// Heavier strokes.
    pub const BOLD: Self = Self(1);
    /// Fainter color.
    pub const DIM: Self = Self(1 << 1);
    /// Slanted glyphs.
    pub const ITALIC: Self = Self(1 << 2);
    /// A line below the glyph.
    pub const UNDERLINE: Self = Self(1 << 3);
    /// Foreground and background swapped.
    pub const INVERSE: Self = Self(1 << 4);
    /// A line through the glyph.
    pub const STRIKETHROUGH: Self = Self(1 << 5);

    /// Whether every attribute of `other` is set.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub(super) fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub(super) fn sgr(self) -> impl Iterator<Item = &'static str> {
        [
            (Self::BOLD, "1"),
            (Self::DIM, "2"),
            (Self::ITALIC, "3"),
            (Self::UNDERLINE, "4"),
            (Self::INVERSE, "7"),
            (Self::STRIKETHROUGH, "9"),
        ]
        .into_iter()
        .filter(move |(attr, _)| self.contains(*attr))
        .map(|(_, code)| code)
    }
}

impl BitOr for Attrs {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// How a run of text looks. Unset colors show what lies below.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    /// Foreground color.
    pub fg: Option<Color>,
    /// Background color.
    pub bg: Option<Color>,
    /// Bold, italic and the like.
    pub attrs: Attrs,
    /// Hyperlink target.
    pub link: Option<Rc<str>>,
}

impl Style {
    /// Plain text.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the foreground color.
    pub fn fg(mut self, color: Color) -> Self {
        self.fg = Some(color);
        self
    }

    /// Sets the background color.
    pub fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }

    /// Adds attributes.
    pub fn attrs(mut self, attrs: Attrs) -> Self {
        self.attrs = self.attrs | attrs;
        self
    }

    /// Adds [`Attrs::BOLD`].
    pub fn bold(self) -> Self {
        self.attrs(Attrs::BOLD)
    }

    /// Adds [`Attrs::DIM`].
    pub fn dim(self) -> Self {
        self.attrs(Attrs::DIM)
    }

    /// Adds [`Attrs::ITALIC`].
    pub fn italic(self) -> Self {
        self.attrs(Attrs::ITALIC)
    }

    /// Adds [`Attrs::UNDERLINE`].
    pub fn underline(self) -> Self {
        self.attrs(Attrs::UNDERLINE)
    }

    /// Links the text to `target` in terminals that support OSC 8.
    pub fn link(mut self, target: impl Into<Rc<str>>) -> Self {
        self.link = Some(target.into());
        self
    }

    /// This style with the values set in `top` laid over it.
    pub fn under(&self, top: &Self) -> Self {
        Self {
            fg: top.fg.or(self.fg),
            bg: top.bg.or(self.bg),
            attrs: self.attrs | top.attrs,
            link: top.link.clone().or_else(|| self.link.clone()),
        }
    }
}
