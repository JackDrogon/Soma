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

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::termios::{Winsize, tcgetwinsize};

/// Reads the live terminal's kernel dimensions without changing its modes.
pub fn terminal_size(fd: BorrowedFd<'_>) -> Option<Winsize> {
    tcgetwinsize(fd).ok()
}

/// Changes only `O_NONBLOCK` on a borrowed descriptor, preserving other flags and propagating fcntl errors.
pub fn set_nonblocking(fd: BorrowedFd<'_>, enabled: bool) -> io::Result<()> {
    let mut flags = fcntl_getfl(fd)?;
    flags.set(OFlags::NONBLOCK, enabled);
    fcntl_setfl(fd, flags)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;

    use rustix::termios::tcgetattr;
    use soma_platform::pty::open_pty;

    use super::{Winsize, terminal_size};

    mod dimensions {
        use super::*;

        /// Given a PTY with all four kernel dimensions, when queried, then each value is preserved.
        #[test]
        fn reads_cells_and_pixels_without_changing_termios() {
            // Given
            let expected = Winsize {
                ws_row: 37,
                ws_col: 113,
                ws_xpixel: 1017,
                ws_ypixel: 666,
            };
            let (_master, slave) = open_pty(None, Some(expected))
                .expect("sized PTY")
                .into_parts();
            let modes = tcgetattr(slave.as_fd()).expect("initial termios");
            // When
            let size = terminal_size(slave.as_fd()).expect("read terminal size");
            // Then
            assert_eq!((size.ws_row, size.ws_col, size.ws_xpixel, size.ws_ypixel), (37, 113, 1017, 666));
            assert_eq!(
                format!("{:?}", tcgetattr(slave.as_fd()).expect("unchanged termios")),
                format!("{modes:?}")
            );
        }

        /// Given zero-sized cells and pixels, when queried, then zero values are not replaced by defaults.
        #[test]
        fn zero_dimensions_are_returned_unchanged() {
            // Given
            let (master, _slave) = open_pty(None, None)
                .expect("zero-sized PTY")
                .into_parts();
            // When
            let size = terminal_size(master.as_fd()).expect("read terminal size");
            // Then
            assert_eq!((size.ws_row, size.ws_col, size.ws_xpixel, size.ws_ypixel), (0, 0, 0, 0));
        }

        /// Given a non-terminal descriptor, when queried, then the failure is represented as None.
        #[test]
        fn non_terminal_returns_none() {
            use std::fs;
            // Given
            let file = fs::File::open("/dev/null").expect("non-terminal descriptor");
            // When / Then
            assert!(terminal_size(file.as_fd()).is_none());
        }
    }
}
