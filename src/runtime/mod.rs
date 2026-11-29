use std::any::{Any, TypeId, type_name};
use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use taffy::{NodeId, Point};

use crate::element::Node;
use crate::error::PanicError;
use crate::host::{self, HostNode, HostTree, Inline, LineTransform, TextNode};
use crate::text::styled;
use crate::{
    Color, ColorLevel, Dimension, Display, Element, FlexDirection, RenderOptions, Style, TextWrap,
    layout, paint,
};
use context::Contexts;
use hooks::{Hook, Kind, Value};
use state::{NodeLayout, RenderGuard, Store};

mod animation;
mod app_handle;
mod context;
mod focus;
#[cfg(feature = "tokio")]
mod future;
mod graphics;
mod hooks;
mod input;
mod output;
pub(crate) mod panic;
mod state;

#[cfg(test)]
mod tests;

pub(crate) use animation::keep_slot;
pub use animation::{Animation, AnimationOptions};
pub use app_handle::{AlreadySuspended, AppHandle};
pub(crate) use app_handle::{ExitResult, UpdateQueue, Wake};
pub use context::ContextSnapshot;
pub use focus::{FocusManager, FocusOptions};
pub use graphics::{Graphics, GraphicsSupport};
pub use hooks::Scope;
pub use output::{CursorPosition, OutputStream, OutputWriter};
pub(crate) use output::{WriteDestination, passthrough};
pub use state::{BoxMetrics, ElementMetrics, NodeRef, State, measure_element};

/// Dimensions of the window in character cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSize {
    /// Number of columns.
    pub columns: u16,
    /// Number of rows.
    pub rows: u16,
}

impl WindowSize {
    pub(crate) fn resolve(size: Option<(u16, u16)>) -> Self {
        let (columns, rows) = size.unwrap_or((0, 0));
        // Ink utils.ts getWindowSize resolves unknown dimensions separately.
        Self {
            columns: if columns == 0 { 80 } else { columns },
            rows: if rows == 0 { 24 } else { rows },
        }
    }
}

trait RenderComponent {
    fn render(&self, scope: &mut Scope) -> Element;
    fn same_props(&self, other: &dyn RenderComponent) -> bool;
    fn props(&self) -> &dyn Any;
}

struct TypedComponent<F, P> {
    f: F,
    props: P,
}

impl<F, P> RenderComponent for TypedComponent<F, P>
where
    F: Fn(&mut Scope, &P) -> Element + 'static,
    P: PartialEq + 'static,
{
    fn render(&self, scope: &mut Scope) -> Element {
        (self.f)(scope, &self.props)
    }
    fn same_props(&self, other: &dyn RenderComponent) -> bool {
        other.props().downcast_ref::<P>() == Some(&self.props)
    }
    fn props(&self) -> &dyn Any {
        &self.props
    }
}

#[derive(Clone)]
pub(crate) struct Component {
    kind: TypeId,
    name: &'static str,
    render: Rc<dyn RenderComponent>,
}

impl PartialEq for Component {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.render.same_props(other.render.as_ref())
    }
}

impl fmt::Debug for Component {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Component").field(&self.name).finish()
    }
}

/// Creates a component element. Pass a function item or non-capturing closure;
/// function pointers and capturing closures cannot provide component identity.
pub fn component<F, P>(f: F, props: P) -> Element
where
    F: Fn(&mut Scope, &P) -> Element + 'static,
    P: PartialEq + 'static,
{
    const {
        assert!(
            std::mem::size_of::<F>() == 0,
            "component requires a zero-sized function item or non-capturing closure; function pointers and capturing closures are not supported"
        );
    }
    Element(
        Node::Component(Component {
            kind: TypeId::of::<F>(),
            name: type_name::<F>(),
            render: Rc::new(TypedComponent { f, props }),
        }),
        None,
    )
}

// React markUpdateLaneFromFiberToRoot bubbles childLanes to the owning root.
pub(crate) struct Dirty {
    own: Cell<bool>,
    descendants: Cell<bool>,
    mounted: Cell<bool>,
    parent: Weak<Dirty>,
}

impl Dirty {
    fn new(parent: Weak<Self>) -> Rc<Self> {
        Rc::new(Self {
            own: Cell::new(false),
            descendants: Cell::new(false),
            mounted: Cell::new(true),
            parent,
        })
    }

    fn pending(&self) -> bool {
        self.own.get() || self.descendants.get()
    }

    fn mark(&self) {
        self.own.set(true);
        let mut parent = self.parent.upgrade();
        while let Some(node) = parent {
            if node.descendants.replace(true) {
                break;
            }
            parent = node.parent.upgrade();
        }
    }
}

#[derive(Default)]
struct Cleanups {
    insertion: VecDeque<Box<dyn Any>>,
    refs: Vec<(NodeId, Option<NodeRef>)>,
    layout: VecDeque<Box<dyn Any>>,
    passive: VecDeque<Box<dyn Any>>,
    states: VecDeque<Box<dyn Any>>,
}

fn drain(values: &mut VecDeque<Box<dyn Any>>) {
    // Retain the remaining cleanups if one destructor unwinds.
    while let Some(value) = values.pop_front() {
        drop(value);
    }
}

struct Instance {
    element: Element,
    children: Vec<Instance>,
    host: Option<NodeId>,
    node_ref: Option<NodeRef>,
    hooks: Vec<Hook>,
    insertion_deletions: VecDeque<Box<dyn Any>>,
    rendered: bool,
    dirty: Rc<Dirty>,
    contexts: Contexts,
    child_contexts: Contexts,
    background: Option<Color>,
    store: Rc<Store>,
    written: usize,
    // Includes descendants so Static.tsx's post-write item removal can skip
    // branches with no new items, including the whole tree on live-only commits.
    pending_static: bool,
}

impl Instance {
    fn invalidate_readers(&self, kind: Kind) {
        if self.hooks.iter().any(|hook| hook.kind == kind) {
            self.dirty.mark();
        }
        for child in &self.children {
            child.invalidate_readers(kind);
        }
    }

    fn new(store: &Rc<Store>, parent: Weak<Dirty>, contexts: Contexts) -> Self {
        Self {
            element: Element::empty(),
            children: Vec::new(),
            host: None,
            node_ref: None,
            hooks: Vec::new(),
            insertion_deletions: VecDeque::new(),
            rendered: false,
            dirty: Dirty::new(parent),
            child_contexts: contexts.clone(),
            contexts,
            background: None,
            store: store.clone(),
            written: 0,
            pending_static: false,
        }
    }

    fn matches(&self, next: &Element) -> bool {
        self.element.1 == next.1
            && match (&self.element.0, &next.0) {
                (Node::Component(a), Node::Component(b)) => a.kind == b.kind,
                (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
            }
    }

    fn retire(&mut self, cleanups: &mut Cleanups) {
        cleanups.insertion.append(&mut self.insertion_deletions);
        self.dirty.mounted.set(false);
        if self.node_ref.take().is_some() {
            cleanups.refs.push((self.host.expect("ref host"), None));
        }
        // React commitDeletionEffects visits parents before children. Passive
        // deletion effects and state detachment belong to the post-present phase.
        for hook in self.hooks.drain(..) {
            match hook.value {
                Value::WindowSize | Value::Graphics => {}
                Value::NodeRef { slot, .. } => drop(slot),
                Value::State { slot, .. } => cleanups.states.push_back(Box::new(slot)),
                Value::Effect(mut effect) => {
                    if let Some(cleanup) = effect.cleanup.take() {
                        if hook.kind == Kind::InsertionEffect {
                            cleanups.insertion.push_back(cleanup);
                        } else if matches!(hook.kind, Kind::LayoutEffect(_)) {
                            cleanups.layout.push_back(cleanup);
                        } else {
                            cleanups.passive.push_back(cleanup);
                        }
                    }
                }
                Value::Memo(value) => cleanups.states.push_back(value),
                Value::Provide(provider) => cleanups.states.push_back(Box::new(provider)),
                Value::Context(provider) => cleanups.states.push_back(Box::new(provider)),
            }
        }
        for child in &mut self.children {
            child.retire(cleanups);
        }
    }

    fn collect_cleanups(&mut self, layout: bool, cleanups: &mut VecDeque<Box<dyn Any>>) {
        // React commitHookEffectListUnmount handles updates child before parent.
        for child in &mut self.children {
            child.collect_cleanups(layout, cleanups);
        }
        for hook in &mut self.hooks {
            if hook.kind != Kind::InsertionEffect
                && matches!(hook.kind, Kind::LayoutEffect(_)) == layout
                && let Value::Effect(effect) = &mut hook.value
                && effect.setup.is_some()
                && let Some(cleanup) = effect.cleanup.take()
            {
                cleanups.push_back(cleanup);
            }
        }
    }

    fn effects(&mut self, layout: bool) {
        // React recursivelyTraverseLayoutEffects/PassiveMountEffects visit children first.
        for child in &mut self.children {
            child.effects(layout);
        }
        for hook in &mut self.hooks {
            if hook.kind != Kind::InsertionEffect
                && matches!(hook.kind, Kind::LayoutEffect(_)) == layout
                && let Value::Effect(effect) = &mut hook.value
                && let Some(setup) = effect.setup.take()
            {
                effect.cleanup = Some(setup());
            }
        }
    }

    fn insertion_effects(&mut self) {
        // React commitMutationEffectsOnFiber: deletions at this parent, then
        // children, then this fiber's insertion cleanup and setup together.
        drain(&mut self.insertion_deletions);
        for child in &mut self.children {
            child.insertion_effects();
        }
        for hook in &mut self.hooks {
            if hook.kind == Kind::InsertionEffect
                && let Value::Effect(effect) = &mut hook.value
                && let Some(setup) = effect.setup.take()
            {
                drop(effect.cleanup.take());
                effect.cleanup = Some(setup());
            }
        }
    }

    fn host_roots(&self, nodes: &mut Vec<NodeId>) {
        if let Some(host) = self.host {
            nodes.push(host);
        } else {
            for child in &self.children {
                child.host_roots(nodes);
            }
        }
    }

    fn first_static(&self) -> Option<Rc<Dirty>> {
        // Ink reconciler.ts findStaticNode uses preorder, including hidden nodes.
        // Dirty belongs to the instance, so host arena slot reuse cannot alias it.
        if matches!(self.element.0, Node::Static(_)) {
            Some(self.dirty.clone())
        } else {
            self.children.iter().find_map(Self::first_static)
        }
    }

    fn finish_static(&mut self, tree: &mut HostTree, cleanups: &mut Cleanups) {
        if !self.pending_static {
            return;
        }
        if let Node::Static(value) = &self.element.0
            && self.written < value.len
        {
            self.written = value.len;
            for child in &mut self.children {
                remove(child, tree, cleanups);
            }
            self.children.clear();
            let mut style = value.style.clone();
            style.display = Display::None;
            update_view(self, style, true, tree);
        } else {
            for child in &mut self.children {
                child.finish_static(tree, cleanups);
            }
        }
        self.pending_static = false;
        // Discard updates owned by retired items, but retain live effect updates.
        self.dirty
            .descendants
            .set(self.children.iter().any(|child| child.dirty.pending()));
    }
}

pub(crate) struct Commit {
    pub(crate) static_items: bool,
    pub(crate) static_changed: bool,
}

pub(crate) struct Runtime {
    // A BTreeMap iterates live bindings, not a hash table's retained capacity.
    refs: BTreeMap<usize, NodeRef>,
    tree: HostTree,
    root: NodeId,
    instance: Instance,
    cleanups: Cleanups,
    next: Option<Element>,
    options: RenderOptions,
    previous_static: Option<Rc<Dirty>>,
    static_changed: bool,
    layout_pending: bool,
    pub(crate) exit_on_ctrl_c: bool,
    pub(crate) suspend_on_ctrl_z: bool,
    stop_requested: bool,
    pub(crate) catch: bool,
    overview: bool,
    overview_element: Option<Element>,
    /// Soft-wrap marks of the last paint, collected when set.
    marks: Option<paint::Marks>,
}

impl Runtime {
    pub(crate) fn queue(&self) -> Arc<UpdateQueue> {
        self.instance.store.queue.clone()
    }

    pub(crate) fn new(element: Element, options: RenderOptions) -> Self {
        let mut tree = HostTree::new();
        let root = host::create_view(
            &mut tree,
            Style {
                width: Dimension::Cells(options.columns),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                ..Style::default()
            },
            false,
        );
        let store = Store::new(options.color_level);
        store.window_size.set(WindowSize {
            columns: options.columns,
            rows: 24,
        });
        Self {
            refs: BTreeMap::new(),
            tree,
            root,
            instance: Instance::new(&store, Weak::new(), Contexts::default()),
            cleanups: Cleanups::default(),
            next: Some(Element::fragment([element])),
            options,
            previous_static: None,
            static_changed: false,
            layout_pending: false,
            exit_on_ctrl_c: true,
            suspend_on_ctrl_z: true,
            stop_requested: false,
            catch: false,
            overview: false,
            overview_element: None,
            marks: None,
        }
    }

    /// Paints collect soft-wrap marks from here on.
    pub(crate) fn collect_marks(&mut self) {
        self.marks = Some(paint::Marks::default());
    }

    pub(crate) fn take_marks(&mut self) -> Option<paint::Marks> {
        self.marks.take()
    }

    pub(crate) fn resize(&mut self, size: WindowSize) {
        if self.instance.store.window_size.replace(size) == size {
            return;
        }
        if self.options.columns != size.columns {
            self.options.columns = size.columns;
            let mut props = self.tree.props(self.root).clone();
            props.style.width = Dimension::Cells(size.columns);
            host::set_props(&mut self.tree, self.root, props);
        }
        self.layout_pending = true;
        self.instance.invalidate_readers(Kind::WindowSize);
    }

    pub(crate) fn rerender(&mut self, element: Element) {
        self.next = Some(Element::fragment([element]));
        if self.overview {
            // Cleanup failures replay the overview after reconciliation consumes its children.
            self.overview_element = self.next.clone();
        }
    }

    pub(crate) fn set_destination(&mut self, destination: Rc<dyn WriteDestination>) {
        *self.instance.store.destination.borrow_mut() = Some(destination);
    }

    pub(crate) fn cursor(&self) -> Option<CursorPosition> {
        self.instance.store.cursor.get()?.resolve()
    }

    pub(crate) fn begin_unmount(&mut self) {
        self.catch = false;
        // Ink sets isUnmounted before React runs teardown cleanups.
        self.instance.store.unmounting.set(true);
        self.instance.store.queue.close();
    }

    pub(crate) fn render_if_due(
        &mut self,
        now: Instant,
        write: impl FnOnce(paint::Frame),
    ) -> Option<Instant> {
        self.tick_animations(now, Duration::ZERO);
        self.flush_input(now);
        self.queue().drain();
        if self.has_work() {
            self.commit();
            write(self.paint());
            self.passive_effects();
            self.after_write();
        }
        (self.has_work() || self.queue().has_pending())
            .then_some(now)
            .into_iter()
            .chain(self.input_deadline())
            .chain(self.animation_deadline(Duration::ZERO))
            .min()
    }

    pub(crate) fn has_work(&self) -> bool {
        self.layout_pending || self.next.is_some() || self.instance.dirty.pending()
    }

    pub(crate) fn take_panic(&mut self) -> Option<PanicError> {
        let panic = self.instance.store.panic.borrow_mut().take();
        self.overview |= panic.is_some();
        panic
    }

    /// `rethrow` is true for regions that render the overview itself. A panic
    /// there while the overview is mounted is resumed so a broken overview cannot loop.
    fn guard(&mut self, rethrow: bool, f: impl FnOnce(&mut Self)) -> bool {
        match panic::guard(self.catch, || f(self)) {
            Ok(()) => true,
            Err(error) => {
                if self.overview && rethrow {
                    std::panic::resume_unwind(error.into_payload());
                }
                let mut panic = self.instance.store.panic.borrow_mut();
                if panic.is_none() && !self.overview {
                    *panic = Some(error);
                }
                false
            }
        }
    }

    fn abandon(&mut self) {
        // Ink ErrorBoundary replaces the user tree; never render a subtree
        // whose reconciliation or effect group unwound.
        self.next = Some(if self.overview {
            self.overview_element.clone().expect("overview element")
        } else {
            Element::fragment(Vec::<Element>::new())
        });
    }

    pub(crate) fn commit(&mut self) -> Commit {
        self.layout_pending = false;
        for round in 0..50 {
            if !self.guard(true, |runtime| {
                let _guard = RenderGuard::enter(&runtime.instance.store);
                reconcile(
                    &mut runtime.instance,
                    runtime.next.take(),
                    false,
                    None,
                    &mut runtime.tree,
                    runtime.options.color_level,
                    &mut runtime.cleanups,
                );
                order_children(&mut runtime.tree, runtime.root, &runtime.instance.children);
            }) {
                self.abandon();
                continue;
            }
            if !self.guard(false, |runtime| {
                drain(&mut runtime.cleanups.insertion);
                runtime.instance.insertion_effects();
            }) {
                self.abandon();
                continue;
            }
            // React commitMutationEffects detaches old refs before
            // commitLayoutEffects attaches refs and runs layout effects.
            for (node, _) in &self.cleanups.refs {
                if let Some(node_ref) = self.refs.remove(&usize::from(*node)) {
                    node_ref.refresh(None);
                }
            }
            for (node, node_ref) in self.cleanups.refs.drain(..) {
                if let Some(node_ref) = node_ref {
                    self.refs.insert(usize::from(node), node_ref);
                } else {
                    // A failed render can attach and retire a ref in the same
                    // commit. Do not measure its freed host node.
                    self.refs.remove(&usize::from(node));
                }
            }
            if !self.guard(false, |runtime| {
                runtime
                    .instance
                    .collect_cleanups(true, &mut runtime.cleanups.layout);
                drain(&mut runtime.cleanups.layout);
            }) {
                self.abandon();
                continue;
            }
            {
                let _guard = RenderGuard::enter(&self.instance.store);
                layout::compute(&mut self.tree, self.root);
            }
            self.refs.retain(|node, node_ref| {
                let node = NodeId::from(*node);
                let mut path = Vec::new();
                let mut current = Some(node);
                while let Some(ancestor) = current {
                    path.push(ancestor);
                    current = self.tree.parent(ancestor);
                }
                // Ink measure-element.ts sums ancestor offsets. Keep unrounded
                // positions for Yoga's extent rounding, as paint's walk does.
                let mut absolute = Point::ZERO;
                let mut origin = Point { x: 0, y: 0 };
                let mut scroll = Point { x: 0, y: 0 };
                let mut measured = None;
                for ancestor in path.into_iter().rev() {
                    let (layout, next_absolute) = layout::get(&self.tree, ancestor, absolute);
                    absolute = next_absolute;
                    origin.x += layout.location.x as i32;
                    origin.y += layout.location.y as i32;
                    if ancestor != node {
                        let style = &self.tree.props(ancestor).style;
                        scroll.x += i32::from(style.content_offset_x);
                        scroll.y += i32::from(style.content_offset_y);
                    }
                    measured = Some(layout);
                }
                let layout = measured.expect("bound node has a layout path");
                node_ref.refresh(Some(NodeLayout {
                    left: layout.location.x as i32,
                    top: layout.location.y as i32,
                    // Metrics exclude scrolling; paint subtracts ancestor offsets.
                    paint_origin: Point {
                        x: origin.x - scroll.x,
                        y: origin.y - scroll.y,
                    },
                    metrics: ElementMetrics {
                        x: origin.x,
                        y: origin.y,
                        width: layout.size.width as u32,
                        height: layout.size.height as u32,
                        client_width: (layout.size.width - layout.border.left - layout.border.right)
                            as u32,
                        client_height: (layout.size.height
                            - layout.border.top
                            - layout.border.bottom) as u32,
                    },
                }))
            });
            // Ink's root layout listeners also reach memoized readers. Refs
            // are attached here, so no passive effect or microtask is needed.
            self.instance.store.check_box_readers();
            if !self.guard(true, |runtime| runtime.instance.effects(true)) {
                self.abandon();
                continue;
            }
            if !self.instance.dirty.pending() {
                break;
            }
            assert!(
                round < 49,
                "maximum update depth exceeded (50 layout-effect rounds)"
            );
        }
        let first_static = self.instance.first_static();
        self.static_changed |= match (&self.previous_static, &first_static) {
            (Some(previous), Some(current)) => !Rc::ptr_eq(previous, current),
            (None, None) => false,
            _ => true,
        };
        self.previous_static = first_static;
        Commit {
            static_items: self.instance.pending_static,
            static_changed: self.static_changed,
        }
    }

    pub(crate) fn paint(&mut self) -> paint::Frame {
        let _guard = RenderGuard::enter(&self.instance.store);
        // Static item retirement invalidates layout even without another commit.
        // A clean tree hits taffy's root cache without laying out descendants.
        layout::compute(&mut self.tree, self.root);
        let mut frame = paint::paint(
            &self.tree,
            self.root,
            self.options.color_level,
            self.marks.as_mut(),
        );
        frame.static_changed = std::mem::take(&mut self.static_changed);
        frame
    }

    pub(crate) fn passive_effects(&mut self) {
        self.guard(false, |runtime| {
            runtime
                .instance
                .collect_cleanups(false, &mut runtime.cleanups.passive);
            drain(&mut runtime.cleanups.passive);
            drain(&mut runtime.cleanups.states);
            // A failed render must not mount effects in its abandoned tree.
            if runtime.instance.store.panic.borrow().is_none() {
                runtime.instance.effects(false);
            }
        });
    }

    pub(crate) fn after_write(&mut self) {
        // React performSyncWorkOnRoot flushes passive effects before the sync
        // setIndex update from Static.tsx unmounts the items.
        if self.instance.pending_static {
            self.instance
                .finish_static(&mut self.tree, &mut self.cleanups);
            self.guard(false, |runtime| {
                drain(&mut runtime.cleanups.insertion);
                for (node, _) in runtime.cleanups.refs.drain(..) {
                    if let Some(node_ref) = runtime.refs.remove(&usize::from(node)) {
                        node_ref.refresh(None);
                    }
                }
                drain(&mut runtime.cleanups.layout);
                drain(&mut runtime.cleanups.passive);
                drain(&mut runtime.cleanups.states);
            });
            // Host mutations invalidate layout caches. paint computes layout
            // even without a commit, as on Ink's non-interactive final render.
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.begin_unmount();
        self.instance.retire(&mut self.cleanups);
        drain(&mut self.cleanups.insertion);
        drain(&mut self.cleanups.layout);
        drain(&mut self.cleanups.passive);
        drain(&mut self.cleanups.states);
    }
}

fn remove(instance: &mut Instance, tree: &mut HostTree, cleanups: &mut Cleanups) {
    instance.retire(cleanups);
    let mut roots = Vec::new();
    instance.host_roots(&mut roots);
    for root in roots {
        host::free_subtree(tree, root);
    }
}

fn reconcile_children(
    instance: &mut Instance,
    next: Option<Vec<Element>>,
    inside_text: bool,
    background: Option<Color>,
    tree: &mut HostTree,
    level: ColorLevel,
    cleanups: &mut Cleanups,
) -> bool {
    let mut changed = false;
    if let Some(next) = next {
        // ReactChildFiber updateFromMap uses keys or original sibling indices.
        let mut positions: Vec<_> = (0..instance.children.len()).map(Some).collect();
        let length = next.len();
        for (index, element) in next.into_iter().enumerate() {
            let found = if element.1.is_some() {
                instance.children[index..]
                    .iter()
                    .position(|child| child.element.1 == element.1)
                    .map(|offset| index + offset)
            } else {
                positions
                    .iter()
                    .position(|position| *position == Some(index))
                    .filter(|&position| instance.children[position].element.1.is_none())
            };
            let mut child = found.map(|position| {
                positions.remove(position);
                instance.children.remove(position)
            });
            if child.as_ref().is_some_and(|child| !child.matches(&element)) {
                remove(child.as_mut().unwrap(), tree, cleanups);
                instance.insertion_deletions.append(&mut cleanups.insertion);
                child = None;
            }
            let child = child.unwrap_or_else(|| {
                Instance::new(
                    &instance.store,
                    Rc::downgrade(&instance.dirty),
                    instance.child_contexts.clone(),
                )
            });
            // Retain ownership in the tree before user render code can unwind.
            instance.children.insert(index, child);
            positions.insert(index, None);
            changed |= reconcile(
                &mut instance.children[index],
                Some(element),
                inside_text,
                background,
                tree,
                level,
                cleanups,
            );
        }
        for child in &mut instance.children[length..] {
            remove(child, tree, cleanups);
            instance.insertion_deletions.append(&mut cleanups.insertion);
            changed = true;
        }
        instance.children.truncate(length);
    } else {
        for child in &mut instance.children {
            if !child.dirty.pending() && child.background == background {
                continue;
            }
            changed |= reconcile(child, None, inside_text, background, tree, level, cleanups);
        }
    }
    changed
}

fn reconcile(
    instance: &mut Instance,
    next: Option<Element>,
    inside_text: bool,
    background: Option<Color>,
    tree: &mut HostTree,
    level: ColorLevel,
    cleanups: &mut Cleanups,
) -> bool {
    let supplied = next.is_some();
    let context_changed = instance.background != background;
    if instance.rendered && !supplied && !context_changed && !instance.dirty.pending() {
        return false;
    }
    let mut render = !instance.rendered || supplied;
    if let (Node::Component(previous), Some(Element(Node::Component(next), _))) =
        (&instance.element.0, &next)
    {
        render = !instance.rendered || !previous.render.same_props(next.render.as_ref());
    }
    if let Some(next) = next {
        instance.element = next;
    }
    if !render && !context_changed && !instance.dirty.pending() {
        return false;
    }
    instance.dirty.descendants.set(false);
    let mut changed = !instance.rendered || supplied || context_changed;
    instance.background = background;
    let child_background = match &instance.element.0 {
        Node::View(view) => view.style.background_color.or(background),
        Node::Static(value) => value.style.background_color.or(background),
        Node::Text(text) => text.style.background_color.or(background),
        _ => background,
    };
    let text = matches!(instance.element.0, Node::Text(_) | Node::Transform(_));
    let next_children = match &mut instance.element.0 {
        Node::Component(component) => {
            let dirty = instance.dirty.own.replace(false);
            if render || dirty {
                let previous_count = instance.hooks.len();
                let mut scope = Scope {
                    hooks: &mut instance.hooks,
                    store: &instance.store,
                    dirty: instance.dirty.clone(),
                    contexts: &instance.contexts,
                    name: component.name,
                    cursor: 0,
                };
                let element = component.render.render(&mut scope);
                debug_assert!(
                    !instance.rendered || scope.cursor == previous_count,
                    "hook order changed in {}",
                    component.name
                );
                if !instance.rendered {
                    for hook in &instance.hooks {
                        if let (Kind::Provide(kind), Value::Provide(provider)) =
                            (hook.kind, &hook.value)
                        {
                            instance.child_contexts.push(kind, provider.clone());
                        }
                    }
                }
                changed = true;
                Some(vec![element])
            } else {
                changed = context_changed;
                None
            }
        }
        Node::View(_) | Node::Static(_) if inside_text => {
            panic!("<Box> can\u{2019}t be nested inside <Text> component")
        }
        Node::View(view) if render => Some(std::mem::take(&mut view.children)),
        Node::Static(value) if render => {
            // Static.tsx sets index to items.length on shrink as well as append.
            instance.written = instance.written.min(value.len);
            Some(
                (instance.written..value.len)
                    .map(|index| (value.render)(index))
                    .collect(),
            )
        }
        Node::Text(text) if render => Some(std::mem::take(&mut text.children)),
        Node::Transform(transform) if render => Some(std::mem::take(&mut transform.children)),
        Node::Fragment(children) if render => Some(std::mem::take(children)),
        Node::Str(_) if !inside_text => {
            unreachable!("strings must be children of Text or Transform")
        }
        _ => None,
    };
    changed |= reconcile_children(
        instance,
        next_children,
        inside_text || text,
        child_background,
        tree,
        level,
        cleanups,
    );
    match &instance.element.0 {
        Node::View(view) => {
            let style = view.style.clone();
            let node_ref = view.node_ref;
            update_view(instance, style, false, tree);
            if instance.node_ref != node_ref {
                instance.node_ref = node_ref;
                cleanups.refs.push((instance.host.unwrap(), node_ref));
            }
            order_children(tree, instance.host.unwrap(), &instance.children);
        }
        Node::Static(value) => {
            let mut style = value.style.clone();
            if instance.written == value.len {
                style.display = Display::None;
            }
            update_view(instance, style, true, tree);
            order_children(tree, instance.host.unwrap(), &instance.children);
        }
        Node::Text(_) | Node::Transform(_) if !inside_text && changed => {
            if instance.children.is_empty() {
                if let Some(host) = instance.host.take() {
                    host::free_subtree(tree, host);
                }
            } else {
                let text = TextNode {
                    children: inline_children(instance, child_background, level),
                    wrap: match &instance.element.0 {
                        Node::Text(text) => text.wrap,
                        _ => TextWrap::Wrap,
                    },
                    transform: transform(&instance.element.0, background, level),
                };
                if let Some(host) = instance.host {
                    if tree.props(host).text.as_ref() != Some(&text) {
                        host::set_props(
                            tree,
                            host,
                            HostNode {
                                style: Style::default(),
                                text: Some(text),
                                is_static: false,
                            },
                        );
                    }
                } else {
                    instance.host = Some(host::create_text(tree, text));
                }
            }
        }
        _ => {}
    }
    instance.rendered = true;
    // Providers can mark readers during this walk. Clear lanes consumed below.
    instance
        .dirty
        .descendants
        .set(instance.children.iter().any(|child| child.dirty.pending()));
    instance.pending_static = matches!(&instance.element.0, Node::Static(value) if instance.written < value.len)
        || instance.children.iter().any(|child| child.pending_static);
    changed
}

fn update_view(instance: &mut Instance, style: Style, is_static: bool, tree: &mut HostTree) {
    if let Some(node) = instance.host {
        if tree.props(node).style != style {
            host::set_props(
                tree,
                node,
                HostNode {
                    style,
                    text: None,
                    is_static,
                },
            );
        }
    } else {
        instance.host = Some(host::create_view(tree, style, is_static));
    }
}

fn order_children(tree: &mut HostTree, parent: NodeId, children: &[Instance]) {
    let mut nodes = Vec::new();
    for child in children {
        child.host_roots(&mut nodes);
    }
    let mut before = None;
    for node in nodes.into_iter().rev() {
        let current = tree.children(parent);
        let index = current.iter().position(|&child| child == node);
        if index.is_none_or(|index| current.get(index + 1).copied() != before) {
            if before.is_none() {
                host::append_child(tree, parent, node);
            } else {
                host::insert_child(tree, parent, node, before);
            }
        }
        before = Some(node);
    }
}

fn transform(node: &Node, background: Option<Color>, level: ColorLevel) -> LineTransform {
    match node {
        Node::Text(text) => {
            let mut style = text.style;
            style.background_color = style.background_color.or(background);
            LineTransform::Style(host::text_style(style, level))
        }
        Node::Transform(transform) => LineTransform::Function(transform.transform.clone()),
        _ => unreachable!(),
    }
}

fn inline_children(
    instance: &Instance,
    background: Option<Color>,
    level: ColorLevel,
) -> Vec<Inline> {
    let mut result = Vec::new();
    for child in &instance.children {
        match &child.element.0 {
            Node::Str(value) => result.push(Inline::Content(styled::parse(value))),
            Node::Text(text) => {
                if !child.children.is_empty() {
                    result.push(Inline::Span {
                        children: inline_children(
                            child,
                            text.style.background_color.or(background),
                            level,
                        ),
                        transform: transform(&child.element.0, background, level),
                    });
                }
            }
            Node::Transform(_) => result.push(Inline::Span {
                children: inline_children(child, background, level),
                transform: transform(&child.element.0, background, level),
            }),
            _ => result.extend(inline_children(child, background, level)),
        }
    }
    result
}
