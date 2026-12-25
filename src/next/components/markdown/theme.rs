use crate::Color;
use crate::next::Style;

/// How a [`super::Markdown`] document looks. The default keeps to the colors
/// of the terminal's own palette, for dark and light backgrounds alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownTheme {
    /// Headings of the first level.
    pub title: Style,
    /// Headings of the second level.
    pub section: Style,
    /// Headings of all levels below.
    pub heading: Style,
    /// Code within a line.
    pub code: Style,
    /// Blocks of code, below the colors of the language.
    pub code_block: Style,
    /// The name of the language above a block of code.
    pub language: Style,
    /// The text of a link.
    pub link: Style,
    /// The address of a link; see [`Self::show_addresses`].
    pub address: Style,
    /// The line beside a quote.
    pub quote: Style,
    /// Bullets and numbers of lists.
    pub marker: Style,
    /// The box of a task that is done.
    pub done: Style,
    /// The box of a task that is not.
    pub open: Style,
    /// Lines across the document and below the head of a table.
    pub rule: Style,
    /// The cells in the head of a table.
    pub table_head: Style,
    /// HTML, which shows as it is written.
    pub html: Style,
    /// The line beside a `[!NOTE]`, and its title, like the four below.
    pub note: Style,
    /// See [`Self::note`].
    pub tip: Style,
    /// See [`Self::note`].
    pub important: Style,
    /// See [`Self::note`].
    pub warning: Style,
    /// See [`Self::note`].
    pub caution: Style,
    /// Whether the address of a link stands after its text. A terminal that
    /// supports links opens them either way; others show no address without.
    pub show_addresses: bool,
}

impl Default for MarkdownTheme {
    fn default() -> Self {
        let plain = Style::new;
        Self {
            title: plain().bold().underline(),
            section: plain().bold(),
            heading: plain().bold().dim(),
            code: plain().fg(Color::Cyan),
            code_block: plain(),
            language: plain().dim(),
            link: plain().fg(Color::Blue).underline(),
            address: plain().dim(),
            quote: plain().dim(),
            marker: plain().dim(),
            done: plain().fg(Color::Green),
            open: plain().dim(),
            rule: plain().dim(),
            table_head: plain().bold(),
            html: plain().dim(),
            note: plain().fg(Color::Blue),
            tip: plain().fg(Color::Green),
            important: plain().fg(Color::Magenta),
            warning: plain().fg(Color::Yellow),
            caution: plain().fg(Color::Red),
            show_addresses: false,
        }
    }
}
