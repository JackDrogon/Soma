use std::collections::VecDeque;

use soma_resource::kind::Tty;
use soma_resource::port::Port;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::resource_census::ResourceCensus;

/// Ordered bytes the terminal has not handed to its stream yet, and output discarded while it is blocked.
#[derive(Default)]
pub(crate) struct TtyOutput {
    backlog: VecDeque<Vec<u8>>,
    backlog_bytes: usize,
    discarded: usize,
}

impl TtyOutput {
    /// Output not yet on the terminal (upstream `EVBUFFER_LENGTH(tty->out)`): the backlog plus what the stream still
    /// has queued.
    pub(super) fn len(&self, stream: Option<&Port<Tty>>) -> usize {
        self.backlog_bytes + stream.map_or(0, Port::pending_write)
    }

    /// Bytes rejected while blocked since the discard counter was last reset.
    pub(super) fn discarded(&self) -> usize {
        self.discarded
    }

    /// Starts a fresh blocked-output accounting interval without changing queued bytes.
    pub(super) fn reset_discarded(&mut self) {
        self.discarded = 0;
    }

    /// Drops terminal-owned backlog and returns its byte count for discard accounting.
    /// Transport-owned outstanding output and the discard counter are unchanged.
    pub(super) fn clear(&mut self) -> usize {
        let bytes = self.backlog_bytes;
        self.backlog
            .clear();
        self.backlog_bytes = 0;
        bytes
    }

    /// Reports backlog payload/storage and flags any mismatch with its cached byte count.
    #[cfg(soma_internal_resource_probe)]
    pub(super) fn census(&self, census: &mut ResourceCensus) {
        let bytes = self
            .backlog
            .iter()
            .map(Vec::len)
            .sum();
        if bytes != self.backlog_bytes {
            census.fault("TTY backlog bytes disagree with the backlog itself");
        }
        census.add_payload(
            bytes,
            self.backlog
                .iter()
                .map(Vec::capacity)
                .sum(),
        );
    }
    /// Hands the backlog, in order, to the terminal's stream, whose read/write loop writes it while the terminal is
    /// started. Without a stream the backlog stays.
    pub(super) fn submit(&mut self, stream: Option<&Port<Tty>>) {
        let Some(stream) = stream else {
            return;
        };
        for bytes in self
            .backlog
            .drain(..)
        {
            stream.write(&bytes);
        }
        self.backlog_bytes = 0;
    }

    /// Queues output without accessing the containing client or re-entering its registry.
    /// Returns false when the bytes were counted as discarded instead.
    pub(super) fn queue(&mut self, bytes: &[u8], blocked: bool) -> bool {
        if blocked {
            self.discarded += bytes.len();
            return false;
        }
        if let Some(last) = self
            .backlog
            .back_mut()
        {
            last.extend_from_slice(bytes);
        } else {
            self.backlog
                .push_back(bytes.to_vec());
        }
        self.backlog_bytes += bytes.len();
        true
    }
}

/// Whether `byte` is printable and so moves the cursor.
pub(super) fn is_printable(byte: u8) -> bool {
    byte >= 0x20 && byte != 0x7f
}

#[cfg(test)]
mod tests {
    use soma_colour::colour::{Colour, ThemeColour};
    use soma_colour::theme::ClientTheme;

    use super::*;
    use crate::client_tty::tty::Tty;
    use crate::client_tty::tty_output_context::TtyOutputContext;
    use crate::client_tty::tty_output_options::TtyOutputOptions;
    use crate::term::TtyCode;
    use crate::test_fixtures::{TerminalStream, TtyFixture};

    mod queue_growth {
        use super::*;

        /// Given queued binary output, when the backlog grows, then submission keeps every fragment in order.
        #[test]
        fn growing_a_chunk_preserves_binary_fragments_and_accounting() {
            // Given
            let terminal = TerminalStream::open();
            let mut output = TtyOutput::default();
            let fragment = b"\xff\0\x1b[0m";
            // When
            for _ in 0..1024 {
                assert!(output.queue(fragment, false));
            }
            output.submit(Some(&terminal.port()));
            // Then
            assert_eq!(output.len(Some(&terminal.port())), fragment.len() * 1024, "submitted bytes were lost");
            assert_eq!(terminal.written(), fragment.repeat(1024), "queued fragments changed");
        }
    }

    mod borrowed_output {
        use super::*;
        use crate::term::TermCaps;

        /// Given a standalone terminal, when safe output is used, then no client identity or registry is needed.
        #[test]
        fn byte_and_capability_output_need_only_the_projected_fields() {
            // Given
            let fixture = TtyFixture::new();
            let mut terminal = TerminalStream::open();
            let mut tty = Tty::new();
            let mut term = Box::new(TermCaps::new(b"test", None));
            term.apply(b"bold=bold", false);
            tty.install_term(term);
            tty.native_mut()
                .register(terminal.take_handle());
            byte_and_capability_output(&fixture, &mut tty);
            // Then
            tty.submit_output();
            assert_eq!(terminal.written(), b"bold\0\xff", "output bytes changed");
        }

        /// Writes one capability and two raw bytes, checking the client's write and discard accounting.
        fn byte_and_capability_output(fixture: &TtyFixture, tty: &mut Tty) {
            let mut written = 0;
            let mut discarded = 0;
            let colours = [Colour::Default; ThemeColour::COUNT];
            // The context borrows the counters only for these writes.
            {
                let mut out = TtyOutputContext::new(
                    fixture.state(),
                    b"bytes-\xff",
                    true,
                    ClientTheme::THEME_UNKNOWN,
                    &colours,
                    (&mut written, &mut discarded),
                    TtyOutputOptions::resolve(false),
                );
                // When
                tty.put_code(&mut out, TtyCode::TTYC_BOLD);
                tty.put_text(&mut out, b"\0\xff", 1);
            }
            assert_eq!((written, discarded), (6, 0), "projected accounting changed");
        }
    }

    #[test]
    fn queued_bytes_keep_order_and_blocked_bytes_are_only_counted() {
        let mut output = TtyOutput::default();
        assert!(output.queue(b"first\0", false));
        assert!(output.queue(b"second", false));
        assert_eq!(
            output
                .backlog
                .len(),
            1
        );
        assert_eq!(
            output
                .backlog
                .front()
                .unwrap(),
            b"first\0second"
        );
        assert_eq!(output.len(None), 12);

        assert!(!output.queue(b"discarded", true));
        assert_eq!(output.discarded(), 9);
        assert_eq!(output.len(None), 12);

        output.submit(None);
        assert_eq!(
            output
                .backlog
                .front()
                .unwrap(),
            b"first\0second",
            "without a stream the backlog stays"
        );
        assert_eq!(output.len(None), 12);
    }

    /// Submitted output keeps counting until the terminal takes it; the stream's queue is part of the length.
    #[test]
    fn submission_preserves_order_and_counts_until_written() {
        // Given
        let terminal = TerminalStream::open();
        let mut pending = TtyOutput {
            backlog: VecDeque::from([b"first".to_vec(), b"second".to_vec()]),
            backlog_bytes: 11,
            ..TtyOutput::default()
        };

        // When
        pending.submit(Some(&terminal.port()));

        // Then
        assert!(
            pending
                .backlog
                .is_empty()
        );
        assert_eq!(pending.len(Some(&terminal.port())), 11);
        assert_eq!(terminal.written(), b"firstsecond");
        assert_eq!(pending.len(Some(&terminal.port())), 0);
    }

    #[test]
    fn cursor_advancement_keeps_margin_space_and_unknown_position() {
        let mut tty = Tty::new();
        tty.set_cursor_x(Some(79));
        tty.cursor_mut()
            .set_row(Some(4));
        tty.advance_cursor(1);
        assert_eq!(
            (
                tty.cursor_column(),
                tty.cursor()
                    .row()
            ),
            (Some(80), Some(4))
        );
        tty.advance_cursor(2);
        assert_eq!(
            (
                tty.cursor_column(),
                tty.cursor()
                    .row()
            ),
            (Some(2), Some(5))
        );

        tty.set_cursor_x(None);
        tty.cursor_mut()
            .set_row(None);
        tty.advance_cursor(0);
        assert_eq!(
            (
                tty.cursor_column(),
                tty.cursor()
                    .row()
            ),
            (None, None)
        );
        tty.advance_cursor(3);
        assert_eq!(
            (
                tty.cursor_column(),
                tty.cursor()
                    .row()
            ),
            (Some(2), None)
        );
    }
}
