//! What IO means to Soma, without any domain words: a stream is an entry in a table; its single owner holds a
//! handle, everyone else a copyable reference that goes stale once the resource closes; one generic read/write loop
//! per stream performs the reads and writes the entry asks for.

/// Waiting for a child process the role's signal phase reaps.
pub mod child_wait;
mod entry;
/// Single ownership, non-owning references and explicit close modes.
pub mod handle;
/// The resource table that owns every stream.
pub mod io;
/// One generic read/write loop per stream.
pub mod io_loop;
/// OS resource kinds and their capabilities.
pub mod kind;
/// Listening resources and the accepting adapter contract, separate from byte streams.
pub mod listener;
/// One stream's operations and retained input offsets.
pub mod port;
/// The stream interface stored in resource entries.
pub mod stream;
