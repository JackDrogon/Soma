//! Pseudo-terminal pairs, opened the way glibc's `openpty` opens them.

use std::os::fd::OwnedFd;

use rustix::io;
use rustix::process::{ioctl_tiocsctty, setsid};
use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use rustix::termios::{OptionalActions, Termios, Winsize, tcsetattr, tcsetwinsize};

/// Both ends of a new pseudo-terminal.
pub struct Pty {
    /// The multiplexer's end.
    master: OwnedFd,
    /// The terminal a child process runs on.
    slave: OwnedFd,
}

impl Pty {
    /// Transfers the master and slave descriptors in their declaration order.
    pub fn into_parts(self) -> (OwnedFd, OwnedFd) {
        (self.master, self.slave)
    }

    /// Makes the slave this process's controlling terminal and standard streams, as glibc's `login_tty` does
    /// in a `forkpty` child, then closes both ends. It neither allocates nor unwinds, so a just-forked child
    /// may call it.
    pub fn login(self) -> io::Result<()> {
        setsid()?;
        ioctl_tiocsctty(&self.slave)?;
        dup2_stdin(&self.slave)?;
        dup2_stdout(&self.slave)?;
        dup2_stderr(&self.slave)
    }
}

/// Opens a pseudo-terminal as glibc's `openpty` does: neither end is close-on-exec or becomes a controlling
/// terminal, and the optional settings (applied with `TCSAFLUSH`) and size go to the slave.
pub fn open_pty(termios: Option<&Termios>, size: Option<Winsize>) -> io::Result<Pty> {
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY;
    let master = openpt(flags)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let slave = ioctl_tiocgptpeer(&master, flags)?;
    if let Some(termios) = termios {
        tcsetattr(&slave, OptionalActions::Flush, termios)?;
    }
    if let Some(size) = size {
        tcsetwinsize(&slave, size)?;
    }
    Ok(Pty {
        master,
        slave,
    })
}

#[cfg(test)]
mod tests {
    use rustix::io::{FdFlags, fcntl_getfd, read, write};
    use rustix::termios::{LocalModes, tcgetattr, tcgetwinsize};

    use super::*;

    mod open_pty {
        use super::*;

        /// Given settings and a size, when a pair is opened, then the slave has both and neither end is close-on-exec.
        #[test]
        fn applies_settings_and_size_to_the_slave() {
            // Given
            let reference = open_pty(None, None).expect("open a reference pty");
            let mut settings = tcgetattr(&reference.slave).expect("read default settings");
            settings
                .local_modes
                .remove(LocalModes::ECHO);
            let size = Winsize {
                ws_row: 24,
                ws_col: 80,
                ws_xpixel: 640,
                ws_ypixel: 480,
            };
            // When
            let pty = open_pty(Some(&settings), Some(size)).expect("open a configured pty");
            // Then
            let applied = tcgetattr(&pty.slave).expect("read applied settings");
            assert!(
                !applied
                    .local_modes
                    .contains(LocalModes::ECHO),
                "settings were not applied"
            );
            let actual = tcgetwinsize(&pty.slave).expect("read applied size");
            assert_eq!((actual.ws_row, actual.ws_col, actual.ws_xpixel, actual.ws_ypixel), (24, 80, 640, 480));
            for end in [&pty.master, &pty.slave] {
                let flags = fcntl_getfd(end).expect("read descriptor flags");
                assert!(!flags.contains(FdFlags::CLOEXEC), "an end is close-on-exec");
            }
        }

        /// Given a new pair, when a line is written to the master, then the slave reads it.
        #[test]
        fn master_input_reaches_the_slave() {
            // Given
            let pty = open_pty(None, None).expect("open a pty");
            // When
            write(&pty.master, b"hi\n").expect("write to the master");
            // Then
            let mut line = [0; 8];
            let length = read(&pty.slave, &mut line).expect("read from the slave");
            assert_eq!(&line[..length], b"hi\n");
        }
    }
}
