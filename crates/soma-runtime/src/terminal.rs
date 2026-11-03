//! Descriptor-level terminal controls shared by stream adapters and process startup.

/*****************************************************************************
 * Copyright (c) 2007 Nicholas Marriott <nicm@users.sourceforge.net>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER IN
 * AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

use std::io;
use std::os::fd::BorrowedFd;

use rustix::event::{self, PollFd, PollFlags, Timespec};
use rustix::fs::{self, OFlags};
use rustix::io as rustix_io;
use rustix::termios::{self, OptionalActions, Termios, Winsize};

/// Reads the live terminal's kernel dimensions without changing its modes.
pub fn terminal_size(fd: BorrowedFd<'_>) -> io::Result<Winsize> {
    termios::tcgetwinsize(fd).map_err(io::Error::from)
}

/// Changes only `O_NONBLOCK`, preserving other flags and propagating fcntl errors.
pub fn set_nonblocking(fd: BorrowedFd<'_>, enabled: bool) -> io::Result<()> {
    let mut flags = fs::fcntl_getfl(fd)?;
    flags.set(OFlags::NONBLOCK, enabled);

    fs::fcntl_setfl(fd, flags).map_err(io::Error::from)
}

/// Applies terminal settings without converting an inherited input baud rate into an explicit one.
pub fn apply_termios(fd: BorrowedFd<'_>, action: OptionalActions, settings: &Termios) -> io::Result<()> {
    // Linux CIBAUD == 0 means "use the output speed". rustix otherwise encodes tcgetattr's resolved speed.
    const INPUT_BAUD_MASK: u32 = 0x100f_0000;
    if settings
        .control_modes
        .bits()
        & INPUT_BAUD_MASK
        != 0
    {
        return termios::tcsetattr(fd, action, settings).map_err(io::Error::from);
    }

    let mut inherited_speed = settings.clone();
    inherited_speed.set_input_speed(0)?;
    termios::tcsetattr(fd, action, &inherited_speed).map_err(io::Error::from)
}

/// Applies the kernel's 16-bit size representation, including tmux's truncated pixel products.
/// `cells` is `(columns, rows)`; `cell_pixels` is one cell's `(width, height)` in pixels.
pub fn set_terminal_size(fd: BorrowedFd<'_>, cells: (u32, u32), cell_pixels: (u32, u32)) -> io::Result<()> {
    let columns = cells.0 as u16;
    let rows = cells.1 as u16;
    let size = Winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: (u64::from(cell_pixels.0) * u64::from(columns)) as u16,
        ws_ypixel: (u64::from(cell_pixels.1) * u64::from(rows)) as u16,
    };

    termios::tcsetwinsize(fd, size).map_err(io::Error::from)
}

/// Whether the descriptor has unread input; failed FIONREAD and EOF mean no pending bytes.
pub fn has_pending_data(fd: BorrowedFd<'_>) -> bool {
    // FIONREAD counts only what a tty's line discipline holds, and a PTY slave's writes reach the master's
    // from a kernel workqueue (`pty_write` only queues that push), so output written just before exit can
    // still be in flight. A zero-timeout poll first runs the push to completion (`n_tty_poll` flushes before
    // answering), after which FIONREAD counts everything. The poll is only for that side effect: if it
    // fails, FIONREAD answers as it did without it.
    let _ = event::poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&Timespec::default()));

    rustix_io::ioctl_fionread(fd).is_ok_and(|bytes| bytes > 0)
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    use rustix::termios::ControlModes;
    use soma_test_harness::child_test;

    use super::*;
    use crate::test_fixtures;

    #[test]
    fn reads_cells_and_pixels_without_changing_termios() {
        const CHILD_ENV: &str = "SOMA_TERMINAL_READ_SIZE_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "terminal::tests::reads_cells_and_pixels_without_changing_termios",
            );
            return;
        }

        let (master, slave) = test_fixtures::open_pty().expect("sized PTY");
        set_terminal_size(master.as_fd(), (113, 37), (9, 18)).expect("set terminal size");
        let modes = termios::tcgetattr(&slave).expect("initial termios");

        let size = terminal_size(slave.as_fd()).expect("read terminal size");

        assert_eq!((size.ws_row, size.ws_col, size.ws_xpixel, size.ws_ypixel), (37, 113, 1017, 666));
        assert_eq!(
            format!("{:?}", termios::tcgetattr(&slave).expect("unchanged termios")),
            format!("{modes:?}")
        );
    }

    #[test]
    fn zero_dimensions_are_returned_unchanged() {
        const CHILD_ENV: &str = "SOMA_TERMINAL_ZERO_SIZE_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(CHILD_ENV, "terminal::tests::zero_dimensions_are_returned_unchanged");
            return;
        }

        let (master, _slave) = test_fixtures::open_pty().expect("zero-sized PTY");

        let size = terminal_size(master.as_fd()).expect("read terminal size");

        assert_eq!((size.ws_row, size.ws_col, size.ws_xpixel, size.ws_ypixel), (0, 0, 0, 0));
    }

    #[test]
    fn non_terminal_size_keeps_the_os_error() {
        let file = File::open("/dev/null").expect("non-terminal descriptor");

        let error = terminal_size(file.as_fd()).unwrap_err();

        assert_eq!(error.raw_os_error(), Some(rustix_io::Errno::NOTTY.raw_os_error()));
    }

    #[test]
    fn size_and_pixel_products_keep_their_16_bit_representation() {
        const CHILD_ENV: &str = "SOMA_TERMINAL_DIMENSIONS_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "terminal::tests::size_and_pixel_products_keep_their_16_bit_representation",
            );
            return;
        }

        let (master, slave) = test_fixtures::open_pty().expect("sizing PTY");
        let cases = [
            ((120, 40), (9, 18), (120, 40, 1080, 720)),
            ((0, 0), (9, 18), (0, 0, 0, 0)),
            ((65537, 65538), (65537, 32769), (1, 2, 1, 2)),
        ];

        for (cells, cell_pixels, expected) in cases {
            set_terminal_size(master.as_fd(), cells, cell_pixels).expect("set PTY size");
            let actual = termios::tcgetwinsize(slave.as_fd()).expect("read PTY size");

            assert_eq!(
                (actual.ws_col, actual.ws_row, actual.ws_xpixel, actual.ws_ypixel),
                expected,
                "cells={cells:?}, cell_pixels={cell_pixels:?}"
            );
        }
    }

    #[test]
    fn non_terminal_resize_keeps_the_os_error() {
        let file = File::open("/dev/null").expect("non-terminal descriptor");
        let error = set_terminal_size(file.as_fd(), (0, 0), (0, 0)).unwrap_err();

        assert_eq!(error.raw_os_error(), Some(rustix_io::Errno::NOTTY.raw_os_error()));
    }

    #[test]
    fn unread_bytes_are_pending_but_empty_and_eof_are_not() {
        let (mut reader, mut writer) = UnixStream::pair().expect("pending data stream");
        assert!(!has_pending_data(reader.as_fd()));

        writer
            .write_all(b"pending-\xff")
            .expect("write stream");

        assert!(has_pending_data(reader.as_fd()));
        let mut bytes = [0; 9];
        reader
            .read_exact(&mut bytes)
            .expect("drain stream");

        assert_eq!(&bytes, b"pending-\xff");
        assert!(!has_pending_data(reader.as_fd()));

        drop(writer);

        assert!(!has_pending_data(reader.as_fd()));
    }

    #[test]
    fn pty_bytes_still_in_flight_are_pending() {
        const CHILD_ENV: &str = "SOMA_TERMINAL_PENDING_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(CHILD_ENV, "terminal::tests::pty_bytes_still_in_flight_are_pending");
            return;
        }

        // A slave write may still be queued in the kernel when the master is probed immediately.
        for round in 0..20 {
            let (master, slave) = test_fixtures::open_pty().expect("pending data PTY");
            let mut slave = File::from(slave);

            slave
                .write_all(b"\x1b]11;gray\x07")
                .expect("write PTY slave");

            assert!(has_pending_data(master.as_fd()), "round {round}");
        }
    }

    #[test]
    fn failed_probe_returns_false() {
        let file = File::open("/dev/null").expect("unsupported descriptor");

        assert!(!has_pending_data(file.as_fd()));
    }

    #[test]
    fn termios_preserves_inherited_and_explicit_input_baud_rates() {
        const CHILD_ENV: &str = "SOMA_TERMINAL_TERMIOS_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "terminal::tests::termios_preserves_inherited_and_explicit_input_baud_rates",
            );
            return;
        }

        let (_master, slave) = test_fixtures::open_pty().expect("termios PTY");
        let original = termios::tcgetattr(&slave).expect("initial settings");

        for input_speed in [0, 9600] {
            let mut settings = original.clone();
            settings
                .set_input_speed(input_speed)
                .expect("input speed");
            settings
                .control_modes
                .insert(ControlModes::CLOCAL);

            apply_termios(slave.as_fd(), OptionalActions::Now, &settings).expect("apply settings");
            let actual = termios::tcgetattr(&slave).expect("applied settings");

            assert_eq!(actual.control_modes, settings.control_modes);
            assert_eq!(actual.output_speed(), settings.output_speed());
        }
    }
}
