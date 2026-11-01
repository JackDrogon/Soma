use bstr::{BString, ByteSlice};
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::expander::format_single_from_target;
use soma_kernel::environment::environment::Environment;
use soma_kernel::error::{CommandError, Error, KernelError, Result, TargetObject};
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;

pub(crate) const CMD_SET_ENVIRONMENT_EXEC: CmdExec = cmd_set_environment_exec;
/// Executes `set-environment`, port of `cmd_set_environment_exec()` in `cmd-set-environment.c`.
/// Updates the global (`-g`) or resolved `-t` session environment: `-F` expands, `-h` hides, `-u`
/// removes, and `-r` marks a variable unset. Reports invalid names/value combinations or missing sessions.
/// This port validates value combinations before checking whether the target session is still live.
/// # Panics
/// Panics if argument validation did not provide a variable name or a normal set value.
/// # Errors
/// Reports name, value/flag or missing-session refusals without mutating the selected environment.
fn cmd_set_environment_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let name = arguments
        .string(0)
        .expect("set-environment requires a variable name");
    // Step 1: validate the name before format expansion can have observable effects.
    validate_environment_name(ctx, name)?;
    let mut value = arguments.string(1);
    let expanded = if arguments.flag_count(b'F') != 0 {
        value.map(|value| format_single_from_target(command_pack.formats(), ctx.item_id(), value))
    } else {
        None
    };
    if let Some(expanded) = expanded.as_ref() {
        value = Some(expanded.as_bstr());
    }
    // Step 2: reject value/flag combinations before selecting and mutating the environment.
    validate_environment_value(command, ctx, value.is_some())?;
    let unset = arguments.flag_count(b'u') != 0;
    let clear = arguments.flag_count(b'r') != 0;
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
    // Step 3: apply the same validated operation to global or live session storage.
    let mux = command_pack.mux();
    if arguments.flag_count(b'g') != 0 {
        let globals = mux.globals();
        apply(
            &mut globals
                .global_environment()
                .borrow_mut(),
        );
        return Ok(QueueFlow::Normal);
    }
    let updated = target
        .session_key()
        .is_some_and(|session_key| {
            mux.with_registry_mut(|registry| {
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
    Ok(QueueFlow::Normal)
}

/// Checks variable-name bytes from `cmd_set_environment_exec()` before expanding the value.
/// # Errors
/// Reports an empty name before checking for an equals sign, retaining the original refusal order.
fn validate_environment_name(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> Result<()> {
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
    Ok(())
}

/// Checks the value/operation combinations used by `cmd_set_environment_exec()` after expansion.
/// Retains `-u` precedence over `-r`; does not borrow or modify an environment.
/// # Errors
/// Reports and returns a forbidden value with `-u`/`-r`, or a missing value for a normal set.
fn validate_environment_value(command: &Command, ctx: &CmdCtx<'_, '_>, has_value: bool) -> Result<()> {
    let arguments = command.args();
    let unset = arguments.flag_count(b'u') != 0;
    let clear = arguments.flag_count(b'r') != 0;
    if has_value && (unset || clear) {
        let error = Error::from(CommandError::ArgumentsValueWithFlag {
            flag: if unset { b'u' } else { b'r' },
        });
        ctx.report(&error);
        return Err(error);
    }
    if !unset && !clear && !has_value {
        let error = Error::from(CommandError::ArgumentsValueMissing);
        ctx.report(&error);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_client::client_view::ClientView;
    use soma_command::parser;
    use soma_command::queue::queues::cmdq_next;
    use soma_config::options::schema::OptionScope;
    use soma_config::options::table::OPTIONS_TABLE;
    use soma_kernel::model_key::ClientKey;
    use soma_language::arg_string::ArgString;
    use soma_language::arg_value::ArgValue;
    use soma_language::catalogue::registration;
    use soma_language::cmd_list::CmdList;
    use soma_language::cmd_parse_flags::CmdParseFlags;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_server::client_session::set_client_session;
    use soma_test_harness::local_runtime::run_local as run_role;

    use super::*;
    use crate::table;
    use crate::test_fixtures::{CommandFixture, IoFixture, finish_loading};

    type RefusalCase<'a> = (&'a [&'a [u8]], Option<&'a [u8]>);

    /// Runs real argv commands and checks both reporting and pruning of the rest of the failed group.
    fn assert_refusals(
        cases: &[RefusalCase<'_>],
        setup: impl FnOnce(&CommandFixture, &mut IoFixture) -> Option<ClientKey>,
    ) {
        run_role(|| async {
            // Given
            let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
            let root = owner.shared_state();
            let core = root.as_ref();
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            for definition in OPTIONS_TABLE {
                for (scope, options) in [
                    (OptionScope::SERVER, globals.global_options()),
                    (OptionScope::SESSION, globals.global_session_options()),
                    (OptionScope::WINDOW, globals.global_window_options()),
                ] {
                    if definition
                        .scope
                        .contains(scope)
                    {
                        let command = definition
                            .default_command()
                            .and_then(|bytes| parser::entry::parse(core.command_borrow(), bytes, None).ok());
                        options
                            .borrow_mut()
                            .set_default(definition, command);
                    }
                }
            }
            let mut driver = IoFixture::start(owner).unwrap();
            finish_loading(core.command_borrow(), &mut driver.io_context());
            let status_client = setup(core, &mut driver);
            for &(words, diagnostic) in cases {
                let mut values: Vec<_> = words
                    .iter()
                    .map(|word| ArgValue::String(ArgString::from(*word)))
                    .collect();
                let mut list = CmdList::new(
                    core.client_borrow()
                        .queue()
                        .list_groups(),
                    mux.widths(),
                );
                registration::append_parsed(&mut list, &mut values, None, 0, CmdParseFlags::empty()).unwrap();
                let marker = [b"set-environment".as_slice(), b"-g", b"REFUSAL_REACHED", b"yes"];
                let mut marker: Vec<_> = marker
                    .iter()
                    .map(|word| ArgValue::String(ArgString::from(*word)))
                    .collect();
                registration::append_parsed(&mut list, &mut marker, None, 0, CmdParseFlags::empty()).unwrap();
                core.client_borrow()
                    .admission()
                    .append(status_client, cmdq_get_command(Rc::new(list), None));
                let before = ui
                    .message_log()
                    .newest_first()
                    .len();

                // When
                cmdq_next(core.command_borrow(), status_client, &mut driver.io_context());

                // Then: even quiet errors fail; only the command itself is logged without a report.
                let messages = ui
                    .message_log()
                    .newest_first();
                assert_eq!(messages.len(), before + 1 + usize::from(diagnostic.is_some()), "{words:?}");
                if let Some(diagnostic) = diagnostic {
                    let mut expected = Vec::new();
                    let mut diagnostic = diagnostic.to_vec();
                    if let Some(client) = status_client {
                        core.client_borrow()
                            .with_clients(|clients| {
                                expected.extend_from_slice(
                                    clients
                                        .client(client)
                                        .unwrap()
                                        .name(),
                                );
                            });
                        expected.push(b' ');
                        diagnostic[0].make_ascii_uppercase();
                        ui.with_client_view(client, |client| {
                            assert_eq!(client.message_string(), Some(diagnostic.as_bstr()), "{words:?}");
                        })
                        .unwrap();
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
                let environment = globals.global_environment();
                assert!(
                    environment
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
        use soma_config::key_bindings::key_table_ref::KeyTableRef;

        use super::*;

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
                    KeyTableRef::lookup(
                        core.client_borrow()
                            .bindings(),
                        b"empty",
                        true,
                    )
                    .unwrap()
                    .release();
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
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::model_key::PaneKey;
        use soma_mux::session::sessions::Sessions;
        use soma_server::session_links;
        use soma_ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;

        use super::*;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::{clients as test_fixtures, connect_client};

        /// A real pane linked to a named session, so queue target resolution exercises the handler.
        fn target_pane(core: &CommandFixture) -> PaneKey {
            let (window, pane, _) = root::split_window(core, 80, 24);
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                });
            let session = test_fixtures::session(core, b"keys");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            session_links::set_current(core.server_borrow(), session, Some(link));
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
                    assert!(soma_interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                        pane,
                        None,
                        &WINDOW_CLOCK_MODE,
                        None,
                        None,
                        None
                    ));
                    None
                },
            );
        }

        /// Given a read-only target client, when sending ordinary keys, then the command reports refusal and fails.
        #[test]
        fn read_only_client_refused() {
            use std::os::unix::net;
            assert_refusals(
                &[(&[b"send-keys", b"-t", b"keys:0.0", b"-c", b"", b"x"], Some(b"client is read-only"))],
                |core, driver| {
                    target_pane(core);
                    let (socket, _peer) = net::UnixStream::pair().unwrap();
                    let client = connect_client(core, driver, socket.into());
                    let view = ClientView::new(core.client_borrow(), client);
                    set_client_session(
                        core.server_borrow(),
                        client,
                        Sessions::new(core.mux_borrow()).find(b"keys"),
                    );
                    view.update(|client| {
                        client.apply_flags(ClientFlags::READ_ONLY, ClientFlags::empty());
                    });
                    Some(client)
                },
            );
        }
    }
}
