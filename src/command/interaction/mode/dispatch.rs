use crate::command::CommandBorrow;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::descriptor::{ModeCommandArgs, ModeInitArgs, ModeKeyArgs, ModeProbe};

/// Stack-only initializer selected by the command layer, never stored in UI state.
pub(crate) type ModeInitCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeInitArgs<'args>) -> bool;

/// Command handler whose argument borrow is independent of the mode's root lifetime.
pub(crate) type ModeCommandCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeCommandArgs<'args>);
/// Key handler whose mouse-event borrow lasts only for the current dispatch.
pub(crate) type ModeKeyCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeKeyArgs<'args>);

mod selection {
    use super::*;
    use crate::command::interaction::mode::{buffer, client, clock, panes, switch, tree};
    use crate::ui::mode::ModeKind;

    /// Selects the initializer before entering UI-owned stack storage.
    pub(crate) fn init_callback(kind: ModeKind) -> ModeInitCallback {
        match kind {
            ModeKind::Copy => crate::command::interaction::mode::copy::mode::window_copy_init,
            ModeKind::View => {
                |_, context, args| crate::ui::mode::copy::mode::window_copy_view_init(context, args)
            }
            ModeKind::Tree => tree::window_tree_init,
            ModeKind::Client => client::window_client_init,
            ModeKind::Buffer => buffer::window_buffer_init,
            ModeKind::Customize => crate::command::interaction::mode::customize::window_customize_init,
            ModeKind::Switch => switch::window_switch_init,
            ModeKind::Clock => clock::window_clock_init,
            ModeKind::Panes => panes::window_panes_init,
            ModeKind::Probe(_) => |_, _, _| unreachable!("fixture initialization is supplied by the witness"),
        }
    }

    /// Selects input behavior independently of the UI-owned presentation callbacks.
    pub(crate) fn key_callback(kind: ModeKind) -> Option<ModeKeyCallback> {
        use crate::command::interaction::mode::customize;
        match kind {
            ModeKind::Copy | ModeKind::View => None,
            ModeKind::Tree => Some(tree::window_tree_mode_key),
            ModeKind::Client => Some(client::window_client_mode_key),
            ModeKind::Buffer => Some(buffer::window_buffer_mode_key),
            ModeKind::Customize => Some(customize::window_customize_mode_key),
            ModeKind::Switch => Some(switch::window_switch_mode_key),
            ModeKind::Clock => Some(clock::window_clock_key),
            ModeKind::Panes => Some(panes::window_panes_mode_key),
            ModeKind::Probe(probe) => probe_key::key(probe),
        }
    }

    /// Only copy/view modes accept the `send-keys -X` command language.
    pub(crate) fn command_callback(kind: ModeKind) -> Option<ModeCommandCallback> {
        match kind {
            ModeKind::Copy | ModeKind::View => {
                Some(crate::command::interaction::mode::copy::commands::window_copy_mode_command)
            }
            ModeKind::Tree
            | ModeKind::Client
            | ModeKind::Buffer
            | ModeKind::Customize
            | ModeKind::Switch
            | ModeKind::Clock
            | ModeKind::Panes
            | ModeKind::Probe(_) => None,
        }
    }
}

pub(crate) use selection::{command_callback, init_callback, key_callback};

/// Runs the optional key handler without retaining an entry-store borrow.
pub(crate) fn key(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    if let Some(callback) = key_callback(context.kind()) {
        callback(command, context, arguments);
    }
}

/// Runs the optional mode command handler without retaining an entry-store borrow.
pub(crate) fn command(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>, arguments: ModeCommandArgs<'_>) {
    if let Some(callback) = command_callback(context.kind()) {
        callback(command, context, arguments);
    }
}

/// Production modes cannot be fixtures, so no fixture key handler exists.
#[cfg(not(test))]
mod probe_key {
    use super::{ModeKeyCallback, ModeProbe};

    /// Eliminates the unreachable fixture key handler.
    pub(super) fn key(probe: ModeProbe) -> Option<ModeKeyCallback> {
        match probe {}
    }
}

/// Test fixtures carry their own key handler.
#[cfg(test)]
mod probe_key {
    use super::{ModeKeyCallback, ModeProbe};

    pub(super) fn key(probe: ModeProbe) -> Option<ModeKeyCallback> {
        probe
            .fixture()
            .key()
    }
}

#[cfg(test)]
mod tests {
    use super::{command_callback, key_callback};
    use crate::command::interaction::mode::entry::ModeEntry;
    use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
    use crate::ui::mode::{ModeKind, Modes};

    /// Input capabilities remain optional; copy/view presentation dispatch still uses live state and options.
    #[test]
    fn dispatch_preserves_optional_mode_capabilities() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        for kind in [
            ModeKind::Copy,
            ModeKind::View,
            ModeKind::Tree,
            ModeKind::Client,
            ModeKind::Buffer,
            ModeKind::Customize,
            ModeKind::Switch,
            ModeKind::Clock,
            ModeKind::Panes,
        ] {
            let copy_or_view = matches!(kind, ModeKind::Copy | ModeKind::View);
            assert_eq!(key_callback(kind).is_some(), !copy_or_view);
            assert_eq!(command_callback(kind).is_some(), copy_or_view);
        }

        for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
            use crate::format::{FormatTag, FormatTree};
            use crate::language::Args;

            let core = crate::app::core::test_support::test_core();
            crate::config::test_support::install_non_command_defaults(&core);
            let (window, pane, _) = crate::mux::test_support::split_window(&core, 80, 24);
            let mut arguments = Args::default();
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                descriptor,
                None,
                None,
                Some(&mut arguments)
            ));
            for (keys, expected) in [(0, c"copy-mode"), (1, c"copy-mode-vi")] {
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        window
                            .options_mut()
                            .set_number(b"mode-keys", keys);
                    });
                Modes::new(core.ui_borrow())
                    .with_current(pane, |context| {
                        assert_eq!(context.key_table(), Some(expected));
                        context.resize(80, 24);
                        context.update();
                        context.style_changed();
                        let mut tree = FormatTree::new(
                            core.format_borrow(),
                            None,
                            None,
                            FormatTag::None,
                            Default::default(),
                        );
                        tree.add_pane_mode_defaults(context.pane_key());
                        assert_eq!(tree.expand(b"#{copy_cursor_x}"), b"0".as_slice());
                    })
                    .unwrap();
            }
            crate::server::pane_mode::reset_all(core.server_borrow(), pane);
        }
    }
}
