//! Counters that go up with the clock of the app.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use super::state::State;

/// The counters of the mounted components.
#[derive(Default)]
pub(super) struct Timers {
    now: Cell<Duration>,
    running: RefCell<Vec<Timer>>,
}

struct Timer {
    ticks: State<u64>,
    every: Duration,
    due: Duration,
}

impl Timers {
    /// Has `ticks` go up at this pace from now on. Goes on as before when it
    /// does so already.
    pub(super) fn run(&self, ticks: State<u64>, every: Duration) {
        let every = every.max(Duration::from_millis(1));
        let mut running = self.running.borrow_mut();
        if running
            .iter()
            .any(|timer| timer.ticks == ticks && timer.every == every)
        {
            return;
        }
        running.retain(|timer| timer.ticks != ticks);
        running.push(Timer {
            ticks,
            every,
            due: self.now.get() + every,
        });
    }

    /// Moves the clock and counts what came due.
    pub(super) fn advance(&self, now: Duration) {
        self.now.set(now);
        self.running.borrow_mut().retain_mut(|timer| {
            if timer.due > now {
                return true;
            }
            let passed = 1 + (now - timer.due).as_nanos() / timer.every.as_nanos();
            // After a pause this long the count is off, but time goes on.
            let passed = u32::try_from(passed).unwrap_or(u32::MAX);
            timer.due = timer.due.saturating_add(timer.every * passed);
            timer.ticks.add(u64::from(passed))
        });
    }

    /// When the next counter goes up.
    pub(super) fn due(&self) -> Option<Duration> {
        self.running.borrow().iter().map(|timer| timer.due).min()
    }
}
