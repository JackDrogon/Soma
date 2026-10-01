use super::*;

/// Ordered bytes still held by the terminal, and output discarded while it is blocked.
#[derive(Default)]
pub(super) struct TtyOutput {
    backlog: VecDeque<Vec<u8>>,
    backlog_bytes: usize,
    discarded: usize,
}

impl TtyOutput {
    pub(super) fn len(&self, progress: Option<&TransportProgress>) -> usize {
        self.backlog_bytes + progress.map_or(0, TransportProgress::outstanding)
    }

    pub(super) fn discarded(&self) -> usize {
        self.discarded
    }

    pub(super) fn reset_discarded(&mut self) {
        self.discarded = 0;
    }

    pub(super) fn clear(&mut self) -> usize {
        let bytes = self.backlog_bytes;
        self.backlog
            .clear();
        self.backlog_bytes = 0;
        bytes
    }

    #[cfg(soma_internal_resource_probe)]
    pub(super) fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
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

    #[cfg(test)]
    pub(super) fn chunks(&self) -> &VecDeque<Vec<u8>> {
        &self.backlog
    }
}

pub(super) fn block_timer_expired(tty: &mut Tty, out: &mut TtyOutputContext<'_>) {
    let discarded = tty
        .output
        .discarded();
    crate::log_debug!("{}: {} discarded", LogBytes(out.name()), discarded);
    out.redraw();
    out.discard(discarded);
    // Wraps like C: the terminal reports its own size (CSI 8 t), which may be
    // anything.
    let limit = tty
        .width
        .wrapping_mul(tty.height)
        / 8
        + 1;
    if discarded < limit as usize {
        tty.flags &= !TtyFlags::BLOCK;
        cursor::tty_invalidate_output(tty, out);
        return;
    }
    tty.output
        .reset_discarded();
    out.rearm_block();
}

pub(super) fn block_maybe(tty: &mut Tty, out: &mut TtyOutputContext<'_>) -> i32 {
    let size = tty.output_len();
    if size == 0 {
        tty.flags &= !TtyFlags::NO_BLOCK;
    } else if tty
        .flags
        .contains(TtyFlags::NO_BLOCK)
    {
        return 0;
    }
    // Wraps like C: the terminal reports its own size, so the product may
    // pass u32.
    let limit = tty
        .width
        .wrapping_mul(tty.height)
        .wrapping_mul(8)
        .wrapping_add(1);
    if size < limit as usize {
        return 0;
    }
    if tty
        .flags
        .contains(TtyFlags::BLOCK)
    {
        return 1;
    }
    tty.flags |= TtyFlags::BLOCK;
    crate::log_debug!("{}: can't keep up, {size} discarded", LogBytes(out.name()));
    let native = &mut *tty.native;
    let submitted = native
        .progress
        .as_ref()
        .map_or(0, |progress| {
            progress
                .discard_submitted()
                .bytes
        });
    let owner = tty
        .output
        .clear();
    out.discard(submitted + owner);
    tty.output
        .reset_discarded();
    out.rearm_block();
    1
}

impl TtyOutput {
    pub(super) fn submit(&mut self, output: Option<&TtyOutputSender>, progress: Option<&TransportProgress>) {
        let (Some(output), Some(progress)) = (output, progress) else {
            return;
        };
        loop {
            let Ok(permit) = output.try_reserve() else {
                break;
            };
            let Some(bytes) = self
                .backlog
                .pop_front()
            else {
                break;
            };
            let length = bytes.len();
            let Some(sequence) = progress.submit(length) else {
                self.backlog
                    .push_front(bytes);
                break;
            };
            self.backlog_bytes -= length;
            permit.send(TtyOutputChunk {
                sequence,
                bytes,
            });
        }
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
            && last
                .try_reserve(bytes.len())
                .is_ok()
        {
            last.extend_from_slice(bytes);
        } else {
            let mut chunk = Vec::new();
            if chunk
                .try_reserve_exact(bytes.len())
                .is_err()
            {
                crate::fatalx!("out of memory");
            }
            chunk.extend_from_slice(bytes);
            self.backlog
                .push_back(chunk);
        }
        self.backlog_bytes += bytes.len();
        true
    }
}

/// Queues `bytes` for the terminal, or counts them as discarded while output
/// is blocked, and copies them to the output log.
pub(super) fn tty_add(tty: &mut Tty, out: &mut TtyOutputContext<'_>, bytes: &[u8]) {
    out.add(
        &mut tty.output,
        tty.flags
            .contains(TtyFlags::BLOCK),
        bytes,
    );
}

/// Whether `byte` is printable and so moves the cursor.
pub(super) fn is_printable(byte: u8) -> bool {
    byte >= 0x20 && byte != 0x7f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::dispatch_client_tty_output;

    mod borrowed_output {
        use super::*;
        use crate::terminal::tty_term::{TermCaps, tty_term_apply};
        use std::cell::RefCell;

        /// Given a standalone terminal, when safe output is used, then no client identity or registry is needed.
        #[test]
        fn byte_and_capability_output_need_only_the_projected_fields() {
            // Given
            let core = crate::app::core::test_core();
            let mut tty = Tty::new();
            let mut term = TermCaps::unregistered_for_test();
            tty_term_apply(&mut term, b"bold=bold", false);
            tty.term = Some(term);
            let mut written = 0;
            let mut discarded = 0;
            let colours = [Colour::Default; ThemeColour::COUNT];
            let log = RefCell::new(None);
            let mut out = TtyOutputContext::new(
                b"bytes-\xff",
                ClientFlags::UTF8,
                ClientTheme::THEME_UNKNOWN,
                &colours,
                (&mut written, &mut discarded),
                TtyOutputOptions::resolve(&core, false),
                &log,
            );
            // When
            tty.put_code(&mut out, TtyCode::TTYC_BOLD);
            tty.put_text(&mut out, b"\0\xff", 1);
            // Then
            assert_eq!(
                tty.output
                    .chunks()
                    .front()
                    .unwrap(),
                b"bold\0\xff",
                "output bytes changed"
            );
            assert_eq!((written, discarded), (6, 0), "projected accounting changed");
        }

        /// Given blocked safe output and an already borrowed log, when bytes arrive, then the log is untouched.
        #[test]
        fn blocked_safe_output_does_not_borrow_the_log() {
            // Given
            let core = crate::app::core::test_core();
            let mut tty = Tty::new();
            tty.flags
                .insert(TtyFlags::BLOCK);
            let mut written = 0;
            let mut discarded = 0;
            let colours = [Colour::Default; ThemeColour::COUNT];
            let log = RefCell::new(None);
            let _held_log = log.borrow_mut();
            let mut out = TtyOutputContext::new(
                b"blocked",
                ClientFlags::empty(),
                ClientTheme::THEME_UNKNOWN,
                &colours,
                (&mut written, &mut discarded),
                TtyOutputOptions::resolve(&core, false),
                &log,
            );
            // When
            tty_add(&mut tty, &mut out, b"\0\xff");
            // Then
            assert_eq!(
                tty.output
                    .discarded(),
                2,
                "safe output lost discarded bytes"
            );
            assert_eq!(tty.output_len(), 0, "blocked bytes were queued");
            assert_eq!((written, discarded), (0, 0), "blocked output reached client counters");
        }
    }

    mod accounting {
        use super::*;
        use crate::terminal::tty::tests::Fixture;
        use std::fs::File;
        use std::io::{Read, Seek, SeekFrom};

        /// A seekable output log stored under the crate's disposable test directory.
        fn output_log() -> File {
            let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            std::fs::create_dir_all(&directory).expect("create output pin directory");
            let path = directory.join(format!("tty-output-pin-{}.log", std::process::id()));
            let mut options = OpenOptions::new();
            options
                .create_new(true)
                .read(true)
                .write(true);
            let file = options
                .open(&path)
                .expect("open output pin");
            std::fs::remove_file(path).expect("unlink owned output pin");
            file
        }

        /// Given an overflowing written counter, when accounting panics, then the debug record is already complete.
        #[cfg(debug_assertions)]
        #[test]
        fn debug_logging_precedes_written_accounting() {
            // Given: overflow is a test-only interruption at the accounting boundary.
            let fixture = Fixture::new();
            TtyClientHandle::new(fixture.core(), fixture.client_key())
                .update(|client| client.written = usize::MAX);
            let previous_directory = std::env::current_dir().expect("read test working directory");
            let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            std::fs::create_dir_all(&directory).expect("create debug pin directory");
            std::env::set_current_dir(&directory).expect("enter debug pin directory");
            crate::app::log::log_add_level();
            crate::app::log::log_open(b"tty-output-order");
            assert!(crate::app::log::log_enabled(), "debug pin log did not open");
            let path = directory.join(format!("tmux-tty-output-order-{}.log", std::process::id()));
            // When
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dispatch_client_tty_output(
                    fixture.core(),
                    fixture.client_key(),
                    TtyOutputCommand::Bytes(b"ordered-debug"),
                );
            }));
            crate::app::log::log_close();
            std::env::set_current_dir(previous_directory).expect("restore test working directory");
            let logged = std::fs::read(&path).expect("read debug pin log");
            std::fs::remove_file(path).expect("remove owned debug pin log");
            // Then
            assert!(result.is_err(), "written accounting did not interrupt output");
            assert_eq!(
                fixture.with_registered_tty(|tty| tty.output_len()),
                13,
                "debug logging preceded queueing"
            );
            assert!(
                logged
                    .windows(13)
                    .any(|bytes| bytes == b"ordered-debug"),
                "debug record missing: {logged:?}"
            );
        }

        /// Given raw bytes including NUL and non-UTF-8, when queued, then all bytes are accounted and logged.
        #[test]
        fn queued_bytes_are_written_and_logged_without_string_truncation() {
            // Given
            let fixture = Fixture::new();
            let mut log = output_log();
            fixture
                .core()
                .set_tty_log(Some(
                    log.try_clone()
                        .expect("clone output log"),
                ));
            let bytes = b"first\0\xffsecond";
            // When
            dispatch_client_tty_output(fixture.core(), fixture.client_key(), TtyOutputCommand::Bytes(bytes));
            // Then
            let counts = TtyClientHandle::new(fixture.core(), fixture.client_key())
                .read(|client| (client.written, client.discarded));
            assert_eq!(counts, (bytes.len(), 0), "queued accounting changed");
            assert_eq!(
                fixture.with_registered_tty(|tty| tty.output_len()),
                bytes.len(),
                "queued byte count changed"
            );
            log.seek(SeekFrom::Start(0))
                .expect("rewind output log");
            let mut logged = Vec::new();
            log.read_to_end(&mut logged)
                .expect("read output log");
            assert_eq!(logged, bytes, "file logging must retain NUL and non-UTF-8 bytes");
        }

        /// Given blocked output and a borrowed log, when bytes arrive, then only the terminal discard count changes.
        #[test]
        fn blocked_bytes_never_touch_client_accounting_or_logs() {
            // Given
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| {
                tty.flags
                    .insert(TtyFlags::BLOCK)
            });
            // When: an attempted file-log borrow would panic while this borrow is held.
            {
                let _log = fixture
                    .core()
                    .tty_log()
                    .borrow_mut();
                dispatch_client_tty_output(
                    fixture.core(),
                    fixture.client_key(),
                    TtyOutputCommand::Bytes(b"discarded\0\xff"),
                );
            }
            // Then
            let counts = TtyClientHandle::new(fixture.core(), fixture.client_key())
                .read(|client| (client.written, client.discarded));
            assert_eq!(counts, (0, 0), "blocked bytes reached client accounting");
            assert_eq!(
                fixture.with_registered_tty(|tty| tty
                    .output
                    .discarded()),
                11,
                "terminal discard count changed"
            );
            assert_eq!(fixture.with_registered_tty(|tty| tty.output_len()), 0, "blocked bytes were queued");
        }

        /// Given a borrowed file log, when output reaches it, then queueing and written accounting already happened.
        #[test]
        fn queue_and_written_accounting_precede_file_logging() {
            // Given
            let fixture = Fixture::new();
            // When
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _log = fixture
                    .core()
                    .tty_log()
                    .borrow_mut();
                dispatch_client_tty_output(
                    fixture.core(),
                    fixture.client_key(),
                    TtyOutputCommand::Bytes(b"ordered"),
                );
            }));
            // Then
            assert!(result.is_err(), "file log was not borrowed at the original logging boundary");
            assert_eq!(fixture.with_registered_tty(|tty| tty.output_len()), 7, "file logging preceded queueing");
            let written =
                TtyClientHandle::new(fixture.core(), fixture.client_key()).read(|client| client.written);
            assert_eq!(written, 7, "file logging preceded written accounting");
        }
    }

    #[test]
    fn queued_bytes_keep_order_and_blocked_bytes_are_only_counted() {
        let mut tty = Tty::new();
        assert!(
            tty.output
                .queue(b"first\0", false)
        );
        assert!(
            tty.output
                .queue(b"second", false)
        );
        let output = &tty.output;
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
        assert_eq!(tty.output_len(), 12);

        tty.flags
            .insert(TtyFlags::BLOCK);
        assert!(
            !tty.output
                .queue(b"discarded", true)
        );
        assert_eq!(
            tty.output
                .discarded(),
            9
        );
        assert_eq!(tty.output_len(), 12);

        tty.submit_output();
        let output = &tty.output;
        assert_eq!(
            output
                .backlog
                .front()
                .unwrap(),
            b"first\0second"
        );
        assert_eq!(tty.output_len(), 12);
    }

    #[test]
    fn submission_preserves_chunk_order_and_outstanding_bytes() {
        let mut tty = Tty::new();
        let (output, mut receiver) = tty_output_channel();
        let progress = Rc::new(TransportProgress::default());
        let native = &mut *tty.native;
        native.connect_output(output, Rc::clone(&progress));
        tty.output
            .backlog = VecDeque::from([b"first".to_vec(), b"second".to_vec()]);
        tty.output
            .backlog_bytes = 11;

        tty.submit_output();
        let first = receiver
            .try_recv()
            .unwrap();
        let second = receiver
            .try_recv()
            .unwrap();
        assert_eq!(first.bytes, b"first");
        assert_eq!(second.bytes, b"second");
        assert!(
            tty.output
                .backlog
                .is_empty()
        );
        assert_eq!(
            tty.output
                .backlog_bytes,
            0
        );
        assert_eq!(tty.output_len(), 11);
        assert!(
            progress.record_physical(
                first.sequence,
                first
                    .bytes
                    .len()
            )
        );
        assert_eq!(tty.output_len(), 6);
        assert!(
            progress.record_physical(
                second.sequence,
                second
                    .bytes
                    .len()
            )
        );
        assert_eq!(tty.output_len(), 0);
    }

    #[test]
    fn closed_output_channel_keeps_unsubmitted_bytes() {
        let mut tty = Tty::new();
        let (output, receiver) = tty_output_channel();
        let progress = Rc::new(TransportProgress::default());
        tty.native
            .connect_output(output, Rc::clone(&progress));
        drop(receiver);
        assert!(
            tty.output
                .queue(b"pending", false)
        );
        tty.submit_output();
        assert_eq!(tty.output_len(), 7);
        assert_eq!(progress.outstanding(), 0);
        assert_eq!(
            tty.output
                .backlog
                .front()
                .unwrap(),
            b"pending"
        );
    }

    #[test]
    fn cursor_advancement_keeps_margin_space_and_unknown_position() {
        let mut tty = Tty::new();
        tty.cursor_x = Some(79);
        tty.cursor
            .set_row(Some(4));
        tty.advance_cursor(1);
        assert_eq!(
            (
                tty.cursor_x,
                tty.cursor
                    .row()
            ),
            (Some(80), Some(4))
        );
        tty.advance_cursor(2);
        assert_eq!(
            (
                tty.cursor_x,
                tty.cursor
                    .row()
            ),
            (Some(2), Some(5))
        );

        tty.cursor_x = None;
        tty.cursor
            .set_row(None);
        tty.advance_cursor(0);
        assert_eq!(
            (
                tty.cursor_x,
                tty.cursor
                    .row()
            ),
            (None, None)
        );
        tty.advance_cursor(3);
        assert_eq!(
            (
                tty.cursor_x,
                tty.cursor
                    .row()
            ),
            (Some(2), None)
        );
    }
}
