use super::*;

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
        activity: (timeval, timeval),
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
        let mut seconds = current.tv_sec - previous.tv_sec;
        let mut microseconds = current.tv_usec - previous.tv_usec;
        if microseconds < 0 {
            seconds -= 1;
            microseconds += 1_000_000;
        }
        if seconds == 0 && microseconds < threshold * 1_000 {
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

    mod bracket {
        use super::*;

        /// Given a client, when bracket delimiters surround input, then only the contents count as paste.
        #[test]
        fn delimiters_toggle_paste_without_becoming_contents() {
            // Given
            let core = crate::app::core::test_core();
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
