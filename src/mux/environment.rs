use bstr::BString;
use std::cell::RefCell;

use crate::config::config_globals::ConfigGlobals;
use crate::kernel::environment::Environment;
use crate::kernel::error::bytes::build_bytes;
use crate::kernel::getversion;
use crate::kernel::model_key::SessionKey;
use crate::mux::mux_state::MuxState;

/// Builds the environment a child of `session` starts with (none for a job
/// outside any session): global variables, then the session's, then the terminal
/// identity when `include_term` is set, and last `TMUX` pointing back at this server.
/// Each store borrow ends before the next begins; the socket cell is read last to
/// preserve `environ_for_session()`'s sampling point rather than snapshotting it early.
///
/// # Panics
/// Panics if a supplied session is unregistered, on a cell borrow conflict, or on
/// any nested model borrow in debug builds. Missing or nonstring `default-terminal`
/// remains a fatal configuration invariant violation when terminal identity is requested.
pub fn child_environment(
    globals: &ConfigGlobals,
    mux: &MuxState,
    session: Option<SessionKey>,
    include_term: bool,
    socket_path: &RefCell<BString>,
) -> Environment {
    let mut environment = globals
        .global_environment()
        .borrow()
        .clone();
    let session_id = {
        let registry = mux.borrow_registry();
        match session {
            Some(key) => {
                let session = registry
                    .session(key)
                    .expect("child environment session is registered");
                environment.copy_from(session.environ());
                session
                    .id()
                    .get() as i32
            }
            None => -1,
        }
    };

    if include_term {
        let default_terminal = {
            let options = globals
                .global_options()
                .borrow();
            let Some(entry) = options.get_only(b"default-terminal") else {
                crate::fatalx!("missing option default-terminal");
            };
            BString::from(entry.required_string(b"default-terminal"))
        };
        environment.set(b"TERM", default_terminal, false);
        environment.set(b"TERM_PROGRAM", b"tmux", false);
        environment.set(b"TERM_PROGRAM_VERSION", getversion(), false);
        environment.set(b"COLORTERM", b"truecolor", false);
    }

    // C printed the unsigned session id with `%d`; -1 stands for no session.
    let socket_path = socket_path
        .borrow()
        .clone();
    let value = build_bytes(|formatted| {
        formatted.bytes(&socket_path);
        write!(formatted, ",{},{session_id}", std::process::id());
    });
    environment.set(b"TMUX", value, false);
    environment
}

#[cfg(test)]
mod tests {
    use super::child_environment;
    use crate::kernel::environment::Environment;
    use crate::kernel::getversion;
    use bstr::BString;

    mod child_environment {
        use super::{BString, child_environment, found, getversion, value};

        /// Session bytes overlay globals before terminal identity and the signed TMUX session id.
        #[test]
        fn session_overlay_precedes_terminal_identity_and_signed_tmux_id() {
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            core.set_socket_path(BString::from(b"/socket-\xfe"));
            globals
                .global_environment()
                .borrow_mut()
                .set(b"RAW", b"global", false);
            globals
                .global_environment()
                .borrow_mut()
                .set(b"SECRET", b"global", true);
            let definition = crate::config::options::OptionDef::find(b"default-terminal").unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            let session = crate::mux::test_support::register_session(&core, u32::MAX - 1, b"", 0);
            mux.with_registry_mut(|registry| {
                let environment = registry
                    .session_mut(session)
                    .unwrap()
                    .environ_mut();
                environment.set(b"RAW", b"session-\xff", false);
                environment.clear(b"SECRET");
                environment.set(b"TERM_PROGRAM", b"session", true);
                environment.set(b"TMUX", b"session", true);
            });

            let child = child_environment(
                mux.globals(),
                mux.mux(),
                Some(session),
                true,
                core.server_borrow()
                    .socket_path(),
            );

            assert_eq!(found(&child, b"RAW"), (value(b"session-\xff"), false));
            assert_eq!(found(&child, b"SECRET"), (None, true));
            assert_eq!(found(&child, b"TERM_PROGRAM"), (value(b"tmux"), false));
            let mut tmux = b"/socket-\xfe".to_vec();
            tmux.extend_from_slice(format!(",{},-2", std::process::id()).as_bytes());
            assert_eq!(found(&child, b"TMUX"), (value(&tmux), false));
        }

        /// Given a child requesting terminal identity, when built, then raw socket bytes and fixed version survive.
        #[test]
        fn terminal_identity_keeps_the_version_and_raw_socket_path() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            core.set_socket_path(BString::from(b"/socket-\xfe"));
            let definition = crate::config::options::OptionDef::find(b"default-terminal").unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);

            // When
            let child = child_environment(
                mux.globals(),
                mux.mux(),
                None,
                true,
                core.server_borrow()
                    .socket_path(),
            );

            // Then
            assert_eq!(found(&child, b"TERM_PROGRAM"), (value(b"tmux"), false));
            assert_eq!(found(&child, b"TERM_PROGRAM_VERSION"), (value(getversion()), false));
            assert_eq!(found(&child, b"COLORTERM"), (value(b"truecolor"), false));
            let expected = format!(",{},-1", std::process::id());
            let mut tmux = b"/socket-\xfe".to_vec();
            tmux.extend_from_slice(expected.as_bytes());
            assert_eq!(found(&child, b"TMUX"), (value(&tmux), false));
        }

        /// Given global raw and hidden values, when a sessionless child is built, then overlay bytes and TMUX survive.
        #[test]
        fn sessionless_children_keep_global_bytes_without_adding_terminal_identity() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            core.set_socket_path(BString::from(b"/socket-\xff"));
            globals
                .global_environment()
                .borrow_mut()
                .set(b"RAW", b"value-\xfe", false);
            globals
                .global_environment()
                .borrow_mut()
                .set(b"SECRET", b"hidden", true);
            globals
                .global_environment()
                .borrow_mut()
                .set(b"TERM", b"existing", false);

            // When
            let child = child_environment(
                mux.globals(),
                mux.mux(),
                None,
                false,
                core.server_borrow()
                    .socket_path(),
            );

            // Then
            assert_eq!(found(&child, b"RAW"), (value(b"value-\xfe"), false));
            assert_eq!(found(&child, b"SECRET"), (value(b"hidden"), true));
            assert_eq!(found(&child, b"TERM"), (value(b"existing"), false));
            let mut tmux = b"/socket-\xff,".to_vec();
            tmux.extend_from_slice(format!("{},-1", std::process::id()).as_bytes());
            assert_eq!(found(&child, b"TMUX"), (Some(BString::from(tmux)), false));
            assert!(
                child
                    .find(b"TERM_PROGRAM")
                    .is_none()
            );
        }
    }

    fn value(bytes: &[u8]) -> Option<BString> {
        Some(BString::from(bytes))
    }

    fn found(env: &Environment, name: &[u8]) -> (Option<BString>, bool) {
        let entry = env
            .find(name)
            .expect("the entry exists");
        (entry.value(), entry.is_hidden())
    }
}
