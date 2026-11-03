/// Reads terminal dimensions and controls descriptor nonblocking mode for native I/O.
/// Owns and executes the ordered terminal restoration plan during suspend or close.
pub mod tty_restore;
