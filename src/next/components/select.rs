use std::rc::Rc;

use crate::Color;
use crate::next::{Element, Handled, KeyPress, State, Style, Text, View};

/// One of the things a [`Select`] offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    label: Rc<str>,
    hint: Rc<str>,
}

impl Choice {
    /// A choice called `label`.
    pub fn new(label: impl Into<Rc<str>>) -> Self {
        Self {
            label: label.into(),
            hint: Rc::default(),
        }
    }

    /// Says more about it, beside the label.
    pub fn hint(mut self, hint: impl Into<Rc<str>>) -> Self {
        self.hint = hint.into();
        self
    }
}

impl From<&str> for Choice {
    fn from(label: &str) -> Self {
        Self::new(label)
    }
}

impl From<String> for Choice {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

/// A list to pick one thing from.
///
/// The arrows, or Ctrl+P and Ctrl+N, move the mark, which goes around at the
/// ends. Enter picks what is marked and a click what is clicked. All other
/// keys go on to the views around it, among them Esc.
#[derive(Clone)]
pub struct Select {
    marked: State<usize>,
    choices: Rc<[Choice]>,
    rows: Option<u16>,
    numbered: bool,
    focus: bool,
    color: Color,
    on_pick: Rc<dyn Fn(usize)>,
}

impl Select {
    /// Offers `choices`, the one at the index `marked` being marked. `on_pick`
    /// gets the index of what is picked.
    pub fn new<C: Into<Choice>>(
        marked: State<usize>,
        choices: impl IntoIterator<Item = C>,
        on_pick: impl Fn(usize) + 'static,
    ) -> Self {
        Self {
            marked,
            choices: choices.into_iter().map(Into::into).collect(),
            rows: None,
            numbered: false,
            focus: true,
            color: Color::Cyan,
            on_pick: Rc::new(on_pick),
        }
    }

    /// Shows no more than `rows` rows at once. The marked choice stays in
    /// sight.
    pub fn rows(mut self, rows: u16) -> Self {
        self.rows = Some(rows.max(1));
        self
    }

    /// Numbers the choices. The keys 1 to 9 pick the first ones.
    pub fn numbered(mut self) -> Self {
        self.numbered = true;
        self
    }

    /// Whether key presses go here; they do unless told otherwise. See
    /// [`View::focus`].
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    /// Sets the color of the marked choice.
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// What the keys do here, for a view that has the focus instead: such as
    /// the [`super::Input`] these are suggestions for.
    pub fn keys(&self) -> impl Fn(&KeyPress) -> Handled + 'static {
        let Self {
            marked, numbered, ..
        } = *self;
        let on_pick = self.on_pick.clone();
        let count = self.choices.len();
        move |key| {
            let Some(last) = count.checked_sub(1) else {
                return Handled::No;
            };
            let at = marked.with(|&at| at.min(last));
            let digit = key.text().filter(|_| numbered);
            let digit = digit.and_then(|text| text.parse::<usize>().ok());
            if key.is("up") || key.is("ctrl+p") {
                marked.set(at.checked_sub(1).unwrap_or(last));
            } else if key.is("down") || key.is("ctrl+n") {
                marked.set(if at == last { 0 } else { at + 1 });
            } else if key.is("home") {
                marked.set(0);
            } else if key.is("end") {
                marked.set(last);
            } else if key.is("enter") {
                on_pick(at);
            } else if let Some(number) = digit.filter(|number| (1..=count.min(9)).contains(number))
            {
                marked.set(number - 1);
                on_pick(number - 1);
            } else {
                return Handled::No;
            }
            Handled::Yes
        }
    }

    fn row(&self, index: usize, choice: &Choice, is_marked: bool) -> [View; 2] {
        let marked = self.marked;
        let cell = |text: Text| {
            let on_pick = self.on_pick.clone();
            View::row().child(text).on_click(move || {
                marked.set(index);
                on_pick(index);
            })
        };
        let style = if is_marked {
            Style::new().fg(self.color).bold()
        } else {
            Style::new()
        };
        let label = Text::new(choice.label.clone()).style(style.clone());
        let mark = if is_marked { "❯ " } else { "  " };
        let mark = if self.numbered {
            let digits = self.choices.len().to_string().len();
            format!("{mark}{:>digits$}. ", index + 1)
        } else {
            mark.to_owned()
        };
        let label = cell(Text::new(mark).style(style).rigid()).child(label);
        [
            label.reveal(is_marked),
            cell(Text::new(choice.hint.clone()).dim()),
        ]
    }
}

impl From<Select> for Element {
    fn from(select: Select) -> Self {
        let last = select.choices.len().saturating_sub(1);
        let marked = select.marked.with(|&at| at.min(last));
        let rows = select.choices.iter().enumerate();
        let rows = rows.flat_map(|(at, choice)| select.row(at, choice, at == marked));
        let grid = View::grid(2).gap_x(2).children(rows);
        let mut view = View::column()
            .focus(select.focus && !select.choices.is_empty())
            .on_key(select.keys())
            .clip()
            .child(grid);
        if let Some(rows) = select.rows {
            view = view.max_height(rows);
        }
        view.into()
    }
}
