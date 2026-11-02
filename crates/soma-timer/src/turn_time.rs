use std::cell::Cell;
use std::time::Instant;

/// The monotonic instant the role woke at for this turn. Timers armed during the turn are due relative to it, as
/// tmux's `evtimer_add` uses libevent's cached time; reading it does not resample the clock.
///
/// # Examples
///
/// ```
/// use std::time::{Duration, Instant};
///
/// use soma_timer::turn_time::TurnTime;
///
/// let start = Instant::now();
/// let turn = TurnTime::new(start);
/// assert_eq!(turn.now(), start);
/// turn.sample(start + Duration::from_secs(5));
/// assert_eq!(turn.now(), start + Duration::from_secs(5));
/// ```
pub struct TurnTime {
    now: Cell<Instant>,
}

impl TurnTime {
    /// Starts from the instant the caller sampled before the first turn.
    pub fn new(now: Instant) -> Self {
        Self {
            now: Cell::new(now),
        }
    }

    /// Publishes the instant the role woke at for the next turn.
    pub fn sample(&self, now: Instant) {
        self.now
            .set(now);
    }

    /// Returns this turn's sampled instant.
    pub fn now(&self) -> Instant {
        self.now
            .get()
    }
}
