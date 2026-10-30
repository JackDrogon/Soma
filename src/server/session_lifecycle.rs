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
    use crate::mux::session::Sessions;
    use crate::mux::test_support::session_init;
    use crate::server::test_support as S;
    use crate::ui::status::view::StatusView;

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
        use bstr::BString;

        use crate::config::options::OptionOwner;
        use crate::kernel::mux_id::SessionId;
        use crate::mux::session::SessionTime;
        use crate::mux::test_support::session::flags;
        use crate::mux::test_support::{TERMINAL_CONTROL_CODES, distinct_terminal_settings, owned_session_init};
        use crate::server::test_support as S;

        /// Given owned inputs with non-UTF-8 bytes, when created, then values retain the C string boundary.
        #[test]
        fn owned_inputs_keep_bytes_and_creation_precedes_activity() {
            // Given
            let fixture = S::ServerFixture::new();
            let mut init = owned_session_init();
            init.environment
                .set(b"MARKER", b"value\xff", true);
            init.termios = Some(distinct_terminal_settings());

            // When
            let key = crate::server::session_lifecycle::create_session(fixture.borrow(), init);

            // Then
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!(session.id(), SessionId::new(0), "first session ID");
                    assert_eq!(BString::from(session.name()), BString::from(b"name\xff"), "name bytes");
                    assert_eq!(
                        session
                            .cwd()
                            .map(BString::from),
                        Some(BString::from(b"/cwd\xfe")),
                        "cwd bytes"
                    );
                    assert_eq!(session.option_owner(), OptionOwner::Session(key), "registered option owner");
                    assert_eq!(session.key(), Some(key), "bound registry key");
                    assert_eq!(
                        session.creation_time(),
                        session.activity_time(),
                        "initial activity sampling point"
                    );
                    assert_eq!(session.last_attached_time(), SessionTime::default(), "unattached timestamp");
                    assert_eq!(session.attached(), 0, "no attached clients");
                    assert!(flags(session).is_empty(), "initial flags {:?}", flags(session));
                    assert!(
                        session
                            .current_key()
                            .is_none(),
                        "no current link"
                    );
                    assert!(
                        session
                            .windows()
                            .is_empty(),
                        "no windows"
                    );
                    assert!(
                        session
                            .last_windows()
                            .is_empty(),
                        "no previous windows"
                    );
                    assert!(
                        session
                            .options()
                            .get_only(b"status")
                            .is_some(),
                        "owned options retained"
                    );
                    let marker = session
                        .environ()
                        .find(b"MARKER")
                        .unwrap();
                    assert_eq!(marker.value(), Some(BString::from(b"value\xff")), "environment bytes");
                    assert!(marker.is_hidden(), "hidden environment flag");
                    let tio = session
                        .tio()
                        .unwrap();
                    assert_eq!(
                        (
                            tio.input_modes
                                .bits(),
                            tio.output_modes
                                .bits(),
                            tio.control_modes
                                .bits(),
                            tio.local_modes
                                .bits(),
                            tio.line_discipline
                        ),
                        (1, 2, 3, 4, 5)
                    );
                    for index in TERMINAL_CONTROL_CODES {
                        assert_eq!(tio.special_codes[index], 6, "terminal control byte {index:?}");
                    }
                });
        }

        /// Given no optional cwd or termios, when created, then no placeholder values are allocated.
        #[test]
        fn absent_optional_inputs_remain_absent() {
            // Given
            let fixture = S::ServerFixture::new();
            let mut init = owned_session_init();
            init.cwd = None;

            // When
            let key = crate::server::session_lifecycle::create_session(fixture.borrow(), init);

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

        use crate::config::options::OptionOwner;
        use crate::mux::test_support::session::lock_deadline_order;
        use crate::mux::test_support::session_init;
        use crate::server::test_support as S;

        /// Given one role root, when sessions are created, then each keeps a distinct increasing lock order.
        #[test]
        fn session_creation_allocates_distinct_lock_orders() {
            // Given
            let fixture = S::ServerFixture::new();

            // When
            let first = crate::server::session_lifecycle::create_session(fixture.borrow(), session_init());
            let second = crate::server::session_lifecycle::create_session(fixture.borrow(), session_init());

            // Then
            assert_ne!(first, second, "session registrations must remain independent");
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let first = registry
                        .session(first)
                        .unwrap();
                    let second = registry
                        .session(second)
                        .unwrap();
                    let first = lock_deadline_order(first).unwrap();
                    let second = lock_deadline_order(second).unwrap();
                    assert!(first < second, "lock orders: {first:?}, {second:?}");
                });
        }

        /// Given owned environment and local options, when creating a session, then both remain local.
        #[test]
        fn local_components_survive_registration_without_changing_global_state() {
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
            let key = crate::server::session_lifecycle::create_session(fixture.borrow(), init);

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
        let fixture = S::ServerFixture::new();
        let mut named = session_init();
        named.name = Some(b"\xff-1\0ignored");
        let first = crate::server::session_lifecycle::create_session(fixture.borrow(), named);
        let mut generated = session_init();
        generated.prefix = Some(b"\xff\0ignored");
        generated.cwd = Some(b"/tmp/\xff\0ignored");
        let second = crate::server::session_lifecycle::create_session(fixture.borrow(), generated);
        let third = crate::server::session_lifecycle::create_session(fixture.borrow(), session_init());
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
                assert_eq!(crate::mux::test_support::model_registry::session_pins(registry, second), Some(1));
            });
    }
}
