use super::ServerBorrow;
use crate::events::payload::window_notifications::prepare_alert;
use crate::mux::{MuxEffect, MuxEffects, MuxNotice};
use crate::server::input_effects::invalidate;

/// Executes domain effects in recorded order at a use case's original C effect point.
/// Notification preparation and synchronous delivery stay adjacent, outside every model borrow.
///
/// # Panics
/// Debug builds reject held registry borrows; notice targets must remain live through execution.
pub fn flush(server: ServerBorrow<'_>, effects: &mut MuxEffects) {
    let mux = server.mux();
    mux.mux()
        .assert_registry_unborrowed();
    for effect in effects.drain() {
        match effect {
            MuxEffect::Notice(MuxNotice::Alert {
                kind,
                winlink,
            }) => {
                let notice = prepare_alert(mux, kind, winlink);
                crate::server::event_dispatch::fire(server, notice);
            }
            MuxEffect::Invalidate(invalidation) => invalidate(server, invalidation),
        }
    }
}
