use soma_mux::mux_timer::MuxDue;
use soma_mux::session::sessions::Sessions;

use super::server_borrow::ServerBorrow;
use crate::server_actions::ServerActions;
use crate::window_resizes::WindowResizes;

/// Locks a due attached session before recalculating sizes, as in `session_lock_timer()`.
/// Unrelated deadlines and missing or unattached sessions have no effects.
pub fn handle_deadline(server: ServerBorrow<'_>, due: MuxDue) {
    let Some(key) = Sessions::new(server.mux()).due_lock_session(due) else {
        return;
    };
    ServerActions::new(server).lock_session(key);
    WindowResizes::new(server).recalculate_all(false);
}

#[cfg(test)]
mod tests {
    use soma_config::options::option_store::OptionStore;
    use soma_config::options::schema::OptionScope;
    use soma_mux::mux_timer::{MuxDue, MuxTimer, MuxTimerOwner, MuxTimerTable};
    use soma_mux::session::sessions::{SessionInit, Sessions};
    use soma_slots::key::Key;

    use crate::test_fixtures as S;
    use crate::test_fixtures::RegisteredSession;

    fn session_init() -> SessionInit<'static> {
        let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
        options.set_number(b"status", 2);
        options.set_number(b"status-position", 1);
        options.set_number(b"lock-after-time", 0);
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::default(),
            options,
            termios: None,
        }
    }

    #[test]
    fn session_deadline_ignores_other_owners_kinds_and_detached_sessions() {
        use soma_runtime::runtime_startup;

        use crate::{session_lifecycle, session_lock};
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let key = session_lifecycle::create_session(fixture.borrow(), session_init());
        let mux = fixture
            .borrow()
            .mux();
        let timers = mux.timers();
        let order = timers.new_order();
        let owner = MuxTimerOwner::Session(key);
        let revision = timers.arm(owner, MuxTimer::SessionLock, order, timers.now());
        let due = MuxDue {
            owner,
            kind: MuxTimer::SessionLock,
            revision,
        };
        session_lock::handle_deadline(
            fixture.borrow(),
            MuxDue {
                owner: MuxTimerOwner::AlertQueue,
                ..due
            },
        );
        session_lock::handle_deadline(
            fixture.borrow(),
            MuxDue {
                kind: MuxTimer::WindowName,
                ..due
            },
        );
        session_lock::handle_deadline(fixture.borrow(), due);
        assert!(timers.is_armed(owner, MuxTimer::SessionLock));
        mux.with_registry(|registry| {
            assert_eq!(
                registry
                    .session(key)
                    .unwrap()
                    .attached(),
                0
            )
        });
    }

    #[test]
    fn stale_session_slot_deadline_does_not_resolve_or_dispatch() {
        use soma_runtime::runtime_startup;

        use crate::session_lock;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let old_key = fixture.key();
        let server = fixture
            .fixture()
            .borrow();
        let mux = server.mux();
        let timers = mux.timers();
        let old_order = timers.new_order();
        let now = timers.now();
        let table = MuxTimerTable::default();
        table.arm(MuxTimerOwner::Session(old_key), MuxTimer::SessionLock, old_order, now);
        let records = table.records();
        let cutoff = records
            .borrow()
            .revision_cutoff();
        let due = records
            .borrow_mut()
            .pop_due(now, cutoff)
            .unwrap();

        let old_owner = Sessions::new(mux)
            .take_reclaimable_session(old_key)
            .unwrap();
        drop(old_owner);
        let replacement_key = S::session(server, b"replacement");
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(replacement_key)
                .unwrap()
                .note_attached_client()
        });
        assert_eq!(
            replacement_key
                .data()
                .slot(),
            old_key
                .data()
                .slot()
        );
        assert_ne!(
            replacement_key
                .data()
                .generation(),
            old_key
                .data()
                .generation()
        );

        assert!(mux.with_registry(|registry| {
            registry
                .session(old_key)
                .is_none()
        }));
        session_lock::handle_deadline(server, due);

        let owner = Sessions::new(mux)
            .take_reclaimable_session(replacement_key)
            .unwrap();
        drop(owner);
    }
}
