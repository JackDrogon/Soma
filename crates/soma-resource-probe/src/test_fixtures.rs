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
