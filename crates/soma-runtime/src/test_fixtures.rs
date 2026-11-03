use std::io;
use std::os::fd::OwnedFd;

use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};

#[cfg(soma_internal_resource_probe)]
use crate::census::resource_census::OwnerFamily;

/// Test table mirroring the role's family names and order, so a census here covers what the role's does.
#[cfg(soma_internal_resource_probe)]
pub(crate) const OWNER_FAMILIES: [OwnerFamily; 8] = [
    OwnerFamily::new("streams"),
    OwnerFamily::new("tasks"),
    OwnerFamily::new("control"),
    OwnerFamily::new("job"),
    OwnerFamily::new("file"),
    OwnerFamily::new("peer"),
    OwnerFamily::new("tty"),
    OwnerFamily::new("scm-rights"),
];

/// Opens a PTY master and slave without close-on-exec or controlling-terminal acquisition.
pub(crate) fn open_pty() -> io::Result<(OwnedFd, OwnedFd)> {
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY;
    let master = openpt(flags)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let slave = ioctl_tiocgptpeer(&master, flags)?;
    Ok((master, slave))
}
