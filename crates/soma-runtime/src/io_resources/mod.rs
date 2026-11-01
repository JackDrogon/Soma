/// Non-cloneable pins of table-owned descriptors.
pub mod fd_lease;
/// The resource table: rooted descriptors, task admission and join debts.
pub mod io_resources;
/// Resource admission and retirement states.
pub mod lifecycle;
mod rooted;
