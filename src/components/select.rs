use std::rc::Rc;

use crate::Color;
use crate::{Element, Handled, Inset, KeyPress, State, Style, Text, View};

/// One of the things a [`Select`] offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice<T> {
    value: T,
    label: Rc<str>,
    hint: Rc<str>,
}

impl<T> Choice<T> {
    /// Offers `value` as `label`.
    pub fn new(value: T, label: impl Into<Rc<str>>) -> Self {
        Self {
            value,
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

/// A list to pick one thing from.
///
/// The arrows, or Ctrl+P and Ctrl+N, move the mark, which goes around at the
/// ends; Home and End move it there. Enter picks what is marked and a click
/// the choice on that row. All other keys go on to the views around it, among
/// them Esc to close it.
#[derive(Clone)]
pub struct Select<T> {
    marked: State<Option<T>>,
    choices: Rc<[Choice<T>]>,
    rows: Option<u16>,
    numbered: bool,
    focus: bool,
    mark_style: Style,
    on_pick: Rc<dyn Fn(T)>,
}

impl<T: Clone + PartialEq + 'static> Select<T> {
    /// Offers `choices`. `on_pick` gets the value of what is picked.
    ///
    /// The one with the value in `marked` is marked, wherever it is among
    /// them, or the first one when there is none.
    pub fn new(
        marked: State<Option<T>>,
        choices: impl IntoIterator<Item = Choice<T>>,
        on_pick: impl Fn(T) + 'static,
    ) -> Self {
        Self {
            marked,
            choices: choices.into_iter().collect(),
            rows: None,
            numbered: false,
            focus: true,
            mark_style: Style::new().fg(Color::Cyan).bold(),
            on_pick: Rc::new(on_pick),
        }
    }

    /// Shows no more than `rows` rows at once, with a scrollbar when there are
    /// more. The marked choice stays in sight.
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

    /// Sets how the marked choice looks.
    pub fn mark_style(mut self, style: Style) -> Self {
        self.mark_style = style;
        self
    }

    /// The place of the marked choice.
    fn at(&self) -> usize {
        let at = self.marked.with(|marked| {
            let marked = marked.as_ref()?;
            self.choices
                .iter()
                .position(|choice| choice.value == *marked)
        });
        at.unwrap_or(0)
    }

    fn mark(&self, at: usize) {
        self.marked.set(Some(self.choices[at].value.clone()));
    }

    fn pick(&self, at: usize) {
        self.mark(at);
        (self.on_pick)(self.choices[at].value.clone());
    }

    /// What the keys do here, for a view that has the focus instead: such as
    /// the [`super::Input`] these are suggestions for. Home and End are left
    /// to it.
    pub fn keys(&self) -> impl Fn(&KeyPress) -> Handled + 'static {
        let select = self.clone();
        move |key| select.key(key)
    }

    fn key(&self, key: &KeyPress) -> Handled {
        let count = self.choices.len();
        let Some(last) = count.checked_sub(1) else {
            return Handled::No;
        };
        let digit = key.text().filter(|_| self.numbered);
        let digit = digit.and_then(|text| text.parse::<usize>().ok());
        if key.is("up") || key.is("ctrl+p") {
            self.mark(self.at().checked_sub(1).unwrap_or(last));
        } else if key.is("down") || key.is("ctrl+n") {
            self.mark((self.at() + 1) % count);
        } else if key.is("enter") {
            self.pick(self.at());
        } else if let Some(number) = digit.filter(|number| (1..=count.min(9)).contains(number)) {
            self.pick(number - 1);
        } else {
            return Handled::No;
        }
        Handled::Yes
    }

    /// The keys that are for the choices only when these have the focus.
    fn focused_key(&self, key: &KeyPress) -> Handled {
        let at = match self.choices.len().checked_sub(1) {
            Some(_) if key.is("home") => 0,
            Some(last) if key.is("end") => last,
            _ => return self.key(key),
        };
        self.mark(at);
        Handled::Yes
    }

    fn row(&self, at: usize, is_marked: bool) -> [View; 2] {
        let choice = &self.choices[at];
        let clickable = |view: View| {
            let select = self.clone();
            view.on_click(move || select.pick(at))
        };
        let style = if is_marked {
            self.mark_style.clone()
        } else {
            Style::new()
        };
        let label = Text::new(choice.label.clone()).style(style.clone());
        let mark = if is_marked { "❯ " } else { "  " };
        let mark = if self.numbered {
            let digits = self.choices.len().to_string().len();
            format!("{mark}{:>digits$}. ", at + 1)
        } else {
            mark.to_owned()
        };
        // Over the whole row, also where there is no text.
        let row = View::row().width(u16::MAX).absolute(Inset {
            top: Some(0),
            bottom: Some(0),
            left: Some(0),
            right: None,
        });
        let label = View::row()
            .reveal(is_marked)
            .child(Text::new(mark).style(style).rigid())
            .child(label)
            .child(clickable(row));
        let hint = View::row().child(Text::new(choice.hint.clone()).dim());
        [label, clickable(hint)]
    }
}

impl<T: Clone + PartialEq + 'static> From<Select<T>> for Element {
    fn from(select: Select<T>) -> Self {
        let marked = select.at();
        let rows = (0..select.choices.len()).flat_map(|at| select.row(at, at == marked));
        let grid = View::grid(2).gap_x(2).children(rows);
        let keys = select.clone();
        let mut view = View::column()
            .focus(select.focus && !select.choices.is_empty())
            .on_key(move |key| keys.focused_key(key))
            .clip()
            .child(grid);
        if let Some(rows) = select.rows {
            view = view.max_height(rows).scrollbar();
        }
        view.into()
    }
}
