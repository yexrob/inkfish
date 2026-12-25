//! What a component may do while it renders.

use std::any::Any;
use std::rc::Rc;

use super::feed::{Feed, Items};
use super::list::{ListHandle, ListInfo, ListShared};
use super::screen::Screen;
use super::state::{Lease, State, Store};
use super::tree::NodeId;
use crate::AppHandle;

type Held = Box<dyn Any>;

pub(super) enum Hook {
    /// A [`Lease`], which releases its slot on drop.
    Slot(Held),
    Memo {
        deps: Held,
        value: Rc<dyn Any>,
    },
    Effect {
        deps: Held,
        run: Option<Box<dyn FnOnce() -> Held>>,
        held: Option<Held>,
    },
}

impl Hook {
    /// Runs an effect whose dependencies changed, after dropping what its
    /// last run returned.
    pub(super) fn run(&mut self) {
        if let Self::Effect { run, held, .. } = self
            && let Some(run) = run.take()
        {
            drop(held.take());
            *held = Some(run());
        }
    }

    fn is_pending(&self) -> bool {
        matches!(self, Self::Effect { run: Some(_), .. })
    }
}

/// Access to hooks while a component renders.
///
/// Call hooks in the same order on every render, outside of conditions and
/// loops: a hook finds its value by its position.
pub struct Scope {
    store: Rc<Store>,
    node: NodeId,
    hooks: Vec<Hook>,
    at: usize,
}

impl Scope {
    pub(super) fn new(store: Rc<Store>, node: NodeId, hooks: Vec<Hook>) -> Self {
        Self {
            store,
            node,
            hooks,
            at: 0,
        }
    }

    pub(super) fn finish(self) -> (Vec<Hook>, bool) {
        assert!(
            self.at == self.hooks.len(),
            "a component called fewer hooks than on its last render"
        );
        let pending = self.hooks.iter().any(Hook::is_pending);
        (self.hooks, pending)
    }

    /// Stores the hook at the current position and moves past it.
    fn put(&mut self, hook: Hook) {
        if self.at < self.hooks.len() {
            self.hooks[self.at] = hook;
        } else {
            self.hooks.push(hook);
        }
        self.at += 1;
    }

    fn slot<T: 'static, H: Copy>(
        &mut self,
        init: impl FnOnce() -> T,
        wrap: impl FnOnce(&Lease<T>) -> H,
    ) -> H {
        if self.at == self.hooks.len() {
            let lease = self.store.allocate(self.node, init());
            self.hooks.push(Hook::Slot(Box::new(lease)));
        }
        let lease = match &self.hooks[self.at] {
            Hook::Slot(lease) => lease.downcast_ref(),
            _ => None,
        };
        self.at += 1;
        wrap(lease.expect("hooks changed order between renders"))
    }

    /// A value that survives renders. `init` runs on the first one.
    pub fn use_state<T: 'static>(&mut self, init: impl FnOnce() -> T) -> State<T> {
        self.slot(init, |lease| State(lease.handle))
    }

    /// A feed owned by this component. `fill` supplies items that are final
    /// from the start.
    pub fn use_feed<T: 'static, I: IntoIterator<Item = T>>(
        &mut self,
        fill: impl FnOnce() -> I,
    ) -> Feed<T> {
        self.slot(
            || {
                let mut items = Items::default();
                for value in fill() {
                    items.push(value, true);
                }
                items
            },
            |lease| Feed(lease.handle),
        )
    }

    /// A handle that controls a [`super::List`] bound with
    /// [`super::List::handle`].
    pub fn use_list(&mut self) -> ListHandle {
        self.slot(ListShared::default, |lease| ListHandle(lease.handle))
    }

    /// Where a list stands: whether it follows its end, what is selected and
    /// how a search goes. Renders this component again when that changes.
    pub fn use_list_info(&mut self, list: ListHandle) -> ListInfo {
        list.subscribe(self.node)
    }

    /// Computes `f` again only when `deps` changes.
    pub fn use_memo<D: PartialEq + 'static, T: 'static>(
        &mut self,
        deps: D,
        f: impl FnOnce() -> T,
    ) -> Rc<T> {
        if let Some(hook) = self.hooks.get(self.at) {
            let Hook::Memo { deps: last, value } = hook else {
                panic!("hooks changed order between renders");
            };
            if last.downcast_ref() == Some(&deps) {
                self.at += 1;
                return value.clone().downcast().expect("memo type");
            }
        }
        let value = Rc::new(f());
        self.put(Hook::Memo {
            deps: Box::new(deps),
            value: value.clone(),
        });
        value
    }

    /// Runs `f` once a render with changed `deps` is in place, starting with
    /// the first one. What it returns is dropped before the next run and on
    /// unmount; return a guard to clean up.
    pub fn use_effect<D: PartialEq + 'static, C: 'static>(
        &mut self,
        deps: D,
        f: impl FnOnce() -> C + 'static,
    ) {
        let run: Option<Box<dyn FnOnce() -> Held>> = Some(Box::new(|| Box::new(f())));
        if let Some(hook) = self.hooks.get_mut(self.at) {
            let Hook::Effect {
                deps: last,
                run: pending,
                ..
            } = hook
            else {
                panic!("hooks changed order between renders");
            };
            if last.downcast_ref() != Some(&deps) {
                *last = Box::new(deps);
                *pending = run;
            }
            self.at += 1;
            return;
        }
        self.put(Hook::Effect {
            deps: Box::new(deps),
            run,
            held: None,
        });
    }

    /// A handle for background threads: it queues work on the UI thread and
    /// ends the app.
    pub fn use_app(&mut self) -> AppHandle {
        self.store.queue.handle()
    }

    /// The terminal: its size, the presentation mode and the clipboard.
    pub fn use_screen(&mut self) -> Screen {
        self.store.screen.subscribe(self.node);
        Screen(self.store.id)
    }
}
