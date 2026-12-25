//! What each language looks like.

#[cfg(not(feature = "highlight"))]
pub(super) use nobody::Progress;
#[cfg(feature = "highlight")]
pub(super) use somebody::Progress;

#[cfg(not(feature = "highlight"))]
mod nobody {
    use crate::Color;
    use crate::next::Attrs;

    #[derive(Clone, Default)]
    pub(in crate::next::highlight) struct Progress(());

    impl Progress {
        pub(in crate::next::highlight) fn line(
            &mut self,
            _language: &str,
            _line: &str,
            _piece: impl FnMut(usize, Option<Color>, Attrs),
        ) -> Option<()> {
            None
        }
    }
}

#[cfg(feature = "highlight")]
mod somebody {
    use std::path::Path;
    use std::sync::LazyLock;

    use syntect::highlighting::{
        FontStyle, HighlightIterator, HighlightState, Highlighter, Style, StyleModifier, Theme,
        ThemeItem,
    };
    use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
    use two_face::theme::EmbeddedThemeName;

    use crate::Color;
    use crate::next::Attrs;

    static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
    /// The colors of the terminal itself, which suit its background.
    static THEME: LazyLock<Theme> = LazyLock::new(|| {
        let themes = two_face::theme::extra();
        let mut theme = themes.get(EmbeddedThemeName::Ansi).clone();
        // The theme has comments in the green of strings. Among items that fit
        // a scope equally well the first one wins.
        let comment = ThemeItem {
            scope: "comment, punctuation.definition.comment"
                .parse()
                .expect("the selector is valid"),
            style: StyleModifier {
                foreground: Some(DIM),
                ..StyleModifier::default()
            },
        };
        theme.scopes.insert(0, comment);
        theme
    });
    /// Stands for the terminal's default color, dimmed.
    const DIM: syntect::highlighting::Color = syntect::highlighting::Color {
        r: 0,
        g: 0,
        b: 0,
        a: 2,
    };

    /// syntect takes up to 6 ms on a line of 1000 bytes, and the time grows
    /// faster than the length. Longer lines stay plain.
    const LONGEST_LINE: usize = 1000;

    /// Where in a text the highlighter is, between two lines.
    #[derive(Clone, Default)]
    pub(in crate::next::highlight) struct Progress(Option<(ParseState, HighlightState)>);

    impl Progress {
        /// Goes over the next line and tells the length and look of each
        /// piece. `None` when the language is unknown.
        pub(in crate::next::highlight) fn line(
            &mut self,
            language: &str,
            line: &str,
            mut piece: impl FnMut(usize, Option<Color>, Attrs),
        ) -> Option<()> {
            let highlighter = Highlighter::new(&THEME);
            let (parse, highlight) = match &mut self.0 {
                Some(state) => state,
                empty => empty.insert((
                    ParseState::new(syntax(language)?),
                    HighlightState::new(&highlighter, ScopeStack::new()),
                )),
            };
            if line.len() > LONGEST_LINE {
                piece(line.len(), None, Attrs::NONE);
                return Some(());
            }
            let changes = parse.parse_line(line, &SYNTAXES).ok()?;
            for (style, text) in HighlightIterator::new(highlight, &changes, line, &highlighter) {
                piece(text.len(), color(style), attrs(style));
            }
            Some(())
        }
    }

    /// Looks a language up by its name, or by the name of a file.
    fn syntax(language: &str) -> Option<&'static SyntaxReference> {
        let path = Path::new(language);
        let name = path.file_name()?.to_str()?;
        let extension = path.extension().and_then(|extension| extension.to_str());
        [Some(name), extension]
            .into_iter()
            .flatten()
            .find_map(|token| SYNTAXES.find_syntax_by_token(token))
    }

    /// bat's terminal themes keep a palette index in red with alpha 0, and use
    /// alpha 1 for the terminal's default color.
    fn color(style: Style) -> Option<Color> {
        let color = style.foreground;
        match color.a {
            0 => Some(Color::Ansi256(color.r)),
            _ if color == DIM => None,
            1 => None,
            _ => Some(Color::Rgb(color.r, color.g, color.b)),
        }
    }

    fn attrs(style: Style) -> Attrs {
        let dim = if style.foreground == DIM {
            Attrs::DIM
        } else {
            Attrs::NONE
        };
        [
            (FontStyle::BOLD, Attrs::BOLD),
            (FontStyle::ITALIC, Attrs::ITALIC),
            (FontStyle::UNDERLINE, Attrs::UNDERLINE),
        ]
        .into_iter()
        .filter(|(set, _)| style.font_style.contains(*set))
        .fold(dim, |attrs, (_, attr)| attrs | attr)
    }
}
