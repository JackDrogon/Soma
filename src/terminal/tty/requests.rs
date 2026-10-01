use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds before the terminal queries may be repeated unforced.
pub(super) const TTY_REQUEST_LIMIT: u32 = 30;

/// OSC 10 and 11 queries for the terminal's foreground and background.
pub(super) const COLOUR_QUERIES: &[u8] = b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\";

/// Wall-clock seconds, with the same floor at the Unix epoch as `time(2)`.
pub(super) fn request_time() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs() as i64,
        Err(error) => {
            let elapsed = error.duration();
            -(elapsed.as_secs() as i64) - i64::from(elapsed.subsec_nanos() != 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::terminal::tty::tests::Fixture;
    use crate::terminal::tty_term::tty_term_apply;

    mod queries {
        use super::*;

        /// A started VT100-like terminal with clipboard query support.
        fn terminal() -> Fixture {
            let fixture = Fixture::new();
            let mut term = TermCaps::unregistered_for_test();
            term.flags = TermFlags::VT100_LIKE;
            tty_term_apply(&mut term, b"Ms=clipboard::%p1%s::%p2%s", true);
            let key = fixture
                .tty()
                .client_key();
            let native = &*fixture
                .tty()
                .native;
            fixture
                .core()
                .with_registry_mut(|registry| {
                    let tty = &mut registry
                        .client_mut(key)
                        .unwrap()
                        .tty;
                    tty.term = Some(term);
                    tty.flags = TtyFlags::STARTED;
                    tty.native
                        .resource = native.resource;
                    tty.native
                        .source = native.source;
                });
            fixture
        }

        /// Reads the registered terminal used by the borrowed-root view.
        fn read<R>(fixture: &Fixture, read: impl FnOnce(&Tty) -> R) -> R {
            fixture
                .core()
                .with_registry(|registry| {
                    read(
                        &registry
                            .client(
                                fixture
                                    .tty()
                                    .client_key(),
                            )
                            .unwrap()
                            .tty,
                    )
                })
        }

        /// Commits test input without retaining a client borrow across dispatch.
        fn update(fixture: &Fixture, update: impl FnOnce(&mut Tty)) {
            fixture
                .core()
                .with_registry_mut(|registry| {
                    update(
                        &mut registry
                            .client_mut(
                                fixture
                                    .tty()
                                    .client_key(),
                            )
                            .unwrap()
                            .tty,
                    )
                });
        }

        fn output_bytes(fixture: &Fixture) -> Vec<u8> {
            read(fixture, |tty| {
                tty.output
                    .chunks()
                    .iter()
                    .flatten()
                    .copied()
                    .collect()
            })
        }

        /// Given some device replies already received, when sending requests, then missing queries precede colours.
        #[test]
        fn only_missing_device_queries_are_sent_in_order() {
            // Given
            let fixture = terminal();
            update(&fixture, |tty| tty.flags |= TtyFlags::HAVE_DA2 | TtyFlags::HAVE_SYNC);
            // When
            TtyClient::new(
                fixture.core(),
                fixture
                    .tty()
                    .client_key(),
            )
            .send_requests();
            // Then
            let bytes = output_bytes(&fixture);
            assert_eq!(bytes, [b"\x1b[c\x1b[>q".as_slice(), COLOUR_QUERIES].concat(), "request bytes");
            assert!(
                read(&fixture, |tty| tty
                    .flags
                    .contains(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND)),
                "colour waits"
            );
            assert!(read(&fixture, |tty| tty.last_requests > 0), "request timestamp");
        }

        /// Given an unstarted terminal, when queries are requested, then neither bytes nor flags change.
        #[test]
        fn unstarted_terminal_sends_nothing() {
            // Given
            let fixture = terminal();
            update(&fixture, |tty| tty.flags = TtyFlags::empty());
            // When
            let client = TtyClient::new(
                fixture.core(),
                fixture
                    .tty()
                    .client_key(),
            );
            client.send_requests();
            client.repeat_requests(true);
            client.clipboard_query();
            // Then
            assert_eq!(read(&fixture, Tty::output_len), 0, "unstarted output");
            assert_eq!(read(&fixture, |tty| tty.last_requests), 0, "unstarted timestamp");
            assert!(
                read(&fixture, |tty| tty
                    .flags
                    .is_empty()),
                "unstarted flags"
            );
        }

        /// Given a recent colour query, when repeated unforced and forced, then only the forced repeat emits bytes.
        #[test]
        fn force_bypasses_the_repeat_limit() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = terminal();
            update(&fixture, |tty| tty.last_requests = request_time());
            // When
            let client = TtyClient::new(
                fixture.core(),
                fixture
                    .tty()
                    .client_key(),
            );
            client.repeat_requests(false);
            // Then
            assert_eq!(read(&fixture, Tty::output_len), 0, "unforced repeat");
            // When
            client.repeat_requests(true);
            // Then
            let bytes = output_bytes(&fixture);
            assert_eq!(bytes, COLOUR_QUERIES, "forced repeat");
            assert!(
                fixture
                    .core()
                    .is_armed(fixture.owner(), DeadlineKind::TtyStart),
                "start deadline"
            );
        }

        /// Given a started clipboard-capable terminal, when queried twice, then only one query and deadline exist.
        #[test]
        fn outstanding_clipboard_query_is_not_duplicated() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = terminal();
            // When
            let client = TtyClient::new(
                fixture.core(),
                fixture
                    .tty()
                    .client_key(),
            );
            client.clipboard_query();
            client.clipboard_query();
            // Then
            let bytes = output_bytes(&fixture);
            assert_eq!(bytes, b"clipboard::?", "clipboard query");
            assert!(
                read(&fixture, |tty| tty
                    .flags
                    .contains(TtyFlags::OSC52_QUERY)),
                "clipboard pending"
            );
            assert!(
                fixture
                    .core()
                    .is_armed(fixture.owner(), DeadlineKind::TtyClipboard),
                "clipboard deadline"
            );
        }
    }
}
