//! Session creation and explicit disposal at the deferred-free boundary.

use soma_events::hooks::hook_monitor_state::release_hook_monitor;
use soma_kernel::model_key::SessionKey;
use soma_mux::session::sessions::{SessionInit, Sessions};
use soma_ui::status::view::StatusView;

use super::server_borrow::ServerBorrow;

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
    use soma_config::options::option_store::OptionStore;
    use soma_config::options::schema::OptionScope;
    use soma_mux::session::sessions::{SessionInit, Sessions};
    use soma_ui::status::view::StatusView;

    use crate::test_fixtures as S;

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

    /// The creation steps permit the UI cache to initialize while public lookup still cannot find the session.
    #[test]
    fn status_cache_is_initialized_before_session_indexing() {
        let fixture = S::ServerFixture::new();
        let mux = fixture
            .borrow()
            .mux();
        let sessions = Sessions::new(mux);
        let mut init = session_init();
        init.name = Some(b"creation-order");
        let key = sessions.register_session(init);
        assert_eq!(sessions.find(b"creation-order"), None);
        StatusView::new(
            fixture
                .borrow()
                .ui(),
        )
        .update_cache(key);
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

    mod creation {
        use crate::test_fixtures as S;

        fn owned_session_init() -> super::SessionInit<'static> {
            let mut init = super::session_init();
            init.name = Some(b"name\xff\0ignored");
            init.cwd = Some(b"/cwd\xfe\0ignored");
            init
        }

        /// Given no optional cwd or termios, when created, then no placeholder values are allocated.
        #[test]
        fn absent_optional_inputs_remain_absent() {
            use crate::session_lifecycle;
            // Given
            let fixture = S::ServerFixture::new();
            let mut init = owned_session_init();
            init.cwd = None;

            // When
            let key = session_lifecycle::create_session(fixture.borrow(), init);

            // Then
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert!(
                        session
                            .cwd()
                            .is_none(),
                        "cwd must remain absent"
                    );
                    assert!(
                        session
                            .tio()
                            .is_none(),
                        "termios must remain absent"
                    );
                });
        }
    }

    mod creation_inputs {
        use bstr::BString;
        use soma_config::options::option_owner::OptionOwner;

        use super::session_init;
        use crate::test_fixtures as S;

        /// Given owned environment and local options, when creating a session, then both remain local.
        #[test]
        fn local_components_survive_registration_without_changing_global_state() {
            use crate::session_lifecycle;
            // Given
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            let mut init = session_init();
            init.environment
                .set(b"LOCAL", b"value\xff", true);
            init.options
                .set_string(b"@local", b"option\xfe", false);

            // When
            let key = session_lifecycle::create_session(fixture.borrow(), init);

            // Then
            mux.with_registry(|registry| {
                let session = registry
                    .session(key)
                    .unwrap();
                let local = session
                    .environ()
                    .find(b"LOCAL")
                    .unwrap();
                assert_eq!(local.value(), Some(BString::from(b"value\xff")), "environment bytes");
                assert!(local.is_hidden(), "hidden marker lost");
                assert!(
                    session
                        .options()
                        .get_only(b"@local")
                        .is_some(),
                    "local option lost"
                );
                assert_eq!(session.key(), Some(key), "identity not bound");
                assert_eq!(session.creation_time(), session.activity_time(), "sampling point changed");
                assert_eq!(session.current_key(), None, "creation selected a window");
                assert!(
                    session
                        .last_windows()
                        .is_empty(),
                    "creation added history"
                );
            });
            assert_eq!(
                fixture
                    .borrow()
                    .formats()
                    .options(OptionOwner::Session(key))
                    .string(b"@local"),
                BString::from(b"option\xfe")
            );
            let global_environment = globals.global_environment();
            assert!(
                global_environment
                    .borrow()
                    .find(b"LOCAL")
                    .is_none(),
                "environment escaped its owner"
            );
            let global_session_options = globals.global_session_options();
            assert!(
                global_session_options
                    .borrow()
                    .get_only(b"@local")
                    .is_none(),
                "option escaped its owner"
            );
        }
    }

    #[test]
    fn create_session_preserves_bytes_retries_names_and_shares_the_creation_sample() {
        use crate::session_lifecycle;
        let fixture = S::ServerFixture::new();
        let mut named = session_init();
        named.name = Some(b"\xff-1\0ignored");
        let first = session_lifecycle::create_session(fixture.borrow(), named);
        let mut generated = session_init();
        generated.prefix = Some(b"\xff\0ignored");
        generated.cwd = Some(b"/tmp/\xff\0ignored");
        let second = session_lifecycle::create_session(fixture.borrow(), generated);
        let third = session_lifecycle::create_session(fixture.borrow(), session_init());
        fixture
            .borrow()
            .mux()
            .with_registry(|registry| {
                let first_session = registry
                    .session(first)
                    .unwrap();
                let second_session = registry
                    .session(second)
                    .unwrap();
                let third_session = registry
                    .session(third)
                    .unwrap();
                assert_eq!(
                    first_session
                        .id()
                        .get(),
                    0
                );
                assert_eq!(
                    second_session
                        .id()
                        .get(),
                    2
                );
                assert_eq!(second_session.name(), b"\xff-2");
                assert_eq!(second_session.cwd(), Some(bstr::BStr::new(b"/tmp/\xff")));
                assert_eq!((second_session.status_lines(), second_session.status_at()), (2, 1));
                assert_eq!(second_session.creation_time(), second_session.activity_time());
                assert!(
                    second_session
                        .tio()
                        .is_none()
                );
                assert_eq!(registry.session_key_by_name(b"\xff-1"), Some(first));
                assert_eq!(registry.session_key_by_name(b"\xff-2"), Some(second));
                assert_eq!(third_session.name(), b"3");
            });
        let sessions = Sessions::new(
            fixture
                .borrow()
                .mux(),
        );
        assert!(
            sessions
                .take_reclaimable_session(second)
                .is_none()
        );
        sessions.unpin(second, b"test");
        assert!(
            sessions
                .take_reclaimable_session(second)
                .is_some()
        );
    }
}
