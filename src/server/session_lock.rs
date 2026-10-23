use super::ServerBorrow;
use crate::deadline::DueDeadline;
use crate::mux::session::Sessions;
use crate::server::ServerActions;
use crate::server::window_resizes::WindowResizes;

/// Locks a due attached session before recalculating sizes, as in `session_lock_timer()`.
/// Unrelated deadlines and missing or unattached sessions have no effects.
pub fn handle_deadline(server: ServerBorrow<'_>, due: DueDeadline) {
    let Some(key) = Sessions::new(server.mux()).due_lock_session(due) else {
        return;
    };
    ServerActions::new(server).lock_session(key);
    WindowResizes::new(server).recalculate_all(false);
}
