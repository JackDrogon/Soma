//! What IO means to Soma, without any domain words: a resource is an entry in a table; its single owner holds a
//! handle, everyone else a copyable reference that goes stale once the resource closes; one generic pump task per
//! stream performs the reads and writes the entry asks for.

mod entry;
/// Single ownership, non-owning references and explicit close modes.
pub mod handle;
/// The resource table that owns every stream.
pub mod io;
/// OS resource kinds and their capabilities.
pub mod kind;
/// One stream's operations and retained input offsets.
pub mod port;
/// One generic read/write task per stream.
pub mod pump;
/// The stream interface stored in resource entries.
pub mod stream;
