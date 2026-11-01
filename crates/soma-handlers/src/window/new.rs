//! New-window creation and select-existing policy from tmux `cmd-new-window.c`.

use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::FindState;
use soma_format::format_tree::FormatTree;
use soma_interaction::spawn::spawn_context::{SpawnContext, spawn_window};
use soma_kernel::error::{CommandError, Error, MuxError, Result};
use soma_kernel::model_key::WinLinkKey;
use soma_kernel::name::check_name;
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::FindFlags;
use soma_language::arg_value::ArgValue;
use soma_language::command::Command;
use soma_mux::session::sessions::WindowSelection;
use soma_mux::spawn::flags::SpawnFlags;
use soma_platform::text_diagnostics::clean_name;
use soma_server::server_actions::ServerActions;
use soma_server::session_links;
use soma_server::window_resizes::WindowResizes;
/// Default `-P` output identifying the new window's active pane.
pub(crate) const NEW_WINDOW_TEMPLATE: &str = "#{session_name}:#{window_index}.#{pane_index}";

pub(crate) const CMD_NEW_WINDOW_EXEC: CmdExec = cmd_new_window_exec;

/// Port of `cmd_new_window_exec()`: validates empty-pane arguments and the name before `-S` lookup.
/// Requires the queue-resolved target session. Creation preserves shuffle, spawn notifications,
/// current-target/redraw, optional print and `after-new-window` hook order. Existing-window success
/// skips creation, printing and that hook; validation, ambiguous-name and spawn failures report once.
/// # Panics
/// Panics if resolved targets, the new link/window, or parsed environment values are absent.
/// # Errors
/// Reports name/empty-command validation, ambiguous selection and spawn failures without inserting a hook.
fn cmd_new_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let client_key = ctx.client_key();
    let mut current = ctx.current_target();
    let target = ctx.target();
    let session_key = target
        .session_key()
        .expect("resolved target has a session");
    let mut winlink_key = target.winlink_key();
    let index = target.index();
    let count = arguments.count();
    let mut window_name = None;
    // Step 1: validate the empty command and name before select-existing can return early.
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    if arguments.flag_count(b'E') != 0 && count != 0 && (count != 1 || !has_empty_command) {
        let error = Error::from(CommandError::ArgumentsEmptyPaneCommand);
        ctx.report(&error);
        return Err(error);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded = FormatTree::expand_single(
            command_pack.formats(),
            ctx.item_id(),
            name_format,
            client_key,
            Some(session_key),
            None,
            None,
        );
        if !check_name(&expanded) {
            let error = Error::from(MuxError::WindowNameInvalid {
                name: expanded,
            });
            ctx.report(&error);
            return Err(error);
        }
        window_name = clean_name(mux.widths(), &expanded, false);
    }

    if arguments.flag_count(b'S') != 0
        && select_existing_window(command, ctx, window_name.as_ref(), &mut winlink_key)?
    {
        return Ok(QueueFlow::Normal);
    }

    // Step 2: only creation may shuffle links or prepare owned spawn inputs.
    let mut spawn = new_window_context(command, ctx, window_name, winlink_key, index, has_empty_command);
    let new_winlink = match spawn_window(command_pack, &mut spawn, Some(ctx.item_id()), ctx.target_client_key())
    {
        Ok(key) => key,
        Err(cause) => {
            let error = Error::from(MuxError::WindowCreate {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    // Step 3: publish selection before printing, then insert the hook with the new target.
    let current_link = mux.with_registry(|registry| {
        registry
            .session(session_key)
            .expect("spawn session is live")
            .current_key()
    });
    if arguments.flag_count(b'd') == 0 || current_link == Some(new_winlink) {
        mux.with_registry(|registry| current.fill_from_winlink(registry, new_winlink, FindFlags::empty()));
        ctx.set_current_target(current);
        ServerActions::new(command_pack.server()).redraw_session_group(session_key);
    } else {
        ServerActions::new(command_pack.server()).status_session_group(session_key);
    }
    if arguments.flag_count(b'P') != 0 {
        print_new_window(command, ctx, new_winlink);
    }
    let mut new_target = FindState::default();
    mux.with_registry(|registry| new_target.fill_from_winlink(registry, new_winlink, FindFlags::empty()));
    ctx.insert_hook(Some(&new_target), |name| name.bytes(b"after-new-window"));
    Ok(QueueFlow::Normal)
}

/// Prepares the creation section of `cmd_new_window_exec()` after select-existing has missed.
/// Owns the cleaned name and spawn inputs; shuffling occurs before any process is started.
/// # Panics
/// Panics if the resolved session or parsed environment values are absent.
fn new_window_context(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    window_name: Option<BString>,
    winlink_key: Option<WinLinkKey>,
    index: Option<i32>,
    has_empty_command: bool,
) -> SpawnContext {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let target = ctx.target();
    let session_key = target
        .session_key()
        .expect("resolved target has a session");
    let before = arguments.flag_count(b'b') != 0;
    let index = if arguments.flag_count(b'a') != 0 || before {
        let shuffled = match winlink_key {
            Some(winlink) => mux.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .shuffle_winlinks_up(session_key, winlink, before)
            }),
            None => None,
        };
        shuffled.or(index)
    } else {
        index
    };
    let mut spawn = mux.with_registry(|registry| SpawnContext::new(target.session_in(registry)));
    spawn.set_name(window_name);
    spawn.set_index(index);
    spawn.set_cwd(
        arguments
            .get(b'c')
            .map(BString::from),
    );
    spawn.set_arguments(
        arguments.count(),
        arguments
            .values()
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                if matches!(value, ArgValue::None) {
                    return None;
                }
                arguments
                    .string(index)
                    .map(AsRef::as_ref)
            }),
    );
    spawn.add_environment(
        arguments
            .flag_values(b'e')
            .iter()
            .map(|value| {
                value
                    .string()
                    .expect("environment flag values are strings")
                    .as_ref()
            }),
    );
    if arguments.flag_count(b'E') != 0 || arguments.count() == 1 && has_empty_command {
        spawn.insert_flags(SpawnFlags::EMPTY);
    }
    if arguments.flag_count(b'd') != 0 {
        spawn.insert_flags(SpawnFlags::DETACHED);
    }
    if arguments.flag_count(b'k') != 0 {
        spawn.insert_flags(SpawnFlags::KILL);
    }
    spawn
}

/// Prints the post-spawn `-P` output from `cmd_new_window_exec()` before its hook is inserted.
/// # Panics
/// Panics if the newly created link, window or resolved session is no longer live.
fn print_new_window(command: &Command, ctx: &CmdCtx<'_, '_>, new_winlink: WinLinkKey) {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let session_key = ctx
        .target()
        .session_key()
        .expect("resolved target has a session");
    let template = arguments
        .get(b'F')
        .map_or(NEW_WINDOW_TEMPLATE.as_bytes(), AsRef::as_ref);
    let active_pane = command_pack
        .mux()
        .with_registry(|registry| {
            let winlink = registry
                .winlink(new_winlink)
                .expect("new window link is live");
            let window_key = winlink
                .window_key()
                .expect("new window key");
            let window = registry
                .window(window_key)
                .expect("new window is live");
            window.active_key()
        });
    let expanded = FormatTree::expand_single(
        command_pack.formats(),
        ctx.item_id(),
        template,
        ctx.target_client_key(),
        Some(session_key),
        Some(new_winlink),
        active_pane,
    );
    ctx.print_data(&expanded);
}

/// Implements the select-existing branch of `cmd_new_window_exec()` for a validated, cleaned name.
/// An explicit index wins even on a miss; otherwise the name is expanded again, and the second match
/// reports an ambiguous-name error using the cleaned, not re-expanded, bytes. A name search clears
/// the create path's shuffle anchor even on a miss. Returns false to create, or true when handled;
/// `-d` leaves selection untouched, otherwise selection/redraw precede latest-client and resize effects.
/// # Panics
/// Panics if the resolved session or its registered links/windows are absent.
/// # Errors
/// Reports a second window-name match before changing selection or clearing the shuffle anchor.
fn select_existing_window(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    window_name: Option<&BString>,
    shuffle_anchor: &mut Option<WinLinkKey>,
) -> Result<bool> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client_key = ctx.client_key();
    let target = ctx.target();
    let session_key = target
        .session_key()
        .expect("resolved target has a session");
    let mut existing_winlink = None;
    // Step 1: an explicit index takes precedence over a name, even when it does not exist.
    if let Some(index) = target.index() {
        existing_winlink = command_pack
            .mux()
            .with_registry(|registry| {
                registry
                    .session(session_key)
                    .expect("target session is registered")
                    .winlink_at_index(index)
            });
    } else if let Some(window_name) = window_name {
        let matching_link = existing_window_by_name(ctx, window_name);
        existing_winlink = match matching_link {
            Ok(key) => key,
            Err(error) => {
                ctx.report(&error);
                return Err(error);
            }
        };
        *shuffle_anchor = None;
    }
    let Some(winlink) = existing_winlink else {
        return Ok(false);
    };
    // Step 2: detached matches stop here; attached matches select before latest-client bookkeeping.
    if arguments.flag_count(b'd') != 0 {
        return Ok(true);
    }
    if session_links::set_current(command_pack.server(), session_key, Some(winlink)) == WindowSelection::Changed
    {
        ServerActions::new(command_pack.server()).redraw_session(session_key);
    }
    if let Some(client) = client_key {
        command_pack
            .clients()
            .with_registry_and_clients_mut(|models, clients| {
                if clients
                    .client_session(models, client)
                    .is_none()
                {
                    return;
                }
                let session = models
                    .session(session_key)
                    .expect("target session is live");
                let current = session
                    .current_key()
                    .expect("target session has a current window");
                let winlink = models
                    .winlink(current)
                    .expect("current winlink is live");
                let window = winlink
                    .window_key()
                    .expect("current winlink has a window");
                models
                    .window_mut(window)
                    .expect("current window is live")
                    .set_latest_client(Some(client));
            });
    }
    WindowResizes::new(command_pack.server()).recalculate_all(false);
    Ok(true)
}

/// Searches the name branch of `cmd_new_window_exec()` after the first validation expansion.
/// Expands again for matching, but retains the cleaned input bytes in an ambiguity diagnostic.
/// # Panics
/// Panics if the target session or one of its registered links/windows is absent.
/// # Errors
/// Returns ambiguity on the second match without reporting; the caller owns command reporting.
fn existing_window_by_name(ctx: &CmdCtx<'_, '_>, window_name: &BString) -> Result<Option<WinLinkKey>> {
    let command = ctx.command_borrow();
    let session_key = ctx
        .target()
        .session_key()
        .expect("resolved target has a session");
    let expanded = FormatTree::expand_single(
        command.formats(),
        ctx.item_id(),
        window_name,
        ctx.client_key(),
        Some(session_key),
        None,
        None,
    );
    command
        .mux()
        .with_registry(|registry| {
            let session = registry
                .session(session_key)
                .expect("target session is registered");
            let mut matching_link = None;
            for key in session.winlink_keys() {
                let winlink = registry
                    .winlink(key)
                    .expect("target winlink is registered");
                let window_key = winlink
                    .window_key()
                    .expect("winlink has a window");
                let window = registry
                    .window(window_key)
                    .expect("linked window is registered");
                if window.name() != expanded.as_slice() {
                    continue;
                }
                if matching_link.is_some() {
                    return Err(Error::from(MuxError::WindowNameAmbiguous {
                        name: BString::from(window_name.as_slice()),
                    }));
                }
                matching_link = Some(key);
            }
            Ok(matching_link)
        })
}

#[cfg(test)]
mod tests {
    mod error_exits {
        use std::os::unix::net;
        use std::rc::Rc;

        use soma_command::queue::queues::cmdq_next;
        use soma_command::target::find_state::FindState;
        use soma_kernel::geometry::Size;
        use soma_kernel::target::FindFlags;
        use soma_language::arg_string::ArgString;
        use soma_language::arg_value::ArgValue;
        use soma_language::catalogue::registration;
        use soma_language::cmd_list::CmdList;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::client_session::set_client_session;
        use soma_server::{layout_fix, pane_create, session_links, window_lifecycle, window_name};
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::root::{clients as test_fixtures, connect_client};
        use crate::test_fixtures::{CommandFixture, IoFixture, finish_loading};
        use crate::{table, test_fixtures as command_test_support};

        /// An attached client and three equally named windows, reached through production operations.
        fn assert_reports(cases: &[(&[&[u8]], &[u8])]) {
            use crate::test_fixtures::live_snapshot;
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let root = owner.shared_state();
                let core = root.as_ref();
                let ui = core.ui_borrow();
                let mux = core.mux_borrow();
                let clients = core.client_borrow();
                command_test_support::initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let session = test_fixtures::session(core, b"errors");
                let mut target = FindState::default();
                for index in 0..3 {
                    let window = window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
                    let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                    layout_fix::init(core.server_borrow(), window, pane);
                    let link = session_links::attach(core.server_borrow(), session, window, index).unwrap();
                    window_name::set_window_name(core.server_borrow(), window, b"duplicate", false);
                    mux.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .set_active(Some(pane));
                    });
                    if index == 0 {
                        mux.with_registry_mut(|registry| {
                            registry
                                .session_mut(session)
                                .unwrap()
                                .set_current_key(Some(link));
                        });
                        mux.with_registry(|registry| {
                            target.fill_from_winlink(registry, link, FindFlags::empty())
                        });
                    }
                }
                let (socket, _peer) = net::UnixStream::pair().unwrap();
                let client = connect_client(core, &mut driver, socket.into());
                set_client_session(core.server_borrow(), client, Some(session));
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 80,
                                height: 24,
                            },
                            Size::default(),
                        );
                });
                for &(argv, expected) in cases {
                    // Given
                    let mut values: Vec<_> = argv
                        .iter()
                        .map(|word| ArgValue::String(ArgString::from(*word)))
                        .collect();
                    let mut list = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        mux.widths(),
                    );
                    registration::append_parsed(&mut list, &mut values, None, 0, Default::default()).unwrap();
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(live_snapshot(&target, registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    let before = ui
                        .message_log()
                        .newest_first()
                        .len();
                    clients
                        .admission()
                        .append(Some(client), cmdq_get_command(Rc::new(list), Some(state)));

                    // When
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        1,
                        "argv {argv:?}"
                    );

                    // Then
                    let messages = ui
                        .message_log()
                        .newest_first();
                    assert_eq!(messages.len(), before + 2, "argv {argv:?}: one command and one report");
                    let mut capitalized = expected.to_vec();
                    capitalized[0].make_ascii_uppercase();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        [b" message: ".as_slice(), &capitalized].concat(),
                        "argv {argv:?}"
                    );
                    ui.with_client_view(client, |client| {
                        assert_eq!(
                            client.message_string(),
                            Some(bstr::BStr::new(&capitalized)),
                            "argv {argv:?}"
                        );
                    })
                    .unwrap();
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        0,
                        "argv {argv:?}: queue drained"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid window operations, when queued, then each reports the exact refusal once.
        #[test]
        fn window_refusals_report_once() {
            assert_reports(&[
                (&[b"new-window", b"-E", b"echo"], b"command cannot be given for empty pane"),
                (&[b"new-window", b"-E", b"-n", b"bad\xff", b"echo"], b"command cannot be given for empty pane"),
                (&[b"new-window", b"-n", b"bad\xff"], b"invalid window name: bad\xff"),
                (
                    &[b"new-window", b"-S", b"-t", b"errors:1", b"-n", b"bad\xff"],
                    b"invalid window name: bad\xff",
                ),
                (&[b"new-window", b"-S", b"-n", b"duplicate"], b"multiple windows named duplicate"),
                (&[b"new-window", b"-Sd", b"-n", b"duplicate"], b"multiple windows named duplicate"),
                (&[b"new-window", b"-S", b"-n", b"##{l:duplicate}"], b"multiple windows named #{l:duplicate}"),
                (&[b"rename-window", b"bad\xff"], b"invalid window name: bad\xff"),
                (&[b"kill-window", b"-f", b"1"], b"-f only valid with -a"),
                (&[b"unlink-window"], b"window only linked to one session"),
                (&[b"next-window", b"-a"], b"no next window"),
                (&[b"previous-window", b"-a"], b"no previous window"),
                (&[b"last-window"], b"no last window"),
                (&[b"select-window", b"-T"], b"no last window"),
                (&[b"list-windows", b"-O", b"invalid"], b"invalid sort order"),
            ]);
        }

        /// Given invalid UI arguments, when queued, then raw argument bytes and report counts are preserved.
        #[test]
        fn ui_refusals_preserve_bytes() {
            assert_reports(&[
                (&[b"choose-tree", b"-O", b"invalid"], b"invalid sort order"),
                (&[b"display-message", b"-F", b"format", b"extra"], b"only one of -F or argument must be given"),
                (&[b"show-prompt-history", b"-T", b"bad\xff"], b"invalid type: bad\xff"),
                (&[b"clear-prompt-history", b"-T", b"bad\xff"], b"invalid type: bad\xff"),
                (&[b"command-prompt", b"-T", b"bad\xff"], b"unknown type: bad\xff"),
                (&[b"confirm-before", b"-c", b"\xff", b"list-windows"], b"invalid confirm key"),
                (&[b"display-menu", b"item"], b"not enough arguments"),
                (
                    &[b"display-menu", b"-b", b"bad\xff", b"item", b"a", b"list-windows"],
                    b"menu-border-lines unknown value: bad\xff",
                ),
                (&[b"display-popup", b"-b", b"bad\xff"], b"pane-border-lines unknown value: bad\xff"),
            ]);
        }

        /// Given malformed shell delay or command names, when queued, then the refusal remains byte-identical.
        #[test]
        fn shell_and_command_refusals() {
            assert_reports(&[
                (&[b"run-shell", b"-d", b"bad\xff"], b"invalid delay time: bad\xff"),
                (&[b"list-commands", b"bad\xff"], b"unknown command: bad\xff"),
                (
                    &[b"list-commands", b"rename-"],
                    b"ambiguous command: rename-, could be: rename-session, rename-window",
                ),
            ]);
        }
    }

    mod selection {
        use std::rc::Rc;

        use soma_client::client_view::ClientView;
        use soma_command::queue::queues::cmdq_next;
        use soma_command::target::find_state::FindState;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::target::FindFlags;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::client_session::set_client_session;
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::root::clients::session;
        use crate::test_fixtures::root::control::{queued_client, replies};
        use crate::test_fixtures::root::split_window;
        use crate::test_fixtures::{IoFixture, initialize_options, test_core};

        /// Given index/name matches and misses, selection returns early while only creation changes queue current.
        #[test]
        fn existing_selection_and_create_fallthrough_keep_precedence() {
            use soma_command::parser;
            use soma_server::{session_links, window_name};

            use crate::test_fixtures::live_snapshot;
            run_role(|| async {
                // Given
                let owner = test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mux = core.mux_borrow();
                initialize_options(core.mux_borrow());
                let mut driver = IoFixture::start(owner).unwrap();
                let session = session(core, b"select");
                let mut target = FindState::default();
                for (index, name) in [b"zero".as_slice(), b"duplicate", b"duplicate", b"select"]
                    .into_iter()
                    .enumerate()
                {
                    let (window, active, _) = split_window(core, 80, 24);
                    mux.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .set_active(Some(active));
                    });
                    let link =
                        session_links::attach(core.server_borrow(), session, window, index as i32).unwrap();
                    window_name::set_window_name(core.server_borrow(), window, name, false);
                    if index == 0 {
                        session_links::set_current(core.server_borrow(), session, Some(link));
                        mux.with_registry(|registry| {
                            target.fill_from_winlink(registry, link, FindFlags::empty())
                        });
                    }
                }
                let client = queued_client(core);
                let client_view = ClientView::new(core.client_borrow(), client);
                set_client_session(core.server_borrow(), client, Some(session));
                client_view.update(|client| client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty()));

                for (command, indexes, selected, queue_current, name_index, name) in [
                    (
                        "new-window -S -t select:1 -n duplicate -E -P -F should-not-print",
                        &[0, 1, 2, 3][..],
                        1,
                        0,
                        1,
                        b"duplicate".as_slice(),
                    ),
                    ("new-window -Sd -t select:2 -n duplicate -E", &[0, 1, 2, 3][..], 1, 0, 2, b"duplicate"),
                    ("new-window -S -t select: -n '##{session_name}' -E", &[0, 1, 2, 3][..], 3, 0, 3, b"select"),
                    ("new-window -Sa -t select: -n missing -Ed", &[0, 1, 2, 3, 4][..], 3, 0, 4, b"missing"),
                    (
                        "new-window -S -t select:9 -n duplicate -Ed",
                        &[0, 1, 2, 3, 4, 9][..],
                        3,
                        0,
                        9,
                        b"duplicate",
                    ),
                    ("new-window -S -t select: -n created -E", &[0, 1, 2, 3, 4, 5, 9][..], 5, 5, 5, b"created"),
                ] {
                    let commands = format!("{command}; display-message -p 'queue-current=#{{window_index}}'");
                    let list = parser::entry::parse(core.command_borrow(), commands.as_bytes(), None).unwrap();
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(live_snapshot(&target, registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    core.client_borrow()
                        .admission()
                        .append(Some(client), cmdq_get_command(list, Some(state)));
                    let before = replies(core, client).len();

                    // When
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        2,
                        "{command}"
                    );

                    // Then
                    let output: Vec<_> = replies(core, client)
                        .into_iter()
                        .skip(before)
                        .filter(|line| !line.starts_with(b"%"))
                        .collect();
                    assert_eq!(output, [format!("queue-current={queue_current}").into_bytes()], "{command}");
                    mux.with_registry(|registry| {
                        let session = registry
                            .session(session)
                            .unwrap();
                        let actual_indexes: Vec<_> = session
                            .winlink_keys()
                            .map(|key| {
                                registry
                                    .winlink(key)
                                    .unwrap()
                                    .index()
                            })
                            .collect();
                        assert_eq!(actual_indexes, indexes, "{command}");
                        let current = registry
                            .winlink(
                                session
                                    .current_key()
                                    .unwrap(),
                            )
                            .unwrap();
                        assert_eq!(current.index(), selected, "{command}");
                        let named_link = registry
                            .winlink(
                                session
                                    .winlink_at_index(name_index)
                                    .unwrap(),
                            )
                            .unwrap();
                        let window = registry
                            .window(
                                named_link
                                    .window_key()
                                    .unwrap(),
                            )
                            .unwrap();
                        assert_eq!(window.name(), name, "{command}");
                    });
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        0,
                        "{command}: drained"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
