use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::environment::Environment;
use crate::error::{CommandError, Error, KernelError, TargetObject};
use crate::format::format_single_from_target;
use bstr::{BString, ByteSlice};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_SET_ENVIRONMENT_ENTRY: CommandEntry = CommandEntry {
    name: c"set-environment",
    alias: Some(c"setenv"),
    args: ArgumentParseSpec {
        template: c"Fhgrt:u",
        lower: 1,
        upper: 2,
        cb: None,
    },
    usage: c"[-Fhgru] [-t target-session] variable [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_environment_exec,
};
fn cmd_set_environment_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let name = arguments
        .string(0)
        .expect("set-environment requires a variable name");
    if name.is_empty() {
        let error = Error::from(KernelError::EnvironmentNameEmpty);
        ctx.report(&error);
        return Err(error);
    }
    if name.contains(&b'=') {
        let error = Error::from(KernelError::EnvironmentNameEquals);
        ctx.report(&error);
        return Err(error);
    }
    let mut value = arguments.string(1);
    let expanded = if arguments.flag_count(b'F') != 0 {
        value.map(|value| format_single_from_target(ctx.core(), ctx.item_id(), value))
    } else {
        None
    };
    if let Some(expanded) = expanded.as_ref() {
        value = Some(expanded.as_bstr());
    }
    let unset = arguments.flag_count(b'u') != 0;
    let clear = arguments.flag_count(b'r') != 0;
    if value.is_some() && (unset || clear) {
        let error = Error::from(CommandError::ArgumentsValueWithFlag {
            flag: if unset { b'u' } else { b'r' },
        });
        ctx.report(&error);
        return Err(error);
    }
    if !unset && !clear && value.is_none() {
        let error = Error::from(CommandError::ArgumentsValueMissing);
        ctx.report(&error);
        return Err(error);
    }

    let hidden = arguments.flag_count(b'h') != 0;
    let apply = |environment: &mut Environment| {
        if unset {
            environment.unset(name);
        } else if clear {
            environment.clear(name);
        } else {
            environment.set(name, value.expect("the value was checked"), hidden);
        }
    };
    if arguments.flag_count(b'g') != 0 {
        let state = ctx.core();
        apply(
            &mut state
                .global_environment()
                .borrow_mut(),
        );
        return Ok(CmdFlow::Normal);
    }
    let updated = target
        .session_key()
        .is_some_and(|session_key| {
            ctx.core()
                .with_registry_mut(|registry| {
                    let Some(session) = registry.session_mut(session_key) else {
                        return false;
                    };
                    apply(session.environ_mut());
                    true
                })
        });
    if !updated {
        let error = Error::from(match arguments.get(b't') {
            Some(target_name) => CommandError::TargetUnknown {
                object: TargetObject::Session,
                name: BString::from(target_name),
            },
            None => CommandError::TargetCurrentMissing {
                object: TargetObject::Session,
            },
        });
        ctx.report(&error);
        return Err(error);
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::app::server_actions::ServerActions;
    use crate::command::arguments::{ArgString, ArgValue};
    use crate::command::cmd::CmdList;
    use crate::command::cmd::test_support::parse_command;
    use crate::command::cmd_queue::{cmdq_get_command, cmdq_next};
    use crate::command::command_queues::CommandQueues;
    use crate::command::parser::CmdParseFlags;
    use crate::config::options::{OPTIONS_TABLE, OptionScope};
    use std::rc::Rc;

    type RefusalCase<'a> = (&'a [&'a [u8]], Option<&'a [u8]>);

    /// Runs real argv commands and checks both reporting and pruning of the rest of the failed group.
    fn assert_refusals(
        cases: &[RefusalCase<'_>],
        setup: impl FnOnce(&CoreState, &mut RoleDriver) -> Option<crate::mux::model::ClientKey>,
    ) {
        run_role(|| async {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            for definition in OPTIONS_TABLE {
                for (scope, options) in [
                    (OptionScope::SERVER, core.global_options()),
                    (OptionScope::SESSION, core.global_session_options()),
                    (OptionScope::WINDOW, core.global_window_options()),
                ] {
                    if definition
                        .scope
                        .contains(scope)
                    {
                        let command = definition.default_command(core);
                        options
                            .borrow_mut()
                            .set_default_prepared(core, definition, command);
                    }
                }
            }
            let mut driver = RoleDriver::start(owner).unwrap();
            crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
            let status_client = setup(core, &mut driver);
            for &(words, diagnostic) in cases {
                let mut values: Vec<_> = words
                    .iter()
                    .map(|word| ArgValue::String(ArgString::from(*word)))
                    .collect();
                let mut list = CmdList::new(core);
                list.append(parse_command(&mut values, None, 0, CmdParseFlags::empty()).unwrap());
                let marker = [b"set-environment".as_slice(), b"-g", b"REFUSAL_REACHED", b"yes"];
                let mut marker: Vec<_> = marker
                    .iter()
                    .map(|word| ArgValue::String(ArgString::from(*word)))
                    .collect();
                list.append(parse_command(&mut marker, None, 0, CmdParseFlags::empty()).unwrap());
                CommandQueues::new(core).append(None, cmdq_get_command(Rc::new(list), None));
                let before = ServerActions::new(core)
                    .messages_newest_first()
                    .len();

                // When
                cmdq_next(None, &mut driver.io_context());

                // Then: even quiet errors fail; only the command itself is logged without a report.
                let messages = ServerActions::new(core).messages_newest_first();
                assert_eq!(messages.len(), before + 1 + usize::from(diagnostic.is_some()), "{words:?}");
                if let Some(diagnostic) = diagnostic {
                    let mut expected = Vec::new();
                    let mut diagnostic = diagnostic.to_vec();
                    if let Some(client) = status_client {
                        core.with_registry(|registry| {
                            expected.extend_from_slice(
                                registry
                                    .client(client)
                                    .unwrap()
                                    .name(),
                            );
                        });
                        expected.push(b' ');
                        diagnostic[0].make_ascii_uppercase();
                        crate::app::server_client::ClientView::new(core, client).read(|client| {
                            assert_eq!(client.message_string(), Some(diagnostic.as_bstr()), "{words:?}");
                        });
                    }
                    expected.extend_from_slice(b"message: ");
                    expected.extend_from_slice(&diagnostic);
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        expected,
                        "{words:?}"
                    );
                }
                assert!(
                    core.global_environment()
                        .borrow()
                        .find(b"REFUSAL_REACHED")
                        .is_none(),
                    "{words:?} did not fail"
                );
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod environment {
        use super::*;

        /// Given invalid variable names, value flags and missing sessions, when set, then each reports once and fails.
        #[test]
        fn names_values_and_targets() {
            assert_refusals(
                &[
                    (&[b"set-environment", b"", b"value"], Some(b"empty variable name")),
                    (&[b"set-environment", b"A=B", b"value"], Some(b"variable name contains =")),
                    (&[b"set-environment", b"-u", b"A", b"value"], Some(b"can't specify a value with -u")),
                    (&[b"set-environment", b"-r", b"A", b"value"], Some(b"can't specify a value with -r")),
                    (&[b"set-environment", b"A"], Some(b"no value specified")),
                    (&[b"set-environment", b"A", b"value"], Some(b"no current session")),
                    (
                        &[b"set-environment", b"-t", b"absent-\xff", b"A", b"value"],
                        Some(b"no such session: absent-\xff"),
                    ),
                ],
                |_, _| None,
            );
        }

        /// Given missing sessions and raw variable names, when shown, then target priority and diagnostic bytes survive.
        #[test]
        fn missing_names_preserve_bytes() {
            assert_refusals(
                &[
                    (&[b"show-environment"], Some(b"no current session")),
                    (&[b"show-environment", b"-t", b"absent-\xff"], Some(b"no such session: absent-\xff")),
                    (
                        &[b"show-environment", b"-g", b"-t", b"absent-\xff"],
                        Some(b"no such session: absent-\xff"),
                    ),
                    (&[b"show-environment", b"-g", b"absent-\xff"], Some(b"unknown variable: absent-\xff")),
                ],
                |_, _| None,
            );
        }
    }

    mod keys {
        use super::*;
        use crate::config::key_bindings::KeyTableRef;

        /// Given bad keys, tables and flag combinations, when bindings are changed or listed, then refusal bytes survive.
        #[test]
        fn invalid_bindings_report_once() {
            assert_refusals(
                &[
                    (&[b"bind-key", b"bad-key-\xff"], Some(b"unknown key: bad-key-\xff")),
                    (&[b"bind-key", b"x", b"absent-command"], Some(b"unknown command: absent-command")),
                    (&[b"bind-key", b"x", b"absent-command", b"arg"], Some(b"unknown command: absent-command")),
                    (&[b"unbind-key", b"-a", b"x"], Some(b"key given with -a")),
                    (&[b"unbind-key", b"-a", b"-T", b"absent-\xff"], Some(b"table absent-\xff doesn't exist")),
                    (&[b"unbind-key"], Some(b"missing key")),
                    (&[b"unbind-key", b"bad-key-\xff"], Some(b"unknown key: bad-key-\xff")),
                    (&[b"unbind-key", b"-T", b"absent-\xff", b"x"], Some(b"table absent-\xff doesn't exist")),
                    (&[b"list-keys", b"bad-key-\xff"], Some(b"invalid key: bad-key-\xff")),
                    (&[b"list-keys", b"-O", b"invalid"], Some(b"invalid sort order")),
                    (&[b"list-keys", b"-T", b"absent-\xff"], Some(b"table absent-\xff doesn't exist")),
                    (&[b"list-keys", b"-T", b"empty", b"x"], Some(b"unknown key: x")),
                ],
                |core, _| {
                    KeyTableRef::lookup(core, b"empty", true).unwrap();
                    None
                },
            );
        }

        /// Given quiet unbind errors, when executed, then each fails without reporting or executing its successor.
        #[test]
        fn quiet_errors_still_fail() {
            assert_refusals(
                &[
                    (&[b"unbind-key", b"-qa", b"x"], None),
                    (&[b"unbind-key", b"-qa", b"-T", b"absent-\xff"], None),
                    (&[b"unbind-key", b"-q"], None),
                    (&[b"unbind-key", b"-q", b"bad-key-\xff"], None),
                    (&[b"unbind-key", b"-qT", b"absent-\xff", b"x"], None),
                ],
                |_, _| None,
            );
        }
    }

    mod wait_channels {
        use super::*;

        /// Given clientless waits and absent channels or event waiters, when invoked, then raw names and failures survive.
        #[test]
        fn unavailable_waits_report_once() {
            assert_refusals(
                &[
                    (&[b"wait-for", b"-E", b"invalid-\xff"], Some(b"invalid event: invalid-\xff")),
                    (&[b"wait-for", b"-E", b"session-created"], Some(b"not able to wait")),
                    (
                        &[b"wait-for", b"-Ew", b"absent-\xff", b"session-created"],
                        Some(b"waiter absent-\xff not found"),
                    ),
                    (&[b"wait-for", b"channel"], Some(b"not able to wait")),
                    (&[b"wait-for", b"-L", b"channel"], Some(b"not able to lock")),
                    (&[b"wait-for", b"-U", b"channel-\xff"], Some(b"channel channel-\xff not locked")),
                ],
                |_, _| None,
            );
        }
    }

    mod sending {
        use super::*;

        /// A real pane linked to a named session, so queue target resolution exercises the handler.
        fn target_pane(core: &CoreState) -> crate::mux::model::PaneKey {
            let (window, pane, _) = crate::mux::layout::test_support::split_window(core, 80, 24);
            let session = crate::app::server_client::test_support::session(core, b"keys");
            let link = core
                .sessions()
                .attach(session, window, 0)
                .unwrap();
            core.sessions()
                .set_current(session, Some(link));
            pane
        }

        /// Given no active mode or mouse event, when sent, then the command fails before injecting a key.
        #[test]
        fn missing_mode_and_mouse() {
            assert_refusals(
                &[
                    (&[b"send-keys", b"-t", b"keys:0.0", b"-X", b"cancel"], Some(b"not in a mode")),
                    (&[b"send-keys", b"-t", b"keys:0.0", b"-M"], Some(b"no mouse target")),
                    (&[b"send-keys", b"-t", b"keys:0.0", b"-N", b"0"], Some(b"repeat count too small")),
                ],
                |core, _| {
                    target_pane(core);
                    None
                },
            );
        }

        /// Given clock mode without command support, when mode commands are sent, then both prefix paths refuse.
        #[test]
        fn unsupported_mode_refused() {
            assert_refusals(
                &[
                    (&[b"send-keys", b"-t", b"keys:0.0", b"-N", b"2", b"-X", b"cancel"], Some(b"not in a mode")),
                    (&[b"send-keys", b"-t", b"keys:0.0", b"-N", b"2"], Some(b"not in a mode")),
                    (&[b"send-keys", b"-t", b"keys:0.0", b"-X", b"cancel"], Some(b"not in a mode")),
                ],
                |core, _| {
                    let pane = target_pane(core);
                    assert!(
                        core.modes()
                            .set_pane(pane, None, &crate::ui::window_clock::WINDOW_CLOCK_MODE, None, None, None)
                    );
                    None
                },
            );
        }

        /// Given a read-only target client, when sending ordinary keys, then the command reports refusal and fails.
        #[test]
        fn read_only_client_refused() {
            assert_refusals(
                &[(&[b"send-keys", b"-t", b"keys:0.0", b"-c", b"", b"x"], Some(b"client is read-only"))],
                |core, driver| {
                    target_pane(core);
                    let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                    let client = crate::app::server_client::create_client_from_fd(core, socket.into(), driver);
                    let view = crate::app::server_client::ClientView::new(core, client);
                    view.set_session(
                        core.sessions()
                            .find(b"keys"),
                    );
                    view.update(|client| {
                        client.apply_flags(
                            crate::app::server_client::ClientFlags::READ_ONLY,
                            crate::app::server_client::ClientFlags::empty(),
                        );
                    });
                    Some(client)
                },
            );
        }
    }
}
