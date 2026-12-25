//! Threads for what takes too long to be done between two frames.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread;

pub(super) trait Task: Send + 'static {
    /// Does it and hands over the result.
    fn run(self);
}

/// Runs tasks on a few threads, which last as long as there is something to
/// do.
pub(super) struct Workshop<T>(Arc<Mutex<Bench<T>>>);

struct Bench<T> {
    tasks: VecDeque<T>,
    workers: usize,
}

impl<T> Default for Workshop<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Bench {
            tasks: VecDeque::new(),
            workers: 0,
        })))
    }
}

impl<T: Task> Workshop<T> {
    pub(super) fn submit(&self, task: T) {
        const MOST_WORKERS: usize = 4;
        let mut bench = self.0.lock().unwrap();
        bench.tasks.push_back(task);
        let most = thread::available_parallelism().map_or(1, usize::from);
        if bench.workers < most.min(MOST_WORKERS) {
            bench.workers += 1;
            let bench = self.0.clone();
            thread::spawn(move || {
                while let Some(task) = next(&bench) {
                    task.run();
                }
            });
        }
    }

    /// Drops the tasks that `is_moot` and nobody has started on.
    pub(super) fn take_back(&self, is_moot: impl Fn(&T) -> bool) -> Vec<T> {
        let mut bench = self.0.lock().unwrap();
        let (moot, tasks): (VecDeque<T>, _) = std::mem::take(&mut bench.tasks)
            .into_iter()
            .partition(is_moot);
        bench.tasks = tasks;
        moot.into()
    }
}

/// The next task, or `None` to send the worker home.
fn next<T>(bench: &Mutex<Bench<T>>) -> Option<T> {
    let mut bench = bench.lock().unwrap();
    let task = bench.tasks.pop_front();
    if task.is_none() {
        bench.workers -= 1;
    }
    task
}
