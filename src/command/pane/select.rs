use crate::command::CommandBorrow;
use crate::command::target::{FindFlags, FindState};
use crate::kernel::model_key::{PaneKey, WinLinkKey, WindowKey};
use crate::language::Args;
use crate::server::ServerActions;
use crate::server::{pane_selection, window_zoom};
use std::ptr;

use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::config::options::OptionOwner;
use crate::format::format_single_from_target;
use crate::kernel::error::{CommandError, Error};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::pane::CMD_LAST_PANE_ENTRY;

use crate::mux::window::Direction;
use crate::mux::window::PaneFlags;
use crate::mux::window::Windows;
use crate::ui::status::view::StatusView;

use crate::events::{Notification, NotificationData};

/// Client redraws caused by changing the active pane of one window.
struct PaneSelection<'a> {
    command: CommandBorrow<'a>,
    window: WindowKey,
}

impl PaneSelection<'_> {
    /// Handles the last-pane branch of `cmd_select_pane_exec()` without the ordinary selection hook.
    /// The two-pane fallback also finds an unvisited pane; input-only requests do not change selection.
    /// # Panics
    /// The selected window, its active pane and resolved winlink must remain registered.
    /// # Errors
    /// Reports and returns a missing last pane before changing zoom or input state.
    fn select_last(&self, ctx: &CmdCtx<'_, '_>, arguments: &Args, winlink: WinLinkKey, zoom: bool) -> CmdResult {
        let command = self.command;
        let window = self.window;
        // Step 1: resolve history or the unvisited two-pane neighbor before applying any effects.
        let last = command
            .mux()
            .with_registry(|registry| {
                let window = registry
                    .window(window)
                    .expect("selected window is registered");
                let mut last = window
                    .history_keys()
                    .next();
                if last.is_none() && window.count_panes(registry, true) == 2 {
                    let active = window
                        .active_key()
                        .expect("selected window has an active pane");
                    last = match window.ordered_pane_neighbor(window.panes(), active, false) {
                        Some(key) => Some(key),
                        None => window.ordered_pane_neighbor(window.panes(), active, true),
                    };
                }
                last.filter(|&key| {
                    registry
                        .pane(key)
                        .is_some()
                })
            });
        let Some(last) = last else {
            let error = Error::from(CommandError::TargetLastPaneMissing);
            ctx.report(&error);
            return Err(error);
        };
        if arguments.flag_count(b'e') != 0 || arguments.flag_count(b'd') != 0 {
            self.set_input(last, arguments.flag_count(b'e') != 0);
            return Ok(QueueFlow::Normal);
        }
        // Step 2: expose and select the last pane before publishing its window target.
        let visible = self.visible(last);
        if !visible && window_zoom::push_zoom(command.server(), window, false, zoom) {
            ServerActions::new(command.server()).redraw_window(window);
        }
        Windows::new(command.mux()).redraw_active_switch(window, last);
        if pane_selection::set_active_pane(command.server(), window, last, true) {
            let mut current = ctx.current_target();
            command
                .mux()
                .with_registry(|registry| current.fill_from_winlink(registry, winlink, FindFlags::empty()));
            ctx.set_current_target(current);
            self.redraw();
        }
        // Step 3: restore hidden layout only after selection redraws have been requested.
        if !visible && window_zoom::pop_zoom(command.server(), window) {
            ServerActions::new(command.server()).redraw_window(window);
        }
        Ok(QueueFlow::Normal)
    }

    /// Commits the ordinary selection branch of `cmd_select_pane_exec()`, including its hook.
    /// An already-active pane is a no-op; other switches publish the target before the hook and redraw.
    /// # Panics
    /// The selected window, pane and resolved winlink must remain registered.
    fn select_active(&self, ctx: &CmdCtx<'_, '_>, pane: PaneKey, winlink: WinLinkKey, zoom: bool) {
        let command = self.command;
        let window = self.window;
        // Step 1: leave an unchanged selection alone, otherwise expose the requested pane.
        let active = command
            .mux()
            .with_registry(|registry| {
                registry
                    .window(window)
                    .expect("selected window is registered")
                    .active_key()
            });
        if active == Some(pane) {
            return;
        }
        let visible = self.visible(pane);
        if !visible && window_zoom::push_zoom(command.server(), window, false, zoom) {
            ServerActions::new(command.server()).redraw_window(window);
        }
        // Step 2: publish a changed pane target before observers see the selection hook.
        Windows::new(command.mux()).redraw_active_switch(window, pane);
        if pane_selection::set_active_pane(command.server(), window, pane, true) {
            let mut current = ctx.current_target();
            command
                .mux()
                .with_registry(|registry| {
                    current.fill_from_winlink_pane(registry, winlink, pane, FindFlags::empty())
                });
            ctx.set_current_target(current);
        }
        // Step 3: run the hook and redraw before restoring any hidden layout.
        ctx.insert_hook(Some(&ctx.current_target()), |name| name.bytes(b"after-select-pane"));
        self.redraw();
        if !visible && window_zoom::pop_zoom(command.server(), window) {
            ServerActions::new(command.server()).redraw_window(window);
        }
    }

    /// Changes input acceptance for a registered pane, then redraws its window borders and status.
    fn set_input(&self, key: PaneKey, enabled: bool) {
        let command = self.command;
        let window = command
            .mux()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("input pane is registered");
                pane.set_flags(PaneFlags::INPUTOFF, !enabled);
                pane.window_key()
                    .expect("input pane has a window")
            });
        ServerActions::new(command.server()).redraw_window_borders(window);
        ServerActions::new(command.server()).status_window(window);
    }

    /// Tests whether selection can proceed without exposing hidden layout, treating panes behind a
    /// different modal pane as visible for the command's zoom-handling decision.
    fn visible(&self, key: PaneKey) -> bool {
        self.command
            .mux()
            .with_registry(|registry| {
                let window = registry
                    .window(self.window)
                    .expect("selected window is registered");
                let pane = registry
                    .pane(key)
                    .expect("selected pane is registered");
                window
                    .modal_key()
                    .is_some_and(|modal| modal != key)
                    || pane.is_visible(window)
            })
    }

    /// Requests full redraw for undersized clients viewing this window, otherwise borders/status
    /// where relevant. Status geometry is queried outside registry borrows; control clients are skipped.
    fn redraw(&self) {
        use crate::kernel::client_flags::ClientFlags;

        let command = self.command;
        let clients = command.clients();
        let redraws = clients.with_registry_and_clients(|models, clients| {
            let window = models
                .window(self.window)
                .expect("selected window is registered");
            let mut redraws = Vec::new();
            for key in clients.client_keys() {
                let client = clients
                    .client(key)
                    .expect("client snapshot is registered");
                let Some(session) = client.session_key() else { continue };
                if client
                    .flags()
                    .contains(ClientFlags::CONTROL)
                {
                    continue;
                }
                let current = clients
                    .client_current_window(models, key)
                    .expect("attached client has a window");
                let client_size = client
                    .tty()
                    .size();
                redraws.push((
                    key,
                    current.key() == Some(self.window),
                    models
                        .session_records()
                        .has_window(session, self.window),
                    client_size.width
                        < window
                            .size()
                            .width,
                    client_size.height,
                    window
                        .size()
                        .height,
                ));
            }
            redraws
        });
        for (key, is_current, is_linked, narrower, height, window_height) in redraws {
            let full_redraw = is_current
                && (narrower
                    || height.saturating_sub(StatusView::new(command.ui()).line_size(key)) < window_height);
            // Status geometry is resolved before committing flags, so no client borrow crosses a registry lookup.
            clients.with_clients_mut(|clients| {
                let Some(client) = clients.client_mut(key) else { return };
                if full_redraw {
                    client.request_redraw();
                    return;
                }
                if is_current {
                    client.request_redraw_of(ClientFlags::REDRAW_BORDERS);
                }
                if is_linked {
                    client.request_redraw_of(ClientFlags::REDRAW_STATUS);
                }
            });
        }
    }
}

pub(crate) const CMD_SELECT_PANE_EXEC: CmdExec = cmd_select_pane_exec;
/// Port of `cmd_select_pane_marked_pane()` from `cmd-select-pane.c`; registry keys replace C pointers.
/// Toggles `-m` or clears `-M`, fires the marked-pane change before updating old/new styles, and
/// selects a floating target. An invisible `-m` target is ignored.
/// # Panics
/// The resolved target and any previous/new marked panes must remain registered.
fn cmd_select_pane_marked_pane(cmd: &Command, ctx: &CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: reject invisible marking before reading or changing the previous mark.
    let arguments = cmd.args();
    let command = ctx.command_borrow();
    let mux = command.mux();
    let screens = mux.screens();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("marked target has a pane");
    let window_key = target
        .window_key()
        .expect("marked target has a window");
    let visible = mux.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("marked pane is registered");
        let window = registry
            .window(window_key)
            .expect("marked window is registered");
        pane.is_visible(window)
    });
    if arguments.flag_count(b'm') != 0 && !visible {
        return Ok(QueueFlow::Normal);
    }
    // Step 2: change the mark and notify observers before either pane's style is dirtied.
    let state = mux.mux();
    let previous = if state.has_valid_mark() {
        state
            .marked()
            .pane_key()
    } else {
        None
    };
    if arguments.flag_count(b'M') != 0
        || state.is_marked(target.session_key(), target.winlink_key(), Some(pane_key))
    {
        state.clear_marked();
    } else {
        state.set_marked(target.session_key(), target.winlink_key(), Some(pane_key));
    }
    let marked = state
        .marked()
        .pane_key();
    notify_marked_change(command, pane_key, previous, marked);

    // Step 3: refresh old/new styles in order, then select a floating command target.
    for changed in [previous, marked]
        .into_iter()
        .flatten()
    {
        let window = mux.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(changed)
                .expect("changed pane is registered");
            screens.mark_style_changed(changed, true);
            screens.mark_redraw(changed);
            pane.window_key()
                .expect("changed pane has a window")
        });
        ServerActions::new(command.server()).redraw_window_borders(window);
        ServerActions::new(command.server()).status_window(window);
    }
    let floating = mux.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("selected pane is registered");
        let window = registry
            .window(window_key)
            .expect("selected window is registered");
        pane.is_floating(window.layout())
    });
    if floating {
        Windows::new(command.mux()).redraw_active_switch(window_key, pane_key);
        pane_selection::set_active_pane(command.server(), window_key, pane_key, true);
    }
    Ok(QueueFlow::Normal)
}

/// Publishes the marked-pane payload from `cmd_select_pane_marked_pane()` after the mark is committed.
/// Uses the new mark, old mark, then command target as the event target; callbacks run outside borrows.
/// # Panics
/// The chosen changed pane and its window must remain registered until payload construction ends.
fn notify_marked_change(
    command: CommandBorrow<'_>,
    pane_key: PaneKey,
    previous: Option<PaneKey>,
    marked: Option<PaneKey>,
) {
    let changed = marked
        .or(previous)
        .unwrap_or(pane_key);
    let mut event_target = FindState::default();
    command
        .mux()
        .with_registry(|registry| event_target.fill_from_pane(registry, changed, FindFlags::empty()));
    let mut payload = NotificationData::new();
    payload.set_target_keys(command.mux(), event_target.snapshot());
    payload.set_pane_key(command.mux(), b"pane", changed);
    if let Some(marked) = marked {
        payload.set_pane_key(command.mux(), b"new_pane", marked);
    }
    let changed_window = command
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(changed)
                .expect("changed pane is registered");
            pane.window_key()
                .expect("changed pane has a window")
        });
    payload.set_window_key(command.mux(), b"window", changed_window);
    if let Some(previous) = previous {
        payload.set_pane_key(command.mux(), b"old_pane", previous);
    }
    payload.set_int(b"marked", i32::from(marked.is_some()));
    crate::server::event_dispatch::fire(command.server(), Notification::MarkedPaneChanged(payload));
}

/// Executes `select-pane` and `last-pane`, port of `cmd_select_pane_exec()` in `cmd-select-pane.c`.
/// Selects `-t`, last (`-l`), or directional (`-LRUD`) panes with `-Z` zoom handling, or changes marks
/// (`-m`/`-M`), style (`-P`/`-g`), input (`-e`/`-d`), or expanded title (`-T`). Reports missing last panes;
/// selection updates queue targets and redraws, with after-select-pane only on the ordinary switch path.
/// # Panics
/// The resolved target's window, winlink and pane must remain registered during dispatch.
/// # Errors
/// Reports and returns a missing last pane before any selection effects.
fn cmd_select_pane_exec(cmd: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: last-pane and marked-pane commands have their own selection and notification rules.
    let arguments = cmd.args();
    let command = ctx.command_borrow();
    let mux = command.mux();
    let screens = mux.screens();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("resolved target has a window");
    let winlink = target
        .winlink_key()
        .expect("resolved target has a winlink");
    let mut pane = target
        .pane_key()
        .expect("resolved target has a pane");
    let selection = PaneSelection {
        command,
        window,
    };
    let zoom = arguments.flag_count(b'Z') != 0;
    if ptr::eq(cmd.entry(), &CMD_LAST_PANE_ENTRY) || arguments.flag_count(b'l') != 0 {
        return selection.select_last(ctx, arguments, winlink, zoom);
    }
    if arguments.flag_count(b'm') != 0 || arguments.flag_count(b'M') != 0 {
        return cmd_select_pane_marked_pane(cmd, ctx);
    }
    // Step 2: apply appearance/input-only requests before an ordinary active-pane switch.
    if let Some(style) = arguments.get(b'P') {
        mux.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .expect("styled pane is registered");
            pane.options_mut()
                .set_string(b"window-style", style, false);
            pane.options_mut()
                .set_string(b"window-active-style", style, false);
            screens.mark_style_changed(pane.model_key(), true);
            screens.mark_redraw(pane.model_key());
        });
    }
    if arguments.flag_count(b'g') != 0 {
        let options = command
            .formats()
            .options(OptionOwner::Pane(pane));
        ctx.print_data(&options.string(b"window-style"));
        return Ok(QueueFlow::Normal);
    }
    let direction = if arguments.flag_count(b'L') != 0 {
        Some(Direction::Left)
    } else if arguments.flag_count(b'R') != 0 {
        Some(Direction::Right)
    } else if arguments.flag_count(b'U') != 0 {
        Some(Direction::Up)
    } else if arguments.flag_count(b'D') != 0 {
        Some(Direction::Down)
    } else {
        None
    };
    if let Some(direction) = direction {
        window_zoom::push_zoom(command.server(), window, false, true);
        let adjacent = Windows::new(command.mux()).adjacent_pane(pane, direction);
        window_zoom::pop_zoom(command.server(), window);
        let Some(adjacent) = adjacent else {
            return Ok(QueueFlow::Normal);
        };
        pane = adjacent;
    }
    if arguments.flag_count(b'e') != 0 || arguments.flag_count(b'd') != 0 {
        selection.set_input(pane, arguments.flag_count(b'e') != 0);
        return Ok(QueueFlow::Normal);
    }
    if let Some(title_format) = arguments.get(b'T') {
        set_pane_title(ctx, pane, title_format);
        return Ok(QueueFlow::Normal);
    }
    // Step 3: expose the chosen pane, commit the current target, then run the hook and redraw.
    selection.select_active(ctx, pane, winlink, zoom);
    Ok(QueueFlow::Normal)
}

/// Expands and commits the title phase of `cmd_select_pane_exec()` before notifying observers.
/// Unchanged titles emit nothing; expansion and event dispatch occur outside registry borrows.
/// # Panics
/// The selected pane and its window must remain live through title expansion.
fn set_pane_title(ctx: &CmdCtx<'_, '_>, pane: PaneKey, title_format: &[u8]) {
    let command = ctx.command_borrow();
    let title = format_single_from_target(command.formats(), ctx.item_id(), title_format);
    let changed = command
        .mux()
        .with_registry_and_screens_mut(|registry, screens| {
            let pane = registry
                .pane_mut(pane)
                .expect("titled pane is registered");
            screens
                .get_mut(pane.model_key())
                .expect("titled pane screens are registered")
                .base_mut()
                .set_title(&title, false)
                .then(|| {
                    pane.window_key()
                        .expect("titled pane has a window")
                })
        });
    let Some(window) = changed else { return };
    let mut event_target = FindState::default();
    command
        .mux()
        .with_registry(|registry| event_target.fill_from_pane(registry, pane, FindFlags::empty()));
    let mut payload = NotificationData::new();
    payload.set_target_keys(command.mux(), event_target.snapshot());
    payload.set_pane_key(command.mux(), b"pane", pane);
    payload.set_window_key(command.mux(), b"window", window);
    payload.set(b"new_title", &title);
    crate::server::event_dispatch::fire(command.server(), Notification::PaneTitleChanged(payload));
    ServerActions::new(command.server()).redraw_window_borders(window);
    ServerActions::new(command.server()).status_window(window);
}

#[cfg(test)]
mod tests {
    mod pane_selection {
        use super::super::PaneSelection;

        mod redraw {
            use super::*;
            use crate::command::test_support::root::clients::register_test_client_with_flags_and_session;
            use crate::kernel::client_flags::ClientFlags;
            use crate::kernel::geometry::Size;
            use crate::mux::test_support::{register_session, window, window_empty, window_registry_mut};

            /// Given attached clients of different sizes, when selecting a pane, then only undersized clients fully redraw.
            #[test]
            fn fitting_clients_redraw_borders_and_status_but_control_clients_do_not() {
                // Given
                let core = crate::command::test_support::test_core();
                let session = register_session(core.mux_borrow(), 1, b"selection", 0);
                let (window, winlink) = core
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        let mut window = window_empty();
                        window::set_size(
                            &mut window,
                            Size {
                                width: 80,
                                height: 24,
                            },
                        );
                        let window =
                            window_registry_mut::create_window(&mut registry.window_registry_mut(), window);
                        let winlink = registry
                            .winlinks_mut()
                            .add_winlink(session, 0)
                            .unwrap();
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(winlink));
                        (window, winlink)
                    });
                crate::server::window_lifecycle::set_link_window(core.server_borrow(), winlink, window);
                let mut client_keys = Vec::new();
                for (width, flags) in
                    [(80, ClientFlags::empty()), (79, ClientFlags::empty()), (79, ClientFlags::CONTROL)]
                {
                    let client = register_test_client_with_flags_and_session(&core, b"", flags, Some(session));
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            let tty = clients
                                .client_mut(client)
                                .unwrap()
                                .tty_mut();
                            tty.set_size(
                                Size {
                                    width,
                                    height: 24,
                                },
                                tty.cell_pixels(),
                            );
                        });
                    client_keys.push(client);
                }

                // When
                PaneSelection {
                    command: core.command_borrow(),
                    window,
                }
                .redraw();

                // Then
                core.client_borrow()
                    .with_clients(|clients| {
                        let fitting = clients
                            .client(client_keys[0])
                            .unwrap()
                            .flags();
                        let undersized = clients
                            .client(client_keys[1])
                            .unwrap()
                            .flags();
                        let control = clients
                            .client(client_keys[2])
                            .unwrap()
                            .flags();
                        assert!(
                            fitting.contains(ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS),
                            "{fitting:?}"
                        );
                        assert!(
                            !fitting.contains(ClientFlags::REDRAW_WINDOW),
                            "fitting client fully redrew: {fitting:?}"
                        );
                        assert!(undersized.contains(ClientFlags::ALL_REDRAW), "{undersized:?}");
                        assert_eq!(control, ClientFlags::CONTROL, "control client was dirtied");
                    });
            }
        }
    }
}
