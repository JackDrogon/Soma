//! Session creation and explicit disposal at the deferred-free boundary.

use super::ServerBorrow;
use crate::events::hooks::release_hook_monitor;
use crate::kernel::model_key::SessionKey;
use crate::mux::session::{SessionInit, Sessions};
use crate::ui::status::view::StatusView;

/// Port of `session_create()`: initialize status between storage registration and public indexing.
pub fn create_session(server: ServerBorrow<'_>, init: SessionInit<'_>) -> SessionKey {
    // Step 1: obtain a bound key while the session remains absent from public indexes.
    let sessions = Sessions::new(server.mux());
    let key = sessions.register_session(init);
    // Step 2: the UI cache must be ready before the session becomes discoverable.
    StatusView::new(server.ui()).update_cache(key);
    // Step 3: publish the session and sample creation/activity at the original point.
    sessions.finish_session_creation(key);
    key
}

/// Port of `session_free()`: release option monitors before disposing the reclaimable model owner.
pub fn reclaim_session(server: ServerBorrow<'_>, key: SessionKey) {
    // Step 1: stale or pinned sessions remain untouched, including their option registrations.
    let Some(mut owner) = Sessions::new(server.mux()).take_reclaimable_session(key) else {
        return;
    };
    // Step 2: registration teardown may re-enter repositories, so no model borrow survives here.
    for monitor in owner
        .options_mut()
        .take_monitors()
    {
        release_hook_monitor(
            server
                .control()
                .events(),
            monitor,
        );
    }
    drop(owner);
}

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    use crate::mux::session::Sessions;
    use crate::mux::test_support::session_init;
    use crate::ui::status::view::StatusView;

    /// The creation steps permit the UI cache to initialize while public lookup still cannot find the session.
    #[test]
    fn status_cache_is_initialized_before_session_indexing() {
        let core = CoreState::new();
        let mux = core.mux_borrow();
        let sessions = Sessions::new(mux);
        let mut init = session_init();
        init.name = Some(b"creation-order");
        let key = sessions.register_session(init);
        assert_eq!(sessions.find(b"creation-order"), None);
        StatusView::new(core.ui_borrow()).update_cache(key);
        mux.with_registry(|registry| {
            let session = registry
                .session(key)
                .unwrap();
            assert_eq!((session.status_lines(), session.status_at()), (2, 1));
            assert_eq!(registry.session_key_by_name(b"creation-order"), None);
            assert_eq!(session.creation_time(), Default::default());
        });
        sessions.finish_session_creation(key);
        assert_eq!(sessions.find(b"creation-order"), Some(key));
        mux.with_registry(|registry| {
            let session = registry
                .session(key)
                .unwrap();
            assert_eq!(session.creation_time(), session.activity_time());
        });
    }
}
