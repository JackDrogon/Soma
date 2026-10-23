use std::cell::Cell;

/// Unix seconds sampled once at the start of a server turn, as `current_time` in C `server.c`.
/// Reading the clock does not resample wall time; before the first turn its value is zero.
#[derive(Default)]
pub struct TurnClock {
    now: Cell<i64>,
}

impl TurnClock {
    /// Publishes C `server.c`'s `current_time` sample before time-dependent turn work.
    pub fn sample(&self, now: i64) {
        self.now
            .set(now);
    }

    /// Returns the current turn's shared sample without reading the system clock.
    pub fn now(&self) -> i64 {
        self.now
            .get()
    }
}
