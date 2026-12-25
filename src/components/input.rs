use std::rc::Rc;

use super::Draft;
use crate::text::{Editing, Pane};
use crate::{Element, Handled, KeyPress, Scope, State, Style, Text, View, Wrap, component};

type KeyHandler = Rc<dyn Fn(&KeyPress) -> Handled>;

/// A box to type in.
///
/// Its text is a [`Draft`] the app keeps in a state, to read, clear or fill
/// when it wants. Keys the box has no use for go on to the views around it:
/// Enter to send, Esc, and Up on the first row or Down on the last one, for
/// instance to go through what was sent before.
///
/// | Keys | What they do |
/// |---|---|
/// | arrows, Ctrl+B, F, P, N | move by characters and rows |
/// | Alt or Ctrl with ← →, Alt+B, Alt+F | move by words |
/// | Home, End, Ctrl+A, Ctrl+E | go to the ends of the line |
/// | Ctrl+Home, Ctrl+End | go to the ends of the text |
/// | Backspace, Delete, Ctrl+D | delete a character |
/// | Ctrl+W, Alt+D, Alt or Ctrl with Backspace or Delete | cut a word |
/// | Ctrl+U, Ctrl+K | cut to the start or the end of the line |
/// | Ctrl+Y | put back what was cut |
///
/// Moving and deleting are of no use where there is nothing that way, so in an
/// empty box these keys do what the app wants. A key it wants at any time is
/// for [`Self::before_key`].
#[derive(Clone)]
pub struct Input {
    draft: State<Draft>,
    placeholder: Rc<str>,
    rows: Option<u16>,
    focus: bool,
    style: Style,
    before_key: Option<KeyHandler>,
}

impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        let same_handler = match (&self.before_key, &other.before_key) {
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
    /// A box for one line. What does not fit scrolls sideways, and line breaks
    /// pasted into it become spaces.
    pub fn new(draft: State<Draft>) -> Self {
        Self {
            draft,
            placeholder: Rc::default(),
            rows: None,
            focus: true,
            style: Style::new(),
            before_key: None,
        }
    }

    /// Lets the text have several lines, and the box grow up to `rows` rows.
    /// What is more scrolls, with a scrollbar beside it, and the wheel moves
    /// the cursor there.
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
    /// while suggestions are on the screen. Keys the box has no use for are
    /// for [`View::on_key`] of a view around it.
    pub fn before_key(mut self, f: impl Fn(&KeyPress) -> Handled + 'static) -> Self {
        self.before_key = Some(Rc::new(f));
        self
    }
}

impl From<Input> for Element {
    fn from(input: Input) -> Self {
        component(show, input)
    }
}

fn show(cx: &mut Scope, input: &Input) -> Element {
    let pane = cx.use_memo((), Pane::default);
    let Input {
        draft,
        rows,
        focus,
        ref before_key,
        ..
    } = *input;
    let editing = Editing {
        pane: pane.clone(),
        on_click: Box::new(move |offset| draft.update(|draft| draft.move_to(offset))),
    };
    let text = draft.with(|draft| {
        let text = if draft.is_empty() {
            Text::new(input.placeholder.clone()).dim()
        } else {
            Text::new(draft.text()).style(input.style.clone())
        };
        text.cursor(focus.then_some(draft.cursor()))
            .wrap(rows.map_or(Wrap::Clip, |_| Wrap::Word))
            .editing(editing)
    });
    let before_key = before_key.clone();
    let wheel_pane = pane.clone();
    let on_key = move |key: &KeyPress| {
        if before_key
            .as_ref()
            .is_some_and(|before_key| before_key(key) == Handled::Yes)
        {
            return Handled::Yes;
        }
        let columns = rows.map(|_| pane.columns.get());
        if draft.change(|draft| draft.edit(key, columns)) {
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
    let view = match rows {
        Some(rows) => View::column()
            .max_height(rows)
            .scrollbar()
            .on_wheel(move |row| {
                // Without the focus there is no cursor to keep in sight.
                if focus {
                    draft.update(|draft| draft.move_to_row(row, wheel_pane.columns.get()));
                }
            }),
        None => View::column().max_height(1).clip(),
    };
    view.full_width()
        .focus(focus)
        .on_key(on_key)
        .on_paste(on_paste)
        .child(text)
        .into()
}
