//! What components return.

use std::any::{Any, TypeId};
use std::marker::PhantomData;
use std::rc::Rc;

use taffy::prelude::{
    AlignItems, Dimension, Display, FlexDirection, JustifyContent, LengthPercentage,
    LengthPercentageAuto, MaxTrackSizingFunction, MinTrackSizingFunction, Position, Rect, Size,
    TaffyAuto, TaffyMaxContent, TaffyZero, minmax,
};

use crate::event::{Handled, KeyPress};
use crate::hooks::Scope;
use crate::image::Image;
use crate::list::List;
use crate::style::Style;
use crate::text::{Spans, Text};
use crate::{BorderStyle, Color};

/// What tells an element from its siblings. A number and its digits are the
/// same key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key(String);

impl From<String> for Key {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for Key {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<&String> for Key {
    fn from(value: &String) -> Self {
        Self(value.clone())
    }
}

macro_rules! integer_keys {
    ($($integer:ty),*) => {$(impl From<$integer> for Key {
        fn from(value: $integer) -> Self {
            Self(value.to_string())
        }
    })*};
}

integer_keys!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

/// A piece of the interface, made from a [`View`], [`Text`], [`Image`],
/// [`List`] or [`component`]. `None` and `()` show nothing but keep their place among
/// their siblings; a `Vec` stands for its members.
pub struct Element {
    pub(crate) key: Option<Key>,
    pub(crate) content: Content,
}

pub(crate) enum Content {
    Empty,
    Fragment(Vec<Element>),
    View(Box<View>),
    Text(Text),
    Image(Image),
    List(Rc<List>),
    Component(Rc<dyn Component>),
}

impl Element {
    fn new(content: Content) -> Self {
        Self { key: None, content }
    }

    /// Ties the element to its state when siblings move, appear or go away.
    pub fn key(mut self, key: impl Into<Key>) -> Self {
        self.key = Some(key.into());
        self
    }
}

impl From<()> for Element {
    fn from((): ()) -> Self {
        Self::new(Content::Empty)
    }
}

impl From<Text> for Element {
    fn from(text: Text) -> Self {
        Self::new(Content::Text(text))
    }
}

impl From<Image> for Element {
    fn from(image: Image) -> Self {
        Self::new(Content::Image(image))
    }
}

impl From<Spans> for Element {
    fn from(spans: Spans) -> Self {
        Text::from(spans).into()
    }
}

impl From<&str> for Element {
    fn from(text: &str) -> Self {
        Text::new(text).into()
    }
}

impl From<String> for Element {
    fn from(text: String) -> Self {
        Text::new(text).into()
    }
}

impl From<View> for Element {
    fn from(view: View) -> Self {
        Self::new(Content::View(Box::new(view)))
    }
}

impl From<List> for Element {
    fn from(list: List) -> Self {
        Self::new(Content::List(Rc::new(list)))
    }
}

impl<E: Into<Element>> From<Option<E>> for Element {
    fn from(element: Option<E>) -> Self {
        element.map_or_else(|| ().into(), Into::into)
    }
}

impl<E: Into<Element>> From<Vec<E>> for Element {
    fn from(elements: Vec<E>) -> Self {
        Self::new(Content::Fragment(
            elements.into_iter().map(Into::into).collect(),
        ))
    }
}

/// A component with its props.
pub(crate) trait Component {
    fn render(&self, cx: &mut Scope) -> Element;
    /// Which function this is; state survives only while it stays the same.
    fn identity(&self) -> TypeId;
    fn props(&self) -> &dyn Any;
    fn same_props(&self, other: &dyn Component) -> bool;
}

struct Function<F, P> {
    props: P,
    f: F,
}

impl<F, P> Component for Function<F, P>
where
    F: Fn(&mut Scope, &P) -> Element + 'static,
    P: PartialEq + 'static,
{
    fn render(&self, cx: &mut Scope) -> Element {
        (self.f)(cx, &self.props)
    }

    fn identity(&self) -> TypeId {
        TypeId::of::<PhantomData<(F, P)>>()
    }

    fn props(&self) -> &dyn Any {
        &self.props
    }

    fn same_props(&self, other: &dyn Component) -> bool {
        other.props().downcast_ref() == Some(&self.props)
    }
}

/// A component: a function from hooks and props to elements. It renders
/// again when its state changes or it is given different props.
///
/// `f` cannot capture anything; pass what it needs as props.
pub fn component<F, P>(f: F, props: P) -> Element
where
    F: Fn(&mut Scope, &P) -> Element + 'static,
    P: PartialEq + 'static,
{
    const {
        assert!(
            size_of::<F>() == 0,
            "a component function cannot capture values; pass them as props"
        );
    }
    Element::new(Content::Component(Rc::new(Function { props, f })))
}

/// Where children sit across their view's direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// At the start.
    Start,
    /// In the middle.
    Center,
    /// At the end.
    End,
    /// From start to end.
    Stretch,
}

/// How children share the space left along their view's direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Justify {
    /// All of it after them.
    Start,
    /// Half on either side.
    Center,
    /// All of it before them.
    End,
    /// Between them.
    Between,
}

/// Distances from the edges of the enclosing view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inset {
    /// From the top edge.
    pub top: Option<u16>,
    /// From the right edge.
    pub right: Option<u16>,
    /// From the bottom edge.
    pub bottom: Option<u16>,
    /// From the left edge.
    pub left: Option<u16>,
}

pub(crate) type KeyHandler = Rc<dyn Fn(&KeyPress) -> Handled>;
pub(crate) type PasteHandler = Rc<dyn Fn(&str) -> Handled>;
pub(crate) type ClickHandler = Rc<dyn Fn()>;
pub(crate) type WheelHandler = Rc<dyn Fn(usize)>;

/// What a view is besides its layout and children.
#[derive(Clone, Default)]
pub(crate) struct Look {
    pub(crate) border: Option<(BorderStyle, Style)>,
    pub(crate) bar: Option<(char, Style)>,
    pub(crate) rule: Option<(char, Style)>,
    pub(crate) bg: Option<Color>,
    pub(crate) clip: bool,
    pub(crate) scrollbar: bool,
    pub(crate) focus: bool,
    pub(crate) guard: bool,
    pub(crate) reveal: bool,
    pub(crate) sealed: Option<usize>,
    pub(crate) on_key: Option<KeyHandler>,
    pub(crate) on_paste: Option<PasteHandler>,
    pub(crate) on_click: Option<ClickHandler>,
    pub(crate) on_wheel: Option<WheelHandler>,
}

/// A box, laid out by the rules of CSS: a flexbox, or a grid.
pub struct View {
    pub(crate) layout: taffy::Style,
    pub(crate) look: Look,
    pub(crate) children: Vec<Element>,
}

fn cells(value: u16) -> LengthPercentage {
    LengthPercentage::length(f32::from(value))
}

impl View {
    fn new(direction: FlexDirection) -> Self {
        Self {
            layout: taffy::Style {
                flex_direction: direction,
                ..Default::default()
            },
            look: Look::default(),
            children: Vec::new(),
        }
    }

    /// Children side by side.
    pub fn row() -> Self {
        Self::new(FlexDirection::Row)
    }

    /// Children below each other.
    pub fn column() -> Self {
        Self::new(FlexDirection::Column)
    }

    /// Children in rows of so many `columns`, which line up across the rows.
    ///
    /// A column is as wide as its widest child. When that is too much, the
    /// columns share the width equally, but none gets more than it needs.
    pub fn grid(columns: usize) -> Self {
        let mut view = Self::new(FlexDirection::Row);
        let column = minmax(
            MinTrackSizingFunction::ZERO,
            MaxTrackSizingFunction::MAX_CONTENT,
        );
        view.layout.display = Display::Grid;
        view.layout.grid_template_columns = vec![column; columns.max(1)];
        view
    }

    /// Adds a child.
    pub fn child(mut self, child: impl Into<Element>) -> Self {
        self.children.push(child.into());
        self
    }

    /// Adds children.
    pub fn children<E: Into<Element>>(mut self, children: impl IntoIterator<Item = E>) -> Self {
        self.children.extend(children.into_iter().map(Into::into));
        self
    }

    /// See [`Element::key`].
    pub fn key(self, key: impl Into<Key>) -> Element {
        Element::from(self).key(key)
    }

    /// Fixes the width, border and padding included.
    pub fn width(mut self, columns: u16) -> Self {
        self.layout.size.width = Dimension::length(f32::from(columns));
        self
    }

    /// Fixes the height, border and padding included.
    pub fn height(mut self, rows: u16) -> Self {
        self.layout.size.height = Dimension::length(f32::from(rows));
        self
    }

    /// Limits the width.
    pub fn max_width(mut self, columns: u16) -> Self {
        self.layout.max_size.width = LengthPercentageAuto::length(f32::from(columns));
        self
    }

    /// Limits the height.
    pub fn max_height(mut self, rows: u16) -> Self {
        self.layout.max_size.height = LengthPercentageAuto::length(f32::from(rows));
        self
    }

    /// Takes the space its siblings leave.
    pub fn grow(mut self) -> Self {
        self.layout.flex_grow = 1.0;
        self
    }

    /// As wide as the enclosing view, less what rigid siblings take.
    pub(crate) fn full_width(mut self) -> Self {
        self.layout.size.width = Dimension::percent(1.0);
        self
    }

    /// Keeps its size when its siblings need more than there is.
    pub fn rigid(mut self) -> Self {
        self.layout.flex_shrink = 0.0;
        self
    }

    /// Cells between children.
    pub fn gap(self, cells_between: u16) -> Self {
        self.gap_x(cells_between).gap_y(cells_between)
    }

    /// Columns between children side by side.
    pub fn gap_x(mut self, columns: u16) -> Self {
        self.layout.gap.width = cells(columns);
        self
    }

    /// Rows between children below each other.
    pub fn gap_y(mut self, rows: u16) -> Self {
        self.layout.gap.height = cells(rows);
        self
    }

    /// Columns left free inside the left and right edges.
    pub fn padding_x(mut self, columns: u16) -> Self {
        self.layout.padding.left = cells(columns);
        self.layout.padding.right = cells(columns);
        self
    }

    /// Rows left free inside the top and bottom edges.
    pub fn padding_y(mut self, rows: u16) -> Self {
        self.layout.padding.top = cells(rows);
        self.layout.padding.bottom = cells(rows);
        self
    }

    /// Places children across the direction; [`Align::Stretch`] by default.
    pub fn align(mut self, align: Align) -> Self {
        self.layout.align_items = match align {
            Align::Start => AlignItems::FLEX_START,
            Align::Center => AlignItems::CENTER,
            Align::End => AlignItems::FLEX_END,
            Align::Stretch => AlignItems::STRETCH,
        };
        self
    }

    /// Places children along the direction; [`Justify::Start`] by default.
    pub fn justify(mut self, justify: Justify) -> Self {
        self.layout.justify_content = match justify {
            Justify::Start => JustifyContent::FLEX_START,
            Justify::Center => JustifyContent::CENTER,
            Justify::End => JustifyContent::FLEX_END,
            Justify::Between => JustifyContent::SPACE_BETWEEN,
        };
        self
    }

    /// Takes the view out of the flow and pins it to the enclosing view.
    /// It covers what comes before it in the tree.
    pub fn absolute(mut self, inset: Inset) -> Self {
        let edge = |value: Option<u16>| {
            value.map_or(LengthPercentageAuto::AUTO, |value| {
                LengthPercentageAuto::length(f32::from(value))
            })
        };
        self.layout.position = Position::Absolute;
        self.layout.inset = Rect {
            left: edge(inset.left),
            right: edge(inset.right),
            top: edge(inset.top),
            bottom: edge(inset.bottom),
        };
        self
    }

    /// Cuts off children at the edges, inside a border. The content moves up
    /// as far as it takes to show the terminal cursor, or else the first view
    /// below that asks for it with [`Self::reveal`].
    pub fn clip(mut self) -> Self {
        self.look.clip = true;
        self.layout.min_size = Size {
            width: LengthPercentageAuto::ZERO,
            height: LengthPercentageAuto::ZERO,
        };
        self
    }

    /// Clips the view, and draws a scrollbar beside the content when some of
    /// it is out of sight. It has a column of its own on the right, or the
    /// border there.
    pub fn scrollbar(mut self) -> Self {
        self.look.scrollbar = true;
        self.layout.border.right = cells(1);
        self.clip()
    }

    /// Whether a clipped view around this one moves its content to show it.
    pub fn reveal(mut self, reveal: bool) -> Self {
        self.look.reveal = reveal;
        self
    }

    /// Declares the first `children` of a column final, in a list item that is
    /// still being written.
    ///
    /// Inline, the rows down to there move into the terminal's own history, so
    /// a long answer can be read while it grows. They go whole, as they look
    /// then: whatever stands above or beside those children stays as it was,
    /// even if it changes later. [`super::Feed::seal`] adds the rest.
    pub fn sealed(mut self, children: usize) -> Self {
        self.look.sealed = Some(children);
        self
    }

    /// Draws a border inside the edges.
    pub fn border(mut self, border: BorderStyle, style: Style) -> Self {
        self.layout.border = Rect {
            left: cells(1),
            right: cells(1),
            top: cells(1),
            bottom: cells(1),
        };
        self.look.bar = None;
        self.look.rule = None;
        self.look.border = Some((border, style));
        self
    }

    /// Draws `glyph` down the left edge, in a column of its own. Replaces a
    /// border.
    pub fn bar(mut self, glyph: char, style: Style) -> Self {
        self.drop_border();
        self.layout.border.left = cells(1);
        self.look.bar = Some((glyph, style));
        self
    }

    /// Draws `glyph` along the top edge, in a row of its own. Replaces a
    /// border. Without children this is a line as wide as the view.
    pub fn rule(mut self, glyph: char, style: Style) -> Self {
        self.drop_border();
        self.layout.border.top = cells(1);
        self.look.rule = Some((glyph, style));
        self
    }

    fn drop_border(&mut self) {
        if self.look.border.take().is_some() {
            self.layout.border = Rect::zero();
            if self.look.scrollbar {
                self.layout.border.right = cells(1);
            }
        }
    }

    /// Fills the background.
    pub fn bg(mut self, color: Color) -> Self {
        self.look.bg = Some(color);
        self
    }

    /// Sends key presses and pastes here first. Of several focused views the
    /// last one in the tree gets them.
    pub fn focus(mut self, focus: bool) -> Self {
        self.look.focus = focus;
        self
    }

    /// Keeps what people were typing already from answering a question that
    /// just came up.
    ///
    /// When key presses begin to go here, or to a view inside, for another
    /// reason than a key or a click, this first waits until none has come for
    /// half a second. Those that come before pass it by and go to the views
    /// around it, which can add them to what was being typed.
    ///
    /// It goes by the time alone, so it does not know people who stop to think
    /// in the middle of a sentence from people who are done. If there can be a
    /// draft, leave the focus with it until a key such as Tab asks for the
    /// question; the chat example does.
    pub fn guard(mut self) -> Self {
        self.look.guard = true;
        self
    }

    /// Handles key presses that reach this view.
    pub fn on_key(mut self, f: impl Fn(&KeyPress) -> Handled + 'static) -> Self {
        self.look.on_key = Some(Rc::new(f));
        self
    }

    /// Handles pasted text that reaches this view.
    pub fn on_paste(mut self, f: impl Fn(&str) -> Handled + 'static) -> Self {
        self.look.on_paste = Some(Rc::new(f));
        self
    }

    /// Handles the wheel on a clipped view with more than it can show, in
    /// fullscreen mode. `f` gets the row of the content to bring into sight.
    pub(crate) fn on_wheel(mut self, f: impl Fn(usize) + 'static) -> Self {
        self.look.on_wheel = Some(Rc::new(f));
        self
    }

    /// Handles clicks on this view, in fullscreen mode.
    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.look.on_click = Some(Rc::new(f));
        self
    }
}
