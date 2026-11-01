//! Soma's tmux-compatible executable, delegating startup and process roles to the application crate.

use soma_app::entry;
fn main() {
    entry::main()
}
