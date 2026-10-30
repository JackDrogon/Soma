use super::list::zoom_pane;
use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::config::options::OptionOwner;
use crate::kernel::error::Message;
use crate::kernel::key::Key;
use crate::kernel::model_key::{ClientKey, WindowKey};
use crate::kernel::mouse::mouse_button;
use crate::kernel::sort::SortOrder;
use crate::kernel::target::ResolvedTarget;
use crate::mux::window::WindowFlags;
use crate::platform::bytes::built_bytes;
use crate::platform::command_words::template_replace;
use crate::server::pane_mode::reset_pane;
use crate::text::c_string_bytes;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::descriptor::{ModeInitArgs, ModeKeyArgs};
use crate::ui::mode::switch::{
    SwitchItemKind, SwitchModeState, WINDOW_SWITCH_DEFAULT_COMMAND, WINDOW_SWITCH_DEFAULT_FORMAT,
    window_switch_build,
};
use crate::ui::prompt::options::PromptOptions;
use crate::ui::prompt::{
    Prompt, PromptContinuation, PromptFlags, PromptInput, PromptKeyResult, PromptKind, PromptResult,
};
use crate::ui::sort::sort_order_from_string;
use crate::ui::status::status_message_plain;
use bstr::BString;
use std::cell::RefCell;

/// Installs the session/window switcher and incremental search prompt, then builds and draws matches.
/// Port of `window_switch_init()`; requires a command target, optionally zooms the pane,
/// and installs state before incremental prompt callbacks can re-enter. Returns true on installation.
pub(crate) fn window_switch_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    init: ModeInitArgs<'_>,
) -> bool {
    // Step 1: snapshot geometry/zoom, then resolve sorting and owned command/format bytes.
    let (width, height, window_key, zoomed) = window_switch_initial_geometry(context);
    let arguments = init
        .arguments
        .as_deref();
    let mut data = SwitchModeState::new(Some(Box::default()));
    if let Some(arguments) = arguments {
        if let Some(order) = arguments.get(b'O') {
            data.set_order(sort_order_from_string(order));
            if data.order() == SortOrder::SORT_END {
                data.set_order(SortOrder::SORT_NAME);
            }
        }
        data.set_reversed(arguments.flag_count(b'r') != 0);
    }
    data.set_type(if arguments.is_some_and(|arguments| arguments.flag_count(b'w') != 0) {
        SwitchItemKind::Window
    } else {
        SwitchItemKind::Session
    });
    data.set_format(match arguments {
        Some(arguments) if arguments.flag_count(b'F') != 0 => BString::from(
            arguments
                .get(b'F')
                .expect("switch format flag has a value"),
        ),
        _ => BString::from(WINDOW_SWITCH_DEFAULT_FORMAT),
    });
    data.set_command(match arguments {
        Some(arguments) if arguments.count() != 0 => BString::from(
            arguments
                .string(0)
                .expect("switch command argument is present"),
        ),
        _ => BString::from(WINDOW_SWITCH_DEFAULT_COMMAND),
    });
    let target = init
        .target
        .expect("switch mode requires a command target");
    // Step 2: create and update the prompt before installation exposes it to incremental callbacks.
    data.set_prompt(Some(window_switch_initial_prompt(context, target)));
    let filter = built_bytes(|value| value.bytes(data.filter()));
    let screen = data.screen_mut();
    screen.init(
        context
            .ui()
            .screen_resources(),
        width,
        height,
        0,
    );
    let should_zoom = if arguments.is_none_or(|arguments| arguments.flag_count(b'Z') == 0) {
        data.set_zoomed(None);
        false
    } else {
        data.set_zoomed(Some(zoomed));
        data.zoomed() == Some(false)
    };
    data.prompt_mut()
        .as_deref_mut()
        .expect("switch prompt")
        .update(
            context
                .input()
                .prompt_borrow(),
            b"(search) ",
            &filter,
        );
    drop(context.install_state(data, false));
    // Step 3: install before optional zoom, building and initial incremental input can reenter.
    window_switch_activate(command, context, should_zoom, window_key);
    true
}

/// Samples `window_switch_init()`'s pane dimensions and original window zoom before allocating mode state.
///
/// # Panics
/// Panics if the mode pane or its window is not registered.
fn window_switch_initial_geometry(context: &ModeCtx<'_>) -> (u32, u32, WindowKey, bool) {
    context
        .ui()
        .mux()
        .with_registry_and_screens(|registry, screens| {
            let pane = registry
                .pane(context.pane_key())
                .expect("switch pane");
            let grid = screens
                .get(context.pane_key())
                .expect("switch pane screens are registered")
                .base()
                .grid();
            let window_key = pane
                .window_key()
                .expect("switch pane window");
            let window = registry
                .window_storage(window_key)
                .expect("switch window");
            let zoomed = window
                .flags()
                .contains(WindowFlags::ZOOMED);
            (grid.width(), grid.height(), window_key, zoomed)
        })
}

/// Builds `window_switch_init()`'s incremental prompt with a callback bound to this exact mode identity.
/// Construction runs before screen initialization; the callback ignores non-edit results as in C.
fn window_switch_initial_prompt(context: &ModeCtx<'_>, target: &ResolvedTarget) -> Box<Prompt> {
    let mode_id = context.id();
    let owner = match target.session {
        Some(session) => OptionOwner::Session(session),
        None => OptionOwner::GlobalSession,
    };
    let options = PromptOptions {
        target: Some(*target),
        prompt: BString::from("(search) "),
        kind: PromptKind::PROMPT_TYPE_SEARCH,
        flags: PromptFlags::INCREMENTAL
            | PromptFlags::NO_FORMAT
            | PromptFlags::IS_MODE
            | PromptFlags::EDIT_ARROWS,
        continuation: Some(PromptContinuation::Switch(mode_id)),
        ..PromptOptions::from_options(
            context
                .input()
                .formats(),
            owner,
        )
    };
    Prompt::new(
        context
            .input()
            .prompt_borrow(),
        options,
    )
}

/// Completes `window_switch_init()` after state installation, preserving zoom/build/incremental/draw order.
fn window_switch_activate(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    should_zoom: bool,
    window_key: WindowKey,
) {
    if should_zoom {
        zoom_pane(command, context.pane_key(), window_key);
    }
    window_switch_build(context);
    let state = context.state::<SwitchModeState>();
    let mut adapter = PromptInput::new(
        context
            .input()
            .prompt_borrow(),
        |edit: &mut dyn FnMut(&mut Prompt)| {
            if let Some(prompt) = state
                .borrow_mut()
                .prompt_mut()
                .as_mut()
            {
                edit(prompt);
            }
        },
    );
    if let Some(fire) = adapter.incremental_start() {
        crate::command::prompt::dispatch::fire(command, None, &mut adapter, fire);
    }
    SwitchModeState::draw(context);
}

/// Resolves the selected row's current target and queues its substituted command.
/// Port of `window_switch_run_command()`; returns 0 for absent/unresolvable selection,
/// otherwise 1 even for an empty command or parse error. Window identity follows its
/// saved index; client-backed parse errors become capitalized status messages.
fn window_switch_run_command(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    client: Option<ClientKey>,
) -> i32 {
    let state = context.state::<SwitchModeState>();
    let (item_kind, session_key, winlink_index, command_template) = {
        let data = state.borrow();
        let Some(&item_index) = data
            .matches()
            .get(data.current() as usize)
        else {
            return 0;
        };
        let item = &data.item_list()[item_index];
        (
            item.r#type(),
            item.session(),
            item.winlink(),
            data.command()
                .clone(),
        )
    };
    let selected = command
        .mux()
        .with_registry(|registry| {
            let key = session_key?;
            if !registry
                .session_records()
                .is_alive(key)
            {
                return None;
            }
            let session = registry.session(key)?;
            // As in choose-tree, replacing a window at this index still selects that index.
            let link = match item_kind {
                SwitchItemKind::Session => session.current_key()?,
                SwitchItemKind::Window => session.winlink_at_index(winlink_index?)?,
            };
            let link = registry.winlink(link)?;
            let window = registry.window_storage(link.window_key()?)?;
            let target = ResolvedTarget {
                session: session.key(),
                winlink: link.key(),
                window: window.key(),
                pane: window
                    .active_key()
                    .and_then(|key| registry.pane(key))
                    .and_then(|pane| pane.key()),
                index: None,
            };
            Some((target, BString::from(session.name()), link.index()))
        });
    let Some((state_target, name, index)) = selected else {
        return 0;
    };
    let target = built_bytes(|value| {
        value.bytes(b"=");
        value.bytes(&name);
        match item_kind {
            SwitchItemKind::Session => value.bytes(b":"),
            SwitchItemKind::Window => {
                write!(value, ":{index}.");
            }
        }
    });
    let expanded_command = template_replace(c_string_bytes(&command_template), &target, 1);
    if !expanded_command.is_empty() {
        let queued =
            CommandQueues::new(command).queue_tree_command(client, Some(&state_target), &expanded_command);
        if let Err(error) = queued
            && client.is_some()
        {
            let error = error.capitalized_message();
            status_message_plain(command.ui(), client, |message| message.bytes(&error));
        }
    }
    1
}

/// On handled edits, removes the incremental prompt's leading byte, rebuilds matches and selects the top.
/// Port of `window_switch_prompt_callback()`; other key results leave state unchanged.
/// Every result keeps the prompt open; drawing belongs to key dispatch.
pub(crate) fn window_switch_prompt_callback(
    context: &mut ModeCtx<'_>,
    input: Option<&[u8]>,
    result: PromptKeyResult,
) -> PromptResult {
    if result != PromptKeyResult::PROMPT_KEY_HANDLED {
        return PromptResult::PROMPT_CONTINUE;
    }
    let filter = match input {
        Some(input) if !input.is_empty() => BString::from(&input[1..]),
        _ => BString::default(),
    };
    context
        .state::<SwitchModeState>()
        .borrow_mut()
        .set_filter(filter);
    window_switch_build(context);
    let state = context.state::<SwitchModeState>();
    let mut data = state.borrow_mut();
    data.reset_cursor();
    PromptResult::PROMPT_CONTINUE
}

/// Dispatches mouse/prompt input and list navigation, executing selection on Enter or double-click.
/// Port of `window_switch_key()`; cancellation or successful target resolution resets
/// the pane mode. Other handled changes draw the screen and mark pane redraw without
/// retaining state borrows across prompt callbacks or command expansion.
pub(crate) fn window_switch_mode_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeKeyArgs<'_>,
) {
    // Step 1: retain state storage without a borrow while prompt callbacks or selection commands may reenter.
    let state = context.state::<SwitchModeState>();
    // Step 2: mouse hit testing and keyboard prompt/navigation follow separate input protocols.
    if arguments
        .key
        .is_mouse()
    {
        window_switch_mouse_key(command, context, &state, arguments);
    } else {
        window_switch_keyboard_key(command, context, &state, arguments);
    }
}

/// Applies the mouse phase of `window_switch_key()` from a single pre-callback geometry snapshot.
/// Prompt-row clicks consume input; list clicks/wheels redraw, while double-click selection returns after dispatch.
///
/// # Panics
/// Panics if the installed mode screen or registered hosting pane disappears outside supported callbacks.
fn window_switch_mouse_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    state: &RefCell<SwitchModeState>,
    arguments: ModeKeyArgs<'_>,
) {
    let client = arguments.client;
    let key = arguments.key;
    let mouse = arguments.mouse;
    let (current, size, prompt, screen_width, screen_height, offset, visible) = {
        let data = state.borrow();
        let grid = data
            .screen()
            .grid();
        (
            data.current(),
            data.matches()
                .len() as u32,
            data.prompt()
                .is_some(),
            grid.width(),
            grid.height(),
            data.offset(),
            data.visible_rows(),
        )
    };
    // Step 1: resolve pane-local mouse coordinates before testing the reserved prompt row.
    let Some(mouse_event) = mouse else {
        return;
    };
    let position = command
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(context.pane_key())
                .expect("switch pane");
            pane.mouse_position(mouse_event, false)
        });
    let Some((x, y)) = position else {
        return;
    };
    if prompt
        && screen_height != 0
        && y == screen_height - 1
        && mouse_event.button & mouse_button::BUTTON_MASK == mouse_button::LEFT
        && mouse_event.button & mouse_button::DRAG == 0
    {
        window_switch_prompt_mouse(context, state, x, screen_width);
        return;
    }
    // Step 2: list navigation uses the original match count and offset, then draws the changed view.
    match u64::from(key) {
        38654705664 => {
            if size != 0 && current != 0 {
                state
                    .borrow_mut()
                    .set_current(current - 1);
            }
        }
        34359738368 => {
            if size != 0 && current != size - 1 {
                state
                    .borrow_mut()
                    .set_current(current + 1);
            }
        }
        17179869440 | 47244640512 => {
            if y >= visible || offset + y >= size {
                return;
            }
            state
                .borrow_mut()
                .set_current(offset + y);
            if key == Key::DOUBLECLICK1_PANE {
                window_switch_select(command, context, client);
                return;
            }
        }
        _ => return,
    }
    window_switch_redraw(context);
}

/// Applies a prompt-row click in `window_switch_key()` without keeping mode state borrowed over layout formats.
fn window_switch_prompt_mouse(context: &mut ModeCtx<'_>, state: &RefCell<SwitchModeState>, x: u32, width: u32) {
    let mut redraw = 0;
    let result = PromptInput::new(
        context
            .input()
            .prompt_borrow(),
        |edit: &mut dyn FnMut(&mut Prompt)| {
            if let Some(prompt) = state
                .borrow_mut()
                .prompt_mut()
                .as_deref_mut()
            {
                edit(prompt);
            }
        },
    )
    .mouse(x, 0, width, &mut redraw);
    if redraw != 0 || result == PromptKeyResult::PROMPT_KEY_HANDLED {
        window_switch_redraw(context);
    }
}

/// Applies keyboard cases of `window_switch_key()`, giving acceptance/cancellation priority over prompt editing.
/// Requeries selection after prompt callbacks before wrap/page navigation, never retaining a state borrow across them.
fn window_switch_keyboard_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    state: &RefCell<SwitchModeState>,
    arguments: ModeKeyArgs<'_>,
) {
    let client = arguments.client;
    let mut key = arguments.key;
    let (mut current, mut size, prompt) = {
        let data = state.borrow();
        (
            data.current(),
            data.matches()
                .len() as u32,
            data.prompt()
                .is_some(),
        )
    };
    // Step 1: normalize navigation aliases, then process selection/exit before prompt input.
    match u64::from(key) {
        35184372088944 | 35184372088939 => {
            key = Key::UP;
        }
        35184372088942 | 35184372088938 => {
            key = Key::DOWN;
        }
        _ => {}
    }
    match u64::from(key) {
        13 => {
            window_switch_select(command, context, client);
            return;
        }
        27 | 35184372088923 | 35184372088931 | 35184372088935 => {
            reset_pane(command.server(), context.pane_key());
            return;
        }
        _ => {}
    }
    if prompt {
        // Step 2: prompt editing can replace matches, so read the post-callback selection afresh.
        let result = window_switch_prompt_key(command, context, state, key);
        if result == PromptKeyResult::PROMPT_KEY_HANDLED || result == PromptKeyResult::PROMPT_KEY_NOT_HANDLED {
            return;
        }
        let state = context.state::<SwitchModeState>();
        let data = state.borrow();
        current = data.current();
        size = data
            .matches()
            .len() as u32;
    }
    let visible = state
        .borrow()
        .visible_rows();
    let next = match u64::from(key) {
        8589934619 if size != 0 => Some(if current == 0 { size - 1 } else { current - 1 }),
        8589934620 if size != 0 => Some(if current == size - 1 { 0 } else { current + 1 }),
        8589934617 => Some(current.saturating_sub(visible)),
        8589934616 => Some(current + visible),
        8589934614 => Some(0),
        8589934615 if size != 0 => Some(size - 1),
        _ => None,
    };
    if let Some(next) = next {
        state
            .borrow_mut()
            .set_current(next);
    }
    // Step 3: navigation updates selection before drawing and marking the hosting pane.
    window_switch_redraw(context);
}

/// Edits the switch prompt outside mode borrows and preserves redraw-before-result handling from C.
fn window_switch_prompt_key(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    state: &RefCell<SwitchModeState>,
    key: Key,
) -> PromptKeyResult {
    let mut redraw = 0;
    let mut adapter = PromptInput::new(
        context
            .input()
            .prompt_borrow(),
        |edit: &mut dyn FnMut(&mut Prompt)| {
            if let Some(prompt) = state
                .borrow_mut()
                .prompt_mut()
                .as_mut()
            {
                edit(prompt);
            }
        },
    );
    let result = crate::command::prompt::dispatch::key(command, None, &mut adapter, key, &mut redraw);
    if redraw != 0 {
        window_switch_redraw(context);
    }
    result
}

/// Draws a changed switch view before marking its pane, the shared `window_switch_key()` moved-input epilogue.
fn window_switch_redraw(context: &mut ModeCtx<'_>) {
    SwitchModeState::draw(context);
    let mux = context
        .ui()
        .mux();
    mux.screens()
        .mark_redraw(context.pane_key());
}

/// Executes the selected switch target and closes only when target resolution succeeds, for Enter or double-click.
fn window_switch_select(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>, client: Option<ClientKey>) {
    if window_switch_run_command(command, context, client) != 0 {
        reset_pane(command.server(), context.pane_key());
    }
}

#[cfg(test)]
mod tests {
    mod rendering {
        use super::super::*;
        use crate::command::test_support::root::PaneFixture;
        use crate::ui::mode::Modes;
        use crate::ui::mode::switch::WINDOW_SWITCH_MODE;
        use crate::ui::test_support as U;

        #[test]
        fn build_pins_fuzzy_columns_and_empty_filter_rows() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_SWITCH_MODE,
                None,
                Some(&ResolvedTarget::ZEROED),
                None
            ));
            let mode = core
                .ui_borrow()
                .with_pane_ui(pane, |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();
            Modes::new(core.ui_borrow())
                .with_mode(mode, |context| {
                    let state = context.state::<SwitchModeState>();
                    U::switch_mode::set_format(&mut state.borrow_mut(), b"abc");
                    for (filter, expected) in [(b"ac".as_slice(), Some(5)), (b"z", None), (b"", Some(0))] {
                        U::switch_mode::set_filter(&mut state.borrow_mut(), filter);
                        window_switch_build(context);
                        let data = state.borrow();
                        assert_eq!(U::switch_mode::item_list(&data).len(), 1);
                        assert_eq!(U::switch_mode::text(&U::switch_mode::item_list(&data)[0]), b"abc");
                        assert_eq!(
                            U::switch_mode::matches(&data),
                            if expected.is_some() { vec![0] } else { vec![] }
                        );
                        let highlights = U::switch_mode::highlights(&U::switch_mode::item_list(&data)[0]);
                        match expected {
                            Some(5) => {
                                assert_eq!(highlights.map(Vec::as_slice), Some(b"\x05\0\0".as_slice()));
                                assert_eq!(U::switch_mode::score(&U::switch_mode::item_list(&data)[0]), 11);
                            }
                            _ => assert_eq!(highlights, None),
                        }
                    }
                })
                .unwrap();
            crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        }
    }

    mod prompt_results {
        use super::super::window_switch_prompt_callback;
        use crate::command::interaction::mode::entry::ModeEntry;
        use crate::command::test_support::root::PaneFixture;
        use crate::kernel::target::ResolvedTarget;
        use crate::server::pane_mode::reset_pane;
        use crate::ui::mode::Modes;
        use crate::ui::mode::switch::{SwitchModeState, WINDOW_SWITCH_MODE};
        use crate::ui::prompt::{PromptKeyResult, PromptResult};

        /// Given a live switch prompt, when its callback receives key results, then only HANDLED replaces the filter.
        #[test]
        fn only_handled_edits_replace_the_filter_and_all_results_continue() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let ui = core.ui_borrow();
            let pane = fixture.pane();
            let target = ResolvedTarget::ZEROED;
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_SWITCH_MODE,
                None,
                Some(&target),
                None
            ));
            let mode = ui
                .with_pane_ui(pane, |ui| {
                    ui.current_mode_id()
                        .unwrap()
                })
                .unwrap();
            for (key, expected) in [
                (PromptKeyResult::PROMPT_KEY_HANDLED, b"raw-\xff".as_slice()),
                (PromptKeyResult::PROMPT_KEY_MOVE, b"raw-\xff".as_slice()),
                (PromptKeyResult::PROMPT_KEY_CLOSE, b"raw-\xff".as_slice()),
                (PromptKeyResult::PROMPT_KEY_NOT_HANDLED, b"raw-\xff".as_slice()),
            ] {
                // When
                let input = if key == PromptKeyResult::PROMPT_KEY_HANDLED {
                    b"=raw-\xff".as_slice()
                } else {
                    b"ignored"
                };
                let result = Modes::new(ui)
                    .with_mode(mode, |context| window_switch_prompt_callback(context, Some(input), key))
                    .unwrap();
                // Then
                assert!(result == PromptResult::PROMPT_CONTINUE);
                Modes::new(ui)
                    .with_mode(mode, |context| {
                        let state = context.state::<SwitchModeState>();
                        assert_eq!(
                            state
                                .borrow()
                                .filter()
                                .as_slice(),
                            expected
                        );
                    })
                    .unwrap();
            }
            assert!(
                Modes::new(ui)
                    .with_mode(mode, |context| {
                        window_switch_prompt_callback(context, None, PromptKeyResult::PROMPT_KEY_HANDLED)
                    })
                    .unwrap()
                    == PromptResult::PROMPT_CONTINUE
            );
            Modes::new(ui)
                .with_mode(mode, |context| {
                    let state = context.state::<SwitchModeState>();
                    assert!(
                        state
                            .borrow()
                            .filter()
                            .is_empty()
                    );
                })
                .unwrap();
            reset_pane(core.server_borrow(), pane);
        }
    }
}
