//! display-panes input: selection-command preparation, key/mouse targets and the display timer,
//! ported from tmux `window-panes.c`. Presentation state and drawing stay in `ui::mode::panes`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use bstr::BString;
use soma_command::args::prepared_command_state::{args_make_commands_prepare, commands, release_prepared};
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::queues::CommandQueues;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_kernel::error::{CommandError, Error, NumberArgument, Result};
use soma_kernel::geometry::Size;
use soma_kernel::key::key::Key;
use soma_kernel::model_key::ClientKey;
use soma_kernel::pane_id::PaneId;
use soma_language::cmd_list::CmdList;
use soma_mux::window::flags::WindowFlags;
use soma_queue::prepared_command::PreparedCommand;
use soma_queue::queue_item_batch::{cmdq_get_command, cmdq_get_error};
use soma_runtime::deadlines::DeadlineDispatchOrder;
use soma_server::pane_mode::reset_pane;
use soma_server::server_actions::ServerActions;
use soma_server::window_zoom;
use soma_ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use soma_ui::mode::id::ModeId;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::mode::modes::Modes;
use soma_ui::mode::panes::display_panes_mode_state::DisplayPanesModeState;
use tokio::time::Instant;

use super::list::zoom::zoom_pane;

/// The command used when `display-panes` is given no template; `%%%` becomes the chosen pane.
const DEFAULT_SELECTION_COMMAND: &[u8] = b"select-pane -t \"%%%\"";

/// Resets only the matching live display-panes entry when its display timer expires.
/// Port of `window_panes_timer_callback()`; mismatched owner/kind deadlines do nothing.
/// Reset may run teardown and reenter registry services.
pub fn window_panes_handle_deadline(command: CommandBorrow<'_>, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() || due.kind != DeadlineKind::DisplayPanes {
        return;
    }
    Modes::new(command.ui()).with_mode(id, |context| reset_pane(command.server(), context.pane_key()));
}

/// Installs display-panes state, prepares the selection command, optionally zooms and arms its timer, then draws.
/// Port of `window_panes_init()`; requires resolved live mode pane/window and command arguments.
/// Missing queue provenance or an invalid delay rejects initialization; delay errors are reported
/// to the queue item. Captures the base preview before zooming and installs state before redraw callbacks.
pub(crate) fn window_panes_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    init: ModeInitArgs<'_>,
) -> bool {
    // Step 1: resolve mode geometry and command provenance before allocating screens or prepared commands.
    let window_key = context.window_key();
    let (mode_pane, width, height, was_zoomed) = DisplayPanesModeState::initial_geometry(context, window_key);
    let Some(item) = init.item else {
        return false;
    };
    let (_, deadline_owner) = context.deadline_owner();
    let queues = CommandQueues::new(command);
    let queue_item = queues.item(item);
    // The invocation's list share is held until this initializer returns, past preparation and drawing.
    let Some((list, index)) = queue_item.command() else {
        return false;
    };
    let source = queue_item.source();
    let source = source.snapshot();
    let target = queue_item.target();
    let target = target.snapshot();
    let arguments = init
        .arguments
        .expect("display-panes mode requires command arguments");
    let delay = if arguments.flag_count(b'd') == 0 {
        command
            .formats()
            .options(context.window_owner())
            .number(b"display-panes-time") as u32
    } else {
        match arguments.number(b'd', 0, i64::from(u32::MAX)) {
            Ok(value) => value as u32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Delay,
                    refusal,
                });
                queue_item.report(&error);
                return false;
            }
        }
    };

    // Step 2: allocate the screen before command preparation, then record the parsed options.
    let deadline_order = command
        .mux()
        .deadlines()
        .new_deadline_order();
    let mut data = DisplayPanesModeState::with_screen(
        command.ui(),
        mode_pane,
        target.session,
        Size {
            width,
            height,
        },
    );
    data.set_selection(Some(args_make_commands_prepare(
        command,
        &list.commands()[index],
        item,
        0,
        Some(DEFAULT_SELECTION_COMMAND),
        false,
        false,
    )));
    let origin = if arguments.flag_count(b's') != 0 {
        &source
    } else {
        &target
    };
    let zoomed = if arguments.flag_count(b'Z') != 0 {
        None
    } else {
        Some(was_zoomed)
    };
    data.configure(origin, delay, arguments.flag_count(b'N') != 0, zoomed);
    context.install_state(data, false);

    // Step 3: capture before zooming, arm the timer, then draw with the installed state visible to callbacks.
    window_panes_activate(command, context, zoomed, delay, deadline_owner, deadline_order);
    true
}

/// Completes `window_panes_init()` after state installation, preserving capture/zoom/timer/draw order.
/// The caller retains the original command invocation until this phase and its callbacks finish.
fn window_panes_activate(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    zoomed: Option<bool>,
    delay: u32,
    deadline_owner: DeadlineOwner,
    deadline_order: DeadlineDispatchOrder,
) {
    if zoomed == Some(false) {
        DisplayPanesModeState::set_preview(context);
        zoom_pane(command, context.pane_key(), context.window_key());
    }
    if delay != 0 {
        command
            .mux()
            .deadlines()
            .arm(
                deadline_owner,
                DeadlineKind::DisplayPanes,
                deadline_order,
                Instant::now() + Duration::from_millis(u64::from(delay)),
            );
    }
    DisplayPanesModeState::draw_screen(context);
}

/// Expands the prepared selection command with the public pane target and appends commands or its error.
/// Port of `window_panes_run_command()`; the owner is restored before anything is appended to the queue.
fn window_panes_run_command(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    client: Option<ClientKey>,
    target: PaneId,
) {
    let words = [BString::from(format!("%{}", target.get()))];
    let result = instantiate_selection(command, context, &words);
    let admission = command
        .clients()
        .admission();
    match result {
        Ok(list) => admission.append(client, cmdq_get_command(list, None)),
        Err(error) => admission.append(client, cmdq_get_error(error)),
    };
}

/// Keeps the exact mode state alive and unborrowed while its selection parser may reenter teardown.
fn instantiate_selection(
    command: CommandBorrow<'_>,
    context: &ModeCtx<'_>,
    words: &[BString],
) -> Result<Rc<CmdList>> {
    // Step 1: temporarily move the owner out; a nested teardown records that the mode was freed.
    let state = context.state::<DisplayPanesModeState>();
    let mut prepared = state
        .borrow_mut()
        .take_selection()
        .expect("display-panes selection is prepared");
    // Step 2: expand with no mode-state borrow, then settle the owner before the caller submits work.
    let result = commands(command, &mut prepared, words);
    restore_selection(command, &state, prepared);
    result
}

/// Restores an expanded selection, or releases it outside the state borrow after reentrant teardown.
fn restore_selection(
    command: CommandBorrow<'_>,
    state: &RefCell<DisplayPanesModeState>,
    prepared: Box<PreparedCommand>,
) {
    let mut data = state.borrow_mut();
    if !data.freed() {
        data.set_selection(Some(prepared));
        return;
    }
    drop(data);
    release_prepared(command, prepared);
}

/// Cancels on Escape/q or resolves an allowed key/mouse hit, unzooms, queues selection and resets the mode.
/// Port of `window_panes_key()` and `window_panes_get_target()`; ignored keys and unsupported mouse
/// events leave the mode open, while an unresolved ordinary key closes it unless keys are ignored.
pub(crate) fn window_panes_mode_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeKeyArgs<'_>,
) {
    // Step 1: Escape and q close without a selection.
    let key = arguments.key;
    if key == Key::from_char('\u{1b}') || key == Key::from_char('q') {
        reset_pane(command.server(), context.pane_key());
        return;
    }

    // Step 2: resolve the chosen pane from the mouse hit areas or the source window's pane index.
    let state = context.state::<DisplayPanesModeState>();
    let ignore_keys = state
        .borrow()
        .ignores_keys();
    let target = if ignore_keys {
        None
    } else if key.is_mouse() {
        let position = if key == Key::MOUSEDOWN1_PANE {
            arguments
                .mouse
                .and_then(|mouse| {
                    command
                        .mux()
                        .with_registry(|registry| {
                            let pane = registry.pane(context.pane_key())?;
                            pane.mouse_position(mouse, false)
                        })
                })
        } else {
            None
        };
        if let Some((x, y)) = position {
            state
                .borrow()
                .pane_at(x, y)
        } else {
            None
        }
    } else {
        DisplayPanesModeState::pane_for_key(&state, command.ui(), key)
    };
    let Some(target) = target else {
        if !ignore_keys && !key.is_mouse() {
            reset_pane(command.server(), context.pane_key());
        }
        return;
    };

    // Step 3: leave zoom before queueing the selection, then close the mode.
    let window_key = context.window_key();
    let zoomed = command
        .mux()
        .with_registry(|registry| {
            registry
                .window(window_key)
                .expect("display-panes window")
                .flags()
                .contains(WindowFlags::ZOOMED)
        });
    if zoomed && window_zoom::unzoom(command.server(), window_key, true) {
        ServerActions::new(command.server()).redraw_window(window_key);
    }
    window_panes_run_command(command, context, arguments.client, target);
    reset_pane(command.server(), context.pane_key());
}

#[cfg(test)]
mod tests {
    use std::ptr;
    use std::rc::Rc;

    use soma_command::parser;
    use soma_command::queue::queues::cmdq_next;
    use soma_kernel::model_key::PaneKey;
    use soma_kernel::target::ResolvedTarget;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_server::pane_mode;
    use soma_test_harness::local_runtime::run_local as run_role;
    use soma_ui::mode::descriptor::ModeInitArgs;
    use soma_ui::mode::mode_ctx::ModeCtx;
    use soma_ui::mode::modes::Modes;
    use soma_ui::mode::panes::display_panes_mode_state::{DisplayPanesModeState, WINDOW_PANES_MODE};

    use super::{reset_pane, window_panes_init};
    use crate::test_fixtures;
    use crate::test_fixtures::root::clients::session;
    use crate::test_fixtures::{CommandFixture, IoFixture};

    /// A live session whose single window's active pane hosts the mode.
    fn mode_pane(core: &CommandFixture, name: &[u8]) -> (ResolvedTarget, PaneKey) {
        test_fixtures::initialize_options(core.mux_borrow());
        let session = session(core, name);
        let link = test_fixtures::link_window(core.server_borrow(), session, 0, b"panes");
        let target = core
            .mux_borrow()
            .with_registry(|registry| {
                let window = registry
                    .winlink(link)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let pane = registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap();
                ResolvedTarget {
                    session: Some(session),
                    window: Some(window),
                    pane: Some(pane),
                    ..ResolvedTarget::ZEROED
                }
            });
        (
            target,
            target
                .pane
                .unwrap(),
        )
    }

    /// Initializes through the real entry use case with a queued, not yet executing, invocation.
    fn exercise_init(command: &[u8], accepted: bool) {
        run_role(|| async {
            // Draining the queue at the end runs the invocation, so the table binds the `display-panes` stand-in.
            let owner = Rc::new(CommandFixture::with_executor(&selection_restore::EXECUTOR));
            let core = owner.shared_state();
            let ui = core.ui_borrow();
            let clients = core.client_borrow();
            let (target, pane) = mode_pane(&core, b"panes-invocation");
            let list = parser::entry::parse(core.command_borrow(), command, None).unwrap();
            let original = Rc::downgrade(&list);
            let mut arguments = list.commands()[0]
                .args()
                .copy_with_template(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                    &[],
                );
            let item = clients
                .admission()
                .append(None, cmdq_get_command(list, None));
            let shares = original.strong_count();
            let widths = Rc::clone(
                core.mux_borrow()
                    .widths(),
            );
            let screens = Rc::strong_count(&widths);
            let entered = pane_mode::enter(
                core.server_borrow(),
                pane,
                None,
                &WINDOW_PANES_MODE,
                |context, args| window_panes_init(core.command_borrow(), context, args),
                ModeInitArgs {
                    item: Some(item),
                    target: Some(&target),
                    arguments: Some(&mut arguments),
                },
                false,
            );
            assert_eq!(entered, accepted);
            assert_eq!(original.strong_count(), shares, "the invocation share ends with the initializer");
            assert_eq!(Modes::new(ui).is_current(pane, &WINDOW_PANES_MODE), accepted);
            if accepted {
                Modes::new(ui).with_current(pane, |context| {
                    assert!(stored(context).is_some());
                });
            }
            reset_pane(core.server_borrow(), pane);
            assert!(!Modes::new(ui).is_current(pane, &WINDOW_PANES_MODE));
            assert_eq!(
                Rc::strong_count(&widths),
                screens,
                "rejected or torn-down screen releases its resources"
            );
            let mut driver = IoFixture::start(owner).unwrap();
            cmdq_next(core.command_borrow(), None, &mut driver.io_context());
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn initialization_prepares_one_owner_and_releases_the_invocation_when_it_returns() {
        exercise_init(b"display-panes -Z -d 0", true);
    }

    #[test]
    fn invalid_delay_is_refused_before_preparation() {
        exercise_init(b"display-panes -Z -d invalid", false);
    }

    /// Identity of the stored owner, or `None` while it is expanding.
    fn stored(context: &ModeCtx<'_>) -> Option<*const ()> {
        let state = context.state::<DisplayPanesModeState>();
        let mut data = state.borrow_mut();
        let selection = data.take_selection();
        let identity = selection
            .as_ref()
            .map(|prepared| ptr::from_ref(&**prepared).cast());
        data.set_selection(selection);
        identity
    }

    mod selection_restore {
        use bstr::BString;
        use soma_command::queue::cmd_ctx::CmdCtx;
        use soma_command::queue::executor::{CmdResult, Executor};
        use soma_kernel::model_key::ClientKey;
        use soma_kernel::pane_id::PaneId;
        use soma_kernel::queue_item::QueueFlow;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;

        use super::super::{instantiate_selection, restore_selection, window_panes_run_command};
        use super::*;
        use crate::continuations;
        use crate::mode::entry::ModeEntry;
        use crate::prompt::dispatch;
        use crate::test_fixtures::mock;
        use crate::test_fixtures::root::clients::{
            install_status_deadline_orders, register_test_client_with_session,
        };

        /// `display-panes` stands in with only its mode entry on the target pane, as its handler does.
        fn command(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            if id != CommandId::DisplayPanes {
                return mock::command(id, command, context);
            }
            let command_pack = context.command_borrow();
            let mut arguments = command
                .args()
                .copy_with_template(
                    command_pack
                        .clients()
                        .queue()
                        .list_groups(),
                    command_pack
                        .mux()
                        .widths(),
                    &[],
                );
            let target = context.target();
            ModeEntry::new(command_pack).set_pane(
                target
                    .pane_key()
                    .expect("mode target has a pane"),
                None,
                &WINDOW_PANES_MODE,
                Some(context.item_id()),
                Some(&target.snapshot()),
                Some(&mut arguments),
            );
            Ok(QueueFlow::Normal)
        }
        pub(super) static EXECUTOR: Executor =
            Executor::new(command, continuations::dispatch, mock::file_event, dispatch::deliver);

        /// Enters display-panes through a queued command with a pinned target client, then resets it.
        fn with_prepared_mode(command: &[u8], run: impl FnOnce(&CommandFixture, &mut ModeCtx<'_>, ClientKey)) {
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = owner.shared_state();
                let ui = core.ui_borrow();
                let (target, pane) = mode_pane(&core, b"panes-prepared");
                let client = register_test_client_with_session(
                    &core,
                    b"panes-client",
                    target
                        .session
                        .unwrap(),
                );
                install_status_deadline_orders(&core, client);
                let list = parser::entry::parse(core.command_borrow(), command, None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                let mut driver = IoFixture::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                assert!(Modes::new(ui).is_current(pane, &WINDOW_PANES_MODE));
                let clients = core.client_borrow();
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                Modes::new(ui)
                    .with_current(pane, |context| run(&core, context, client))
                    .unwrap();
                reset_pane(core.server_borrow(), pane);
                assert!(!Modes::new(ui).is_current(pane, &WINDOW_PANES_MODE));
                // Submitted items retain their client; drain them before the fixture root drops.
                cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context());
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        fn pins(context: &ModeCtx<'_>, client: ClientKey) -> usize {
            context
                .ui()
                .clients()
                .with_clients(|clients| {
                    clients
                        .client_pins(client)
                        .unwrap()
                })
        }

        #[test]
        fn failed_instantiation_restores_the_same_owner_before_error_submission() {
            with_prepared_mode(
                b"display-panes -Z -d 0 'no-such-prepared-command %1'",
                |core, context, client| {
                    let identity = stored(context).unwrap();
                    let result = instantiate_selection(core.command_borrow(), context, &[BString::from("%7")]);
                    assert!(result.is_err());
                    assert_eq!(stored(context), Some(identity), "restored before the caller sees the error");
                    assert_eq!(pins(context, client), 2);
                    window_panes_run_command(core.command_borrow(), context, Some(client), PaneId::new(7));
                    assert_eq!(stored(context), Some(identity));
                    assert_eq!(pins(context, client), 3, "error queued for the client after the restore");
                },
            );
        }

        #[test]
        fn successful_instantiation_restores_the_same_owner_before_submission() {
            with_prepared_mode(b"display-panes -Z -d 0", |core, context, client| {
                let identity = stored(context).unwrap();
                let result = instantiate_selection(core.command_borrow(), context, &[BString::from("%7")]);
                assert!(result.is_ok());
                assert_eq!(stored(context), Some(identity), "restored before the caller can submit");
                window_panes_run_command(core.command_borrow(), context, Some(client), PaneId::new(7));
                assert_eq!(stored(context), Some(identity));
                assert_eq!(pins(context, client), 3, "selection queued for the client after the restore");
            });
        }

        /// Reentrant reset during expansion: teardown marks the state freed and restore releases the owner.
        #[test]
        fn release_during_expansion_is_completed_by_the_restore() {
            with_prepared_mode(b"display-panes -Z -d 0", |core, context, client| {
                let state = context.state::<DisplayPanesModeState>();
                let prepared = state
                    .borrow_mut()
                    .take_selection()
                    .unwrap();
                assert_eq!(stored(context), None);
                reset_pane(core.server_borrow(), context.pane_key());
                assert!(
                    state
                        .borrow()
                        .freed()
                );
                assert_eq!(pins(context, client), 2, "the expanding owner keeps its pin");
                restore_selection(core.command_borrow(), &state, prepared);
                assert!(
                    state
                        .borrow_mut()
                        .take_selection()
                        .is_none(),
                    "a released instance is not restored"
                );
                assert_eq!(pins(context, client), 1);
            });
        }
    }
}
