use super::*;
use jiff::{SignedDuration, Timestamp};

pub(super) const PASTE_TIME_LIMIT_SECONDS: i64 = 5;

/// Paste timing; the wire-visible client flags remain the single source of paste mode.
#[derive(Default)]
pub(super) struct ClientPaste {
    since: i64,
}

impl ClientPaste {
    pub(super) fn expired(&self, now: i64) -> bool {
        now - self.since > PASTE_TIME_LIMIT_SECONDS
    }

    pub(super) fn is_bracket_paste(
        &mut self,
        core: &CoreState,
        flags: &mut ClientFlags,
        key: Key,
        name: &[u8],
    ) -> bool {
        if key.base() == Key::PASTE_START {
            flags.insert(ClientFlags::BRACKET_PASTING);
            self.since = core
                .server_state()
                .current_time();
            crate::log_debug!("{}: bracket paste on", LogBytes(name));
            return false;
        }
        if key.base() == Key::PASTE_END {
            flags.remove(ClientFlags::BRACKET_PASTING);
            crate::log_debug!("{}: bracket paste off", LogBytes(name));
            return false;
        }
        flags.intersects(ClientFlags::BRACKET_PASTING)
    }

    pub(super) fn is_assume_paste(
        &mut self,
        core: &CoreState,
        flags: &mut ClientFlags,
        activity: (Timestamp, Timestamp),
        threshold: i64,
        has_bracket_paste: bool,
        name: &[u8],
    ) -> bool {
        if flags.intersects(ClientFlags::BRACKET_PASTING) {
            return false;
        }
        if threshold == 0 {
            return false;
        }
        if has_bracket_paste {
            return false;
        }
        let (current, previous) = activity;
        let elapsed = SignedDuration::from_micros(current.as_microsecond() - previous.as_microsecond());
        if elapsed >= SignedDuration::ZERO
            && elapsed < SignedDuration::from_secs(1)
            && elapsed.as_micros() < i128::from(threshold) * 1_000
        {
            if flags.intersects(ClientFlags::ASSUME_PASTING) {
                return true;
            }
            flags.insert(ClientFlags::ASSUME_PASTING);
            self.since = core
                .server_state()
                .current_time();
            crate::log_debug!("{}: assume paste on", LogBytes(name));
            return false;
        }
        if flags.intersects(ClientFlags::ASSUME_PASTING) {
            flags.remove(ClientFlags::ASSUME_PASTING);
            crate::log_debug!("{}: assume paste off", LogBytes(name));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod assume_interval {
        use super::*;

        /// Given successive input samples, when paste is inferred, then only subsecond deltas below the limit count.
        #[test]
        fn threshold_crosses_seconds_but_rejects_clock_reversal() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let previous = Timestamp::new(123, 999_000_000).unwrap();
            let cases =
                [(124, 0, true), (124, 999, true), (124, 1_000, false), (123, 998_999, false), (125, 0, false)];
            for (seconds, microseconds, expected) in cases {
                let mut paste = ClientPaste::default();
                let mut flags = ClientFlags::ASSUME_PASTING;
                // When
                let inferred = paste.is_assume_paste(
                    &core,
                    &mut flags,
                    (Timestamp::new(seconds, microseconds * 1_000).unwrap(), previous),
                    2,
                    false,
                    b"interval",
                );
                // Then
                assert_eq!(inferred, expected, "{seconds}.{microseconds:06}");
                assert_eq!(flags.contains(ClientFlags::ASSUME_PASTING), expected);
            }
        }
    }

    mod bracket {
        use super::*;

        /// Given a client, when bracket delimiters surround input, then only the contents count as paste.
        #[test]
        fn delimiters_toggle_paste_without_becoming_contents() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut client = Client::empty();
            // When / Then
            assert!(!client.is_bracket_paste(&core, Key::PASTE_START), "start delimiter counted as contents");
            assert!(client.is_bracket_paste(&core, Key::from_char('x')), "bracket contents not recognized");
            assert!(!client.is_bracket_paste(&core, Key::PASTE_END), "end delimiter counted as contents");
            assert!(
                !client
                    .flags
                    .contains(ClientFlags::BRACKET_PASTING),
                "end did not clear paste flag"
            );
            assert!(!client.is_bracket_paste(&core, Key::from_char('x')), "paste remained active after end");
        }
    }
}
