//! Paste buffers: storage, naming and order.

/// Owns paste bytes and metadata used to order and display buffers.
pub mod paste_buffer;
/// Stores named buffers and stages mutations around notification delivery.
pub mod paste_store;
