use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform::libc_bindings::timeval;

/// Wall-clock time retains microseconds for activity and creation ordering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionTime {
    pub tv_sec: i64,
    pub tv_usec: i64,
}

impl SessionTime {
    /// Samples wall-clock time with microsecond precision.
    pub fn now() -> Self {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is before the Unix epoch");
        Self {
            tv_sec: i64::try_from(elapsed.as_secs()).expect("wall-clock seconds exceed i64"),
            tv_usec: elapsed
                .subsec_micros()
                .into(),
        }
    }
}

impl From<timeval> for SessionTime {
    fn from(time: timeval) -> Self {
        Self {
            tv_sec: time.tv_sec,
            tv_usec: time.tv_usec,
        }
    }
}

impl From<SessionTime> for timeval {
    fn from(time: SessionTime) -> Self {
        Self {
            tv_sec: time.tv_sec,
            tv_usec: time.tv_usec,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod ordering {
        use super::*;

        /// Given two samples in the same second, when compared, then microseconds determine their order.
        #[test]
        fn wall_clock_order_retains_microseconds() {
            // Given
            let earlier = SessionTime {
                tv_sec: 123,
                tv_usec: 1,
            };
            let later = SessionTime {
                tv_sec: 123,
                tv_usec: 2,
            };

            // When / Then
            assert!(earlier < later, "{earlier:?} is not before {later:?}");
            assert_eq!((later.tv_sec, later.tv_usec), (123, 2), "sample {later:?}");
        }
    }
}
