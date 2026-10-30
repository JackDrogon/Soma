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

#[cfg(test)]
mod tests {
    use crate::deadline::{DeadlineKind, DeadlineOwner, Deadlines, DueDeadline};
    use crate::kernel::slots::Key;
    use crate::mux::test_support::{insert_session, session_init};
    use crate::server::test_support as S;
    use crate::server::test_support::RegisteredSession;
    use tokio::time::Instant;

    #[test]
    fn session_deadline_ignores_other_owners_kinds_and_detached_sessions() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let key = crate::server::session_lifecycle::create_session(fixture.borrow(), session_init());
        let mux = fixture
            .borrow()
            .mux();
        let order = mux.with_registry(|registry| {
            let session = registry
                .session(key)
                .unwrap();
            crate::mux::test_support::session::lock_deadline_order(session).unwrap()
        });
        let owner = DeadlineOwner::Session(key);
        let revision = mux
            .deadlines()
            .arm(owner, DeadlineKind::SessionLock, order, Instant::now());
        let due = DueDeadline {
            owner,
            kind: DeadlineKind::SessionLock,
            revision,
        };
        crate::server::session_lock::handle_deadline(
            fixture.borrow(),
            DueDeadline {
                owner: DeadlineOwner::Role,
                ..due
            },
        );
        crate::server::session_lock::handle_deadline(
            fixture.borrow(),
            DueDeadline {
                kind: DeadlineKind::ServerTidy,
                ..due
            },
        );
        crate::server::session_lock::handle_deadline(fixture.borrow(), due);
        assert!(
            mux.deadlines()
                .is_armed(owner, DeadlineKind::SessionLock)
        );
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
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let old_key = fixture.key();
        let server = fixture
            .fixture()
            .borrow();
        let mux = server.mux();
        let old_order = mux.with_registry(|registry| {
            let session = registry
                .session(old_key)
                .unwrap();
            crate::mux::test_support::session::lock_deadline_order(session).unwrap()
        });
        let now = Instant::now();
        let mut deadlines = Deadlines::default();
        deadlines.register(DeadlineOwner::Session(old_key), DeadlineKind::SessionLock, old_order, now);
        let cutoff = deadlines.revision_cutoff();
        let due = deadlines
            .pop_due(now, cutoff)
            .unwrap();

        let old_owner = mux
            .with_registry_mut(|registry| {
                crate::mux::test_support::model_registry::remove_session(registry, old_key)
            })
            .unwrap();
        drop(old_owner);
        let replacement_key = insert_session(mux, 1);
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
        crate::server::session_lock::handle_deadline(server, due);

        let owner = mux
            .with_registry_mut(|registry| {
                crate::mux::test_support::model_registry::remove_session(registry, replacement_key)
            })
            .unwrap();
        drop(owner);
    }
}
