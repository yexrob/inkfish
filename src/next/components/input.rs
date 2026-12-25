use std::cell::Cell;
use std::rc::Rc;

use super::Draft;
use crate::next::text::Editing;
use crate::next::{Element, Handled, KeyPress, Scope, State, Style, Text, View, component};

type KeyHandler = Rc<dyn Fn(&KeyPress) -> Handled>;

/// A box to type in.
///
/// Its text is a [`Draft`] the app keeps in a state, to read, clear or fill
/// when it wants. Keys the box has no use for go on to the views around it:
/// Enter to send, Esc, and Up on the first row or Down on the last one, for
/// instance to go through what was sent before.
///
/// Besides the usual keys, it knows Ctrl+A and Ctrl+E for the ends of a line,
/// Alt or Ctrl with the arrows, or Alt+B and Alt+F, for words, Ctrl+W, Ctrl+U,
/// Ctrl+K and Alt+D to cut and Ctrl+Y to put back what was cut.
#[derive(Clone)]
pub struct Input {
    draft: State<Draft>,
    placeholder: Rc<str>,
    rows: Option<u16>,
    focus: bool,
    style: Style,
    on_key: Option<KeyHandler>,
}

impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        let same_handler = match (&self.on_key, &other.on_key) {
            (Some(one), Some(other)) => Rc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        same_handler
            && self.draft == other.draft
            && self.placeholder == other.placeholder
            && self.rows == other.rows
            && self.focus == other.focus
            && self.style == other.style
    }
}

impl Input {
    /// A box for one line. Line breaks pasted into it become spaces.
    pub fn new(draft: State<Draft>) -> Self {
        Self {
            draft,
            placeholder: Rc::default(),
            rows: None,
            focus: true,
            style: Style::new(),
            on_key: None,
        }
    }

    /// Lets the text have several lines, and the box grow up to `rows` rows.
    /// What is more scrolls.
    ///
    /// Alt+Enter, Ctrl+J, Shift+Enter in terminals that tell it from Enter,
    /// and Enter after a backslash begin a new line.
    pub fn rows(mut self, rows: u16) -> Self {
        self.rows = Some(rows.max(1));
        self
    }

    /// Shows this while there is no text.
    pub fn placeholder(mut self, placeholder: impl Into<Rc<str>>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Whether what is typed goes here; it does unless told otherwise. See
    /// [`View::focus`].
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    /// Sets how the text looks.
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// Offers every key to `f` before the box takes it, such as the arrows
    /// while suggestions are on the screen.
    pub fn on_key(mut self, f: impl Fn(&KeyPress) -> Handled + 'static) -> Self {
        self.on_key = Some(Rc::new(f));
        self
    }
}

impl From<Input> for Element {
    fn from(input: Input) -> Self {
        component(show, input)
    }
}

fn show(cx: &mut Scope, input: &Input) -> Element {
    let columns = cx.use_memo((), || Cell::new(usize::MAX));
    let Input {
        draft,
        rows,
        focus,
        ref on_key,
        ..
    } = *input;
    let editing = Editing {
        columns: columns.clone(),
        on_click: Box::new(move |offset| draft.update(|draft| draft.move_to(offset))),
    };
    let text = draft.with(|draft| {
        let text = if draft.is_empty() {
            Text::new(input.placeholder.clone()).dim()
        } else {
            Text::new(draft.text()).style(input.style.clone())
        };
        text.cursor(focus.then_some(draft.cursor()))
            .editing(editing)
    });
    let first = on_key.clone();
    let on_key = move |key: &KeyPress| {
        if first
            .as_ref()
            .is_some_and(|first| first(key) == Handled::Yes)
        {
            return Handled::Yes;
        }
        let columns = rows.map(|_| columns.get());
        if draft.change(|draft| draft.key(key, columns)) {
            Handled::Yes
        } else {
            Handled::No
        }
    };
    let on_paste = move |text: &str| {
        draft.update(|draft| match rows {
            Some(_) => draft.insert(text),
            None => draft.insert(&text.replace('\n', " ")),
        });
        Handled::Yes
    };
    View::column()
        .full_width()
        .max_height(rows.unwrap_or(1))
        .clip()
        .focus(focus)
        .on_key(on_key)
        .on_paste(on_paste)
        .child(text)
        .into()
}
