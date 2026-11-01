/// Reads terminal dimensions and controls descriptor nonblocking mode for native I/O.
pub mod terminal_modes;
/// Owns and executes the ordered terminal restoration plan during suspend or close.
pub mod tty_restore;
/// Defines epoch-tagged terminal I/O events and bounded output channels.
pub mod tty_transport;
