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

use rustix::termios::{OptionalActions, Termios, tcsetattr};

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
        return tcsetattr(fd, action, settings).map_err(io::Error::from);
    }
    let mut inherited_speed = settings.clone();
    inherited_speed.set_input_speed(0)?;
    tcsetattr(fd, action, &inherited_speed).map_err(io::Error::from)
}
