use std::cell::Cell;

/// Unix seconds sampled once at the start of a server turn, as `current_time` in C `server.c`.
/// Reading the clock does not resample wall time; before the first turn its value is zero.
///
/// # Examples
///
/// ```
/// use soma_runtime::turn_clock::TurnClock;
///
/// let clock = TurnClock::default();
/// assert_eq!(clock.now(), 0);
/// clock.sample(1_700_000_000);
/// assert_eq!(clock.now(), 1_700_000_000);
/// ```
#[derive(Default)]
pub struct TurnClock {
    now: Cell<i64>,
}

impl TurnClock {
    /// Publishes C `server.c`'s `current_time` sample before time-dependent turn work.
    ///
    /// # Examples
    ///
    /// Sampling publishes the supplied wall time, even when it moves backwards:
    ///
    /// ```
    /// use soma_runtime::turn_clock::TurnClock;
    ///
    /// let clock = TurnClock::default();
    /// clock.sample(100);
    /// assert_eq!(clock.now(), 100);
    /// clock.sample(99);
    /// assert_eq!(clock.now(), 99);
    /// ```
    pub fn sample(&self, now: i64) {
        self.now
            .set(now);
    }

    /// Returns the current turn's shared sample without reading the system clock.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::turn_clock::TurnClock;
    ///
    /// let clock = TurnClock::default();
    /// assert_eq!(clock.now(), 0);
    /// clock.sample(42);
    /// assert_eq!(clock.now(), 42);
    /// assert_eq!(clock.now(), 42);
    /// ```
    pub fn now(&self) -> i64 {
        self.now
            .get()
    }
}
