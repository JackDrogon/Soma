use std::rc::Rc;

use bstr::BString;
use soma_client::client_flags::ClientFlags;
use soma_client::client_targets::ClientTargets;
use soma_command::pending::pane_input::PaneInputRequest;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::executor::{CmdAsync, CommandFailure, CommandResult};
use soma_command::queue::queues::CommandQueues;
use soma_error::error::{CommandError, Error, NumberArgument, Result};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_json::parser;
use soma_language::command::Command;
use soma_server::client_print;
use soma_turn::completion::Completion;
use soma_ui::status::status_line::status_message_set;

pub(crate) const DISPLAY_MESSAGE_TEMPLATE: &str =
    "[#{session_name}] #{window_index}:#{window_name}, current pane #{pane_index} - (%H:%M %d-%b-%y)";

/// Builds display-message's command-owned input wait.
pub(crate) const DISPLAY_MESSAGE: CmdAsync = |cx| Box::pin(display_message(cx));

/// Keeps input callbacks at event time; only the command's continuation awaits their completion.
async fn display_message(cx: CmdCx) -> CommandResult {
    let wait = cx
        .step(|ctx| cmd_display_message_exec(ctx.command(), ctx))
        .await
        .map_err(CommandFailure::Reported)?;

    if let Some(receiver) = wait {
        let _ = cx
            .wait(receiver)
            .await;
    }

    Ok(())
}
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
fn cmd_display_message_exec(cmd: &Command, ctx: &CmdCtx<'_, '_>) -> Result<Option<Completion<()>>> {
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
        return Ok(None);
    }
    // Step 3: keep the format tree alive through expansion, JSON validation and final output.
    let msg = expand_display_message(cmd, ctx, tree, template)?;
    output_display_message(cmd, ctx, &msg, delay, ignore_keys, no_freeze);
    Ok(None)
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
fn start_message_input(ctx: &CmdCtx<'_, '_>) -> Result<Option<Completion<()>>> {
    let Some(pane) = ctx
        .target()
        .pane_key()
    else {
        return Ok(None);
    };
    match PaneInputRequest::start(ctx.command_borrow(), pane, ctx.item_id()) {
        Err(cause) => {
            ctx.report(&cause);
            Err(cause)
        }
        Ok(wait) => Ok(wait),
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
    tree: &mut FormatTree<'_>,
    template: &[u8],
) -> Result<BString> {
    let arguments = command.args();
    let mut msg = if arguments.flag_count(b'l') != 0 {
        BString::from(template)
    } else {
        tree.expand_time(template)
    };
    if arguments.flag_count(b'j') != 0 {
        let node = match parser::parse(&msg) {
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
        client_print::print_client(command_pack.server(), target_client, false, &output);
    } else if target_client.is_some() {
        status_message_set(command_pack.ui(), target_client, delay, false, ignore_keys, no_freeze, |message| {
            message.bytes(msg)
        });
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_command::parser;
    use soma_server::session_links;

    use crate::test_fixtures::root::clients;
    use crate::test_fixtures::{CommandFixture, root};
    use crate::{table, test_fixtures};

    mod input_wait {
        use std::io::ErrorKind;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use soma_client::file::client_file_registry::FileScope;
        use soma_client::file::client_files::ClientFiles;
        use soma_command::pending::file_operation;
        use soma_mux::window::flags::PaneFlags;
        use soma_mux::window::panes::Panes;
        use soma_server::session_links;
        use soma_test_harness::local_runtime;

        use crate::test_fixtures::buffer_files::BufferFileScene;
        use crate::test_fixtures::root::{self, clients};

        /// Exercises both completion payloads and cancellation caused by losing the input target.
        #[derive(Clone, Copy)]
        enum InputEnd {
            Complete,
            Error,
            VanishedPane,
        }

        /// Runs the real handler and file operation; terminal delivery must wake, never run, the command.
        fn assert_input_wait(end: InputEnd) {
            local_runtime::run_local(|| async move {
                let mut scene = BufferFileScene::new();
                let core = Rc::clone(&scene.core);
                let (window, pane, _) = root::split_window(&core, 80, 24);
                let session = clients::session(&core, b"message-input");
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                core.mux_borrow()
                    .with_registry_mut(|models| {
                        models
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                        models
                            .pane_mut(pane)
                            .unwrap()
                            .insert_flags(PaneFlags::EMPTY);
                    });
                let (socket, _peer) = UnixStream::pair().unwrap();
                scene.client = root::connect_client(&core, &mut scene.driver, socket.into());
                let item = scene.enqueue(b"display-message -I -t message-input:0; set-buffer -b after resumed");

                assert_eq!(scene.drain(), 1);
                assert_eq!(scene.drain(), 0);
                assert!(
                    !core
                        .client_borrow()
                        .queue()
                        .with_item(item, |item| item.has_open_block())
                );
                let buffers = core
                    .server_borrow()
                    .buffer_use_case()
                    .buffers();
                assert!(
                    buffers
                        .get(b"after")
                        .is_none()
                );
                let file = scene.file(FileScope::Client(scene.client));

                let result = match end {
                    InputEnd::Complete => Ok(()),
                    InputEnd::Error => Err(ErrorKind::Interrupted.into()),
                    InputEnd::VanishedPane => {
                        Panes::new(core.mux_borrow()).detach_destroyed_pane(pane);
                        Ok(())
                    }
                };
                assert!(ClientFiles::new(core.client_borrow()).fire_done(file, result));
                assert!(file_operation::deliver_completion(core.command_borrow(), file));

                assert!(
                    buffers
                        .get(b"after")
                        .is_none()
                );
                assert_eq!(scene.drain(), 2, "input termination must release the command even after pane loss");
                assert!(
                    buffers
                        .get(b"after")
                        .is_some()
                );
                scene.apply_releases();
                scene
                    .driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn following_command_waits_for_input_completion() {
            assert_input_wait(InputEnd::Complete);
        }

        #[test]
        fn input_error_releases_the_waiting_command() {
            assert_input_wait(InputEnd::Error);
        }

        #[test]
        fn vanished_pane_still_releases_the_waiting_command() {
            assert_input_wait(InputEnd::VanishedPane);
        }
    }

    /// Diagnostic output and display commands must use the production handlers.
    fn real_core() -> Rc<CommandFixture> {
        Rc::new(CommandFixture::with_executor(&table::EXECUTOR))
    }
    /// C format_log1 prints verbose diagnostics before format_expand1 looks up the live pane mode.
    #[test]
    fn verbose_diagnostics_precede_the_same_expansions_mode_lookup() {
        use soma_command::parser;
        use soma_command::queue::queues::{CommandQueues, cmdq_next};
        use soma_format::format_tree::{FormatFlags, FormatTree};
        use soma_format::jobs::cache_identity::FormatTag;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_server::session_links;
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::root::clients::{register_test_client_with_session, session};
        use crate::test_fixtures::{IoFixture, root};

        run_role(|| async {
            let owner = real_core();
            let core = owner.shared_state();
            test_fixtures::initialize_options(core.mux_borrow());
            let (window, pane, _) = root::split_window(&core, 80, 24);
            let session = session(&core, b"format-output");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
            let client = register_test_client_with_session(&core, b"format-output", session);
            let list = parser::entry::parse(core.command_borrow(), b"set-buffer payload", None).unwrap();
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
                tree.set_diagnostics(Rc::new(|item, depth, bytes| {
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
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_command::target::find_state::FindState;
        use soma_language::target::FindFlags;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_test_harness::local_runtime::run_local as run_role;
        use soma_ui::mode::copy::copy_mode_state::CopyModeState;
        use soma_ui::mode::modes::Modes;

        use crate::test_fixtures::IoFixture;
        use crate::test_fixtures::root::clients::{register_test_client_with_session, session};

        run_role(|| async {
            let owner = real_core();
            let core = owner.shared_state();
            test_fixtures::initialize_options(core.mux_borrow());
            let (window, pane, _) = root::split_window(&core, 160, 40);
            let session = session(&core, b"format-output");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            let mut target = FindState::default();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    target.fill_from_winlink(registry, link, FindFlags::empty());
                });
            let client = register_test_client_with_session(&core, b"format-output", session);
            clients::install_status_deadline_orders(&core, client);
            let command = if verbose {
                b"display-message -v -p '#{E:pane_mode}:#{session_name}'".as_slice()
            } else {
                b"display-message '#{E:pane_mode}:#{session_name}'"
            };
            let list = parser::entry::parse(core.command_borrow(), command, None).unwrap();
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
        /// Runs real display commands against an attached client with a distinctive session display-time.
        fn assert_message(command: &[u8], timer: Option<u64>, ignore_keys: bool, no_freeze: bool, seed: bool) {
            use std::os::unix::net;
            use std::rc::Rc;
            use std::time::Duration;

            use soma_client::client_flags::ClientFlags;
            use soma_client::client_timer::ClientTimer;
            use soma_command::queue::queues::cmdq_next;
            use soma_command::target::find_state::FindState;
            use soma_config::options::schema::OptionScope;
            use soma_config::options::table::OPTIONS_TABLE;
            use soma_language::arg_string::ArgString;
            use soma_language::arg_value::ArgValue;
            use soma_language::catalogue::registration;
            use soma_language::cmd_list::CmdList;
            use soma_language::target::FindFlags;
            use soma_queue::queue_item_batch::cmdq_get_command;
            use soma_queue::queue_state::{QueueState, QueueStateFlags};
            use soma_server::client_session::set_client_session;
            use soma_server::{layout_fix, pane_create, session_links, window_lifecycle};
            use soma_test_harness::local_runtime::run_local as run_role;
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::test_fixtures::root::{clients as test_fixtures, connect_client};
            use crate::test_fixtures::{self as command_test_support, IoFixture, live_snapshot};

            run_role(|| async {
                // Given
                let owner = command_test_support::production_core();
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
                let session = test_fixtures::session(core, b"display");
                let window = window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane))
                });
                layout_fix::init(core.server_borrow(), window, pane);
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                mux.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_current_key(Some(link));
                    session
                        .options_mut()
                        .set_number(b"display-time", 137);
                });
                let (socket, _peer) = net::UnixStream::pair().unwrap();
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
                    let mut list = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        mux.widths(),
                    );
                    registration::append_parsed(&mut list, &mut values, None, 0, Default::default())
                        .unwrap_or_else(|error| panic!("display fixture: {error:?}"));
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(live_snapshot(&target, registry), None, QueueStateFlags::NO_HOOKS)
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
                let now = core
                    .client_borrow()
                    .timers()
                    .now();
                execute(command, &mut driver);

                // Then
                core.ui_borrow()
                    .with_client_and_view_mut(client, |client, view| {
                        assert_eq!(
                            view.message_string(),
                            Some(bstr::BStr::new(b"#[fg=red]raw\xff")),
                            "command {command:?}"
                        );
                        assert_eq!(view.message_ignore_keys(), ignore_keys, "command {command:?}");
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
                let timers = core
                    .client_borrow()
                    .timers();
                assert_eq!(timers.is_armed(client, ClientTimer::Message), timer.is_some());
                if let Some(milliseconds) = timer {
                    let records = timers.records();
                    let cutoff = records
                        .borrow()
                        .revision_cutoff();
                    assert_eq!(
                        records
                            .borrow_mut()
                            .pop_due(now + Duration::from_millis(milliseconds - 1), cutoff),
                        None
                    );
                    let due = records
                        .borrow_mut()
                        .pop_due(now + Duration::from_millis(milliseconds), cutoff)
                        .unwrap();
                    assert_eq!(due.owner, client);
                    assert_eq!(due.kind, ClientTimer::Message);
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
