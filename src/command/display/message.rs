use std::rc::Rc;

use bstr::BString;

use crate::client::ClientTargets;
use crate::command::pane::PaneInputRequest;
use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::format::FormatTree;
use crate::format::{FormatContext, FormatFlags, FormatTag};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{CommandError, Error, NumberArgument, Result};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::platform::json;
use crate::ui::status::status_message_set;

pub const DISPLAY_MESSAGE_TEMPLATE: &str =
    "[#{session_name}] #{window_index}:#{window_name}, current pane #{pane_index} - (%H:%M %d-%b-%y)";

pub(crate) const CMD_DISPLAY_MESSAGE_EXEC: CmdExec = cmd_display_message_exec;
/// What C's `cmdq_print` printed for a format key with no value: the tree
/// passed NULL to `%s`, which this platform's `printf` renders as `(null)`. An
/// empty value is a value and stays empty.
const NO_VALUE_TEXT: &[u8] = b"(null)";

/// Executes `display-message`, port of `cmd_display_message_exec()` in `cmd-display-message.c`.
/// Uses `-t` pane/`-c` client context for `-F` or positional text, `-l` literal text, `-a` format keys,
/// `-j` JSON, and `-v` diagnostics. `-p` prints; otherwise `-d`/`-N`/`-C` control status display.
/// `-I` may wait for pane input; conflicting formats, invalid delays, JSON, or input failures are reported.
/// # Panics
/// Panics if counted positional text is absent or numeric parsing violates its u32 delay bound.
/// # Errors
/// Reports input startup, format conflicts, delay parsing or JSON failures at their original phase.
fn cmd_display_message_exec(cmd: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = cmd.args();
    let target = ctx.target();
    let target_client = ctx.target_client_key();
    let session = target.session_key();
    let ignore_keys = arguments.flag_count(b'N') != 0;
    let no_freeze = arguments.flag_count(b'C') != 0;
    let count = arguments.count();
    // Step 1: pane input takes precedence over format validation, except when JSON was requested.
    if arguments.flag_count(b'I') != 0 && arguments.flag_count(b'j') == 0 {
        return start_message_input(ctx);
    }
    if arguments.flag_count(b'F') != 0 && count != 0 {
        let error = Error::from(CommandError::ArgumentsFormatConflict);
        ctx.report(&error);
        return Err(error);
    }
    // Step 2: validate delay before resolving format defaults or expanding the message.
    let delay = display_message_delay(cmd, ctx)?;
    let template: &[u8] = if count != 0 {
        arguments
            .string(0)
            .expect("one positional argument is present")
    } else {
        match arguments.get(b'F') {
            Some(template) => template,
            None if arguments.flag_count(b'j') != 0 => b"",
            None => DISPLAY_MESSAGE_TEMPLATE.as_bytes(),
        }
    };
    let command = ctx.command_borrow();
    let target_matches = command
        .clients()
        .with_clients(|clients| {
            target_client
                .and_then(|key| clients.client(key))
                .is_some_and(|client| arguments.flag_count(b'c') != 0 || client.session_key() == session)
        });
    let client = if target_matches {
        target_client
    } else if let Some(session) = session {
        command
            .clients()
            .with_registry_and_clients(|models, clients| ClientTargets::best_client(models, clients, session))
    } else {
        None
    };
    let flags = if arguments.flag_count(b'v') != 0 {
        FormatFlags::VERBOSE
    } else {
        FormatFlags::empty()
    };
    let mut ft = display_message_tree(ctx, flags);
    ft.defaults(client, target.session_key(), target.winlink_key(), target.pane_key());
    let tree = &mut *ft;
    if arguments.flag_count(b'a') != 0 && arguments.flag_count(b'j') == 0 {
        tree.each(|key, value| {
            ctx.print_fmt(|message| {
                message.bytes(key);
                message.bytes(b"=");
                message.bytes(match value {
                    Some(value) => value,
                    None => NO_VALUE_TEXT,
                });
            });
        });
        return Ok(QueueFlow::Normal);
    }
    // Step 3: keep the format tree alive through expansion, JSON validation and final output.
    let msg = expand_display_message(cmd, ctx, tree, template)?;
    output_display_message(cmd, ctx, &msg, delay, ignore_keys, no_freeze);
    Ok(QueueFlow::Normal)
}

/// Creates the tree for `cmd_display_message_exec()` with synchronous `format_log1()` output when verbose.
fn display_message_tree<'a>(ctx: &CmdCtx<'a, '_>, flags: FormatFlags) -> Box<FormatTree<'a>> {
    let command = ctx.command_borrow();
    let mut tree = FormatTree::new_for_keys(
        command.formats(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FormatTag::None,
        flags,
    );
    if flags.contains(FormatFlags::VERBOSE) {
        tree.set_diagnostics(Rc::new(move |item, depth, bytes| {
            CommandQueues::new(command)
                .item(item)
                .print_fmt(|message| {
                    message.bytes(b"#");
                    // C reads depth as signed precision and clamps indentation to the supplied bytes.
                    message.bytes_precision(b"          ", depth as i32);
                    message.bytes(bytes);
                });
        }));
    }
    tree
}

/// Starts the `-I` pane-input branch of `cmd_display_message_exec()` before normal message validation.
/// A missing target or inactive input request completes normally; an active request keeps the queue waiting.
/// # Errors
/// Reports and returns pane-input startup failures.
fn start_message_input(ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let Some(pane) = ctx
        .target()
        .pane_key()
    else {
        return Ok(QueueFlow::Normal);
    };
    match PaneInputRequest::start(ctx.command_borrow(), pane, ctx.item_id()) {
        Err(cause) => {
            ctx.report(&cause);
            Err(cause)
        }
        Ok(false) => Ok(QueueFlow::Normal),
        Ok(true) => Ok(QueueFlow::Wait),
    }
}

/// Parses the `-d` section of `cmd_display_message_exec()` with C's unsigned-to-signed conversion.
/// `UINT_MAX` and an omitted delay both select the configured display-time.
/// # Panics
/// Panics if numeric parsing violates its explicit u32 bound.
/// # Errors
/// Reports and returns an invalid delay before format expansion.
fn display_message_delay(command: &Command, ctx: &CmdCtx<'_, '_>) -> Result<Option<i32>> {
    let arguments = command.args();
    let mut delay = None;
    if arguments.flag_count(b'd') != 0 {
        match arguments.number(b'd', 0, i64::from(u32::MAX)) {
            Ok(value) => {
                let value = u32::try_from(value).expect("delay is bounded by UINT_MAX");
                // C converts -d through int: UINT_MAX selects display-time; other wrapped values stay negative.
                delay = (value != u32::MAX).then(|| i32::from_ne_bytes(value.to_ne_bytes()));
            }
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Delay,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        }
    }
    Ok(delay)
}

/// Expands or copies the template and optionally canonicalizes JSON for `cmd_display_message_exec()`.
/// Borrows the caller's live format tree so its lifetime still encloses command output.
/// # Errors
/// Reports and returns JSON parsing failures without outputting the malformed value.
fn expand_display_message(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    tree: &mut FormatTree,
    template: &[u8],
) -> Result<BString> {
    let arguments = command.args();
    let mut msg = if arguments.flag_count(b'l') != 0 {
        BString::from(template)
    } else {
        tree.expand_time(template)
    };
    if arguments.flag_count(b'j') != 0 {
        let node = match json::parse(&msg) {
            Ok(node) => node,
            Err(error) => {
                ctx.report(&error);
                return Err(error);
            }
        };
        msg = node.to_bytes();
    }
    Ok(msg)
}

/// Delivers the final bytes from `cmd_display_message_exec()` without changing its completion status.
/// Clientless execution reports through cmdq_error but is not a command failure; control output stays unframed here.
fn output_display_message(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    msg: &[u8],
    delay: Option<i32>,
    ignore_keys: bool,
    no_freeze: bool,
) {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target_client = ctx.target_client_key();
    if ctx
        .client_key()
        .is_none()
    {
        // Not a failure: without a client tmux sends the message down the error path (cmdq_error).
        CommandQueues::new(command_pack).report_error(None, Some(ctx.command()), |message| message.bytes(msg));
    } else if arguments.flag_count(b'p') != 0 {
        ctx.print_data(msg);
    } else if command_pack
        .clients()
        .with_clients(|clients| {
            target_client
                .and_then(|key| clients.client(key))
                .is_some_and(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::CONTROL)
                })
        })
    {
        let mut output = b"%message ".to_vec();
        output.extend_from_slice(msg);
        crate::server::client_print::print_client(command_pack.server(), target_client, false, &output);
    } else if target_client.is_some() {
        status_message_set(command_pack.ui(), target_client, delay, false, ignore_keys, no_freeze, |message| {
            message.bytes(msg)
        });
    }
}

#[cfg(test)]
mod tests {
    /// C format_log1 prints verbose diagnostics before format_expand1 looks up the live pane mode.
    #[test]
    fn verbose_diagnostics_precede_the_same_expansions_mode_lookup() {
        use crate::command::queue::cmdq_next;
        use crate::command::queue::queues::CommandQueues;
        use crate::command::test_support::root::clients::{register_test_client_with_session, session};
        use crate::command::test_support::test_core;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::format::{FormatFlags, FormatTag, FormatTree};
        use crate::queue::cmdq_get_command;

        run_role(|| async {
            let owner = test_core();
            let core = owner.shared_state();
            crate::config::test_support::install_non_command_defaults(
                core.mux_borrow()
                    .globals(),
            );
            let (window, pane, _) = crate::command::test_support::root::split_window(&core, 80, 24);
            let session = session(&core, b"format-output");
            let link = crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
            let client = register_test_client_with_session(&core, b"format-output", session);
            let list =
                crate::command::parser::parse(core.command_borrow(), b"set-buffer payload", None).unwrap();
            let item = core
                .client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(list, None));
            let mut driver = IoFixture::start(owner).unwrap();

            for (flags, expected) in
                [(FormatFlags::empty(), b"0:".as_slice()), (FormatFlags::VERBOSE, b"1:view-mode")]
            {
                let mut tree =
                    FormatTree::new_no_jobs(core.format_borrow(), Some(client), item, FormatTag::None, flags);
                tree.set_diagnostics(std::rc::Rc::new(|item, depth, bytes| {
                    CommandQueues::new(core.command_borrow())
                        .item(item)
                        .print_fmt(|message| {
                            message.bytes(b"#");
                            message.bytes_precision(b"          ", depth as i32);
                            message.bytes(bytes);
                        });
                }));
                tree.defaults(Some(client), Some(session), Some(link), Some(pane));
                assert_eq!(tree.expand(b"#{pane_in_mode}:#{pane_mode}"), expected);
            }

            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C format_log1 enters view mode before the first lookup, including recursive format_expand1 calls.
    #[test]
    fn verbose_diagnostics_are_ordered_before_the_result_and_live_mode_reads() {
        assert_expansion_output(true);
    }

    /// C's non-verbose status-message path neither prints diagnostics nor enters view mode.
    #[test]
    fn non_verbose_expansion_has_no_diagnostic_output_or_mode_entry() {
        assert_expansion_output(false);
    }

    fn assert_expansion_output(verbose: bool) {
        use crate::command::queue::cmdq_next;
        use crate::command::target::{FindFlags, FindState};
        use crate::command::test_support::root::clients::{register_test_client_with_session, session};
        use crate::command::test_support::test_core;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::queue::{QueueState, QueueStateFlags, cmdq_get_command};
        use crate::ui::mode::Modes;
        use crate::ui::mode::copy::copy_mode_state::CopyModeState;
        use std::rc::Rc;

        run_role(|| async {
            let owner = test_core();
            let core = owner.shared_state();
            crate::config::test_support::install_non_command_defaults(
                core.mux_borrow()
                    .globals(),
            );
            let (window, pane, _) = crate::command::test_support::root::split_window(&core, 160, 40);
            let session = session(&core, b"format-output");
            let link = crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            let mut target = FindState::default();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    target.fill_from_winlink(registry, link, FindFlags::empty());
                });
            let client = register_test_client_with_session(&core, b"format-output", session);
            crate::command::test_support::root::clients::install_status_deadline_orders(&core, client);
            let command = if verbose {
                b"display-message -v -p '#{E:pane_mode}:#{session_name}'".as_slice()
            } else {
                b"display-message '#{E:pane_mode}:#{session_name}'"
            };
            let list = crate::command::parser::parse(core.command_borrow(), command, None).unwrap();
            let state = Rc::new(QueueState::new(Some(target.snapshot()), None, QueueStateFlags::NO_HOOKS));
            core.client_borrow()
                .admission()
                .append(Some(client), cmdq_get_command(list, Some(state)));
            let mut driver = IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);

            let lines = Modes::new(core.ui_borrow()).with_current(pane, |context| {
                let state = context.state::<CopyModeState>();
                let state = state.borrow();
                let backing = state.backing();
                let grid = backing.grid();
                (0..=grid.history_size() + backing.cursor_y())
                    .map(|row| {
                        grid.line_text(row)
                            .unwrap_or_default()
                            .to_vec()
                    })
                    .collect::<Vec<_>>()
            });
            if verbose {
                let expected: &[&[u8]] = &[
                    b"# expanding format: #{E:pane_mode}:#{session_name}",
                    b"# found #{}: E:pane_mode",
                    b"# modifier 0 is E",
                    b"# format 'pane_mode' found: view-mode",
                    b"#  expanding format: view-mode",
                    b"#  result is: view-mode",
                    b"# replaced 'E:pane_mode' with 'view-mode'",
                    b"# found #{}: session_name",
                    b"# format 'session_name' found: format-output",
                    b"# replaced 'session_name' with 'format-output'",
                    b"# result is: view-mode:format-output",
                    b"view-mode:format-output",
                ];
                let expected: Vec<_> = expected
                    .iter()
                    .map(|line| line.to_vec())
                    .collect();
                assert_eq!(lines.as_deref(), Some(expected.as_slice()));
            } else {
                assert!(lines.is_none(), "non-verbose expansion must not enter a mode");
                core.ui_borrow()
                    .with_client_view(client, |client| {
                        assert_eq!(client.message_string(), Some(bstr::BStr::new(b":format-output")));
                    })
                    .unwrap();
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod status_messages {
        use crate::command::queue::cmdq_next;
        use crate::command::target::{FindFlags, FindState};
        use crate::command::test_support::parse_command;
        use crate::command::test_support::root::clients as test_support;
        use crate::command::test_support::root::connect_client;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::config::options::{OPTIONS_TABLE, OptionScope};
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::kernel::client_flags::ClientFlags;
        use crate::language::CmdList;
        use crate::language::{ArgString, ArgValue};
        use crate::queue::cmdq_get_command;
        use crate::queue::{QueueState, QueueStateFlags};
        use crate::server::set_client_session;
        use crate::tty::TtyFlags;
        use crate::ui::test_support as U;
        use std::rc::Rc;
        use std::time::Duration;

        /// Runs real display commands against an attached client with a distinctive session display-time.
        fn assert_message(command: &[u8], timer: Option<u64>, ignore_keys: bool, no_freeze: bool, seed: bool) {
            run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                let clients = core.client_borrow();
                let mut driver = IoFixture::start(owner).unwrap();
                for definition in OPTIONS_TABLE {
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(OptionScope::SERVER)
                    {
                        globals.global_options()
                    } else if definition
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        globals.global_session_options()
                    } else {
                        globals.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(definition, None);
                }
                let session = test_support::session(core, b"display");
                let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane))
                });
                crate::server::layout_fix::init(core.server_borrow(), window, pane);
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                mux.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_current_key(Some(link));
                    session
                        .options_mut()
                        .set_number(b"display-time", 137);
                });
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let client = connect_client(core, &mut driver, socket.into());
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
                });
                set_client_session(core.server_borrow(), client, Some(session));
                let mut target = FindState::default();
                mux.with_registry(|registry| target.fill_from_winlink(registry, link, FindFlags::empty()));
                let execute = |text: &[u8], driver: &mut IoFixture| {
                    let mut values: Vec<_> = text
                        .split(|byte| *byte == b' ')
                        .map(|word| ArgValue::String(ArgString::from(word)))
                        .collect();
                    let command = parse_command(&mut values, None, 0, Default::default())
                        .unwrap_or_else(|error| panic!("display fixture: {error:?}"));
                    let mut list = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        mux.widths(),
                    );
                    list.append(command);
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(target.live_snapshot(registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    clients
                        .admission()
                        .append(Some(client), cmdq_get_command(Rc::new(list), Some(state)));
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        1,
                        "command {text:?}"
                    );
                };
                if seed {
                    execute(b"display-message -l -N -d 4294967294 seed", &mut driver);
                }

                // When
                let before = tokio::time::Instant::now();
                execute(command, &mut driver);
                let after = tokio::time::Instant::now();

                // Then
                core.ui_borrow()
                    .with_client_and_view_mut(client, |client, view| {
                        assert_eq!(
                            view.message_string(),
                            Some(bstr::BStr::new(b"#[fg=red]raw\xff")),
                            "command {command:?}"
                        );
                        assert_eq!(view.message_ignore_keys(), ignore_keys, "command {command:?}");
                        assert!(!U::client_view::message_ignore_styles(view), "display commands parse styles");
                        assert_eq!(
                            client
                                .tty()
                                .flags()
                                .contains(TtyFlags::FREEZE),
                            !no_freeze,
                            "command {command:?}"
                        );
                        assert!(
                            client
                                .tty()
                                .flags()
                                .contains(TtyFlags::NO_CURSOR),
                            "command {command:?}"
                        );
                    })
                    .unwrap();
                assert_eq!(
                    mux.deadlines()
                        .is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientMessage),
                    timer.is_some()
                );
                if let Some(milliseconds) = timer {
                    let cutoff = core.deadline_revision_cutoff();
                    assert_eq!(core.pop_due(before + Duration::from_millis(milliseconds - 1), cutoff), None);
                    let due = core
                        .pop_due(after + Duration::from_millis(milliseconds), cutoff)
                        .unwrap();
                    assert_eq!(due.owner, DeadlineOwner::Client(client));
                    assert_eq!(due.kind, DeadlineKind::ClientMessage);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given no -d, when displaying a message, then its deadline uses the session's display-time.
        #[test]
        fn omitted_delay_uses_display_time() {
            assert_message(b"display-message -l #[fg=red]raw\xff", Some(137), false, false, false);
        }

        /// Given -d UINT_MAX, when converted through C int semantics, then it also uses display-time.
        #[test]
        fn unsigned_maximum_uses_display_time() {
            assert_message(
                b"display-message -l -N -d 4294967295 #[fg=red]raw\xff",
                Some(137),
                true,
                false,
                false,
            );
        }

        /// Given another wrapped delay, when displayed, then keys are ignored without a deadline.
        #[test]
        fn wrapped_negative_delay_updates_keys_without_a_timer() {
            assert_message(b"display-message -l -N -d 2147483648 #[fg=red]raw\xff", None, true, false, false);
        }

        /// Given enabled keys, when -N is supplied with zero delay, then the existing policy stays enabled.
        #[test]
        fn zero_delay_does_not_enable_ignore_keys() {
            assert_message(b"display-message -l -N -d 0 #[fg=red]raw\xff", None, false, false, false);
        }

        /// Given ignored keys, when zero delay replaces the message, then the previous policy stays ignored.
        #[test]
        fn zero_delay_preserves_ignored_keys() {
            assert_message(b"display-message -l -d 0 #[fg=red]raw\xff", None, true, false, true);
        }

        /// Given -N and -C, when a timed message is displayed, then keys are ignored but the tty is not frozen.
        #[test]
        fn ignore_keys_and_no_freeze_are_independent_flags() {
            assert_message(b"display-message -l -N -C -d 23 #[fg=red]raw\xff", Some(23), true, true, false);
        }
    }
}
