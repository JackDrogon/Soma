use soma_command::command_borrow::CommandBorrow;
use soma_ui::mode::descriptor::{ModeCommandArgs, ModeInitArgs, ModeKeyArgs};
use soma_ui::mode::mode_ctx::ModeCtx;

/// Stack-only initializer selected by the command layer, never stored in UI state.
pub(crate) type ModeInitCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeInitArgs<'args>) -> bool;

/// Command handler whose argument borrow is independent of the mode's root lifetime.
pub(crate) type ModeCommandCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeCommandArgs<'args>);
/// Key handler whose mouse-event borrow lasts only for the current dispatch.
pub(crate) type ModeKeyCallback =
    for<'root, 'args> fn(CommandBorrow<'_>, &mut ModeCtx<'root>, ModeKeyArgs<'args>);

pub(crate) mod selection {
    use soma_ui::mode::copy::mode as copy_mode;
    use soma_ui::mode::kind::ModeKind;

    use super::{ModeCommandCallback, ModeInitCallback, ModeKeyCallback};
    use crate::mode::copy::{commands, mode};
    use crate::mode::{buffer, client, clock, customize, panes, switch, tree};

    /// Selects the initializer before entering UI-owned stack storage.
    pub(crate) fn init_callback(kind: ModeKind) -> ModeInitCallback {
        match kind {
            ModeKind::Copy => mode::window_copy_init,
            ModeKind::View => |_, context, args| copy_mode::window_copy_view_init(context, args),
            ModeKind::Tree => tree::window_tree_init,
            ModeKind::Client => client::window_client_init,
            ModeKind::Buffer => buffer::window_buffer_init,
            ModeKind::Customize => customize::input::window_customize_init,
            ModeKind::Switch => switch::window_switch_init,
            ModeKind::Clock => clock::window_clock_init,
            ModeKind::Panes => panes::window_panes_init,
        }
    }

    /// Selects input behavior independently of the UI-owned presentation callbacks.
    pub(crate) fn key_callback(kind: ModeKind) -> Option<ModeKeyCallback> {
        use crate::mode::customize;
        match kind {
            ModeKind::Copy | ModeKind::View => None,
            ModeKind::Tree => Some(tree::window_tree_mode_key),
            ModeKind::Client => Some(client::window_client_mode_key),
            ModeKind::Buffer => Some(buffer::window_buffer_mode_key),
            ModeKind::Customize => Some(customize::input::window_customize_mode_key),
            ModeKind::Switch => Some(switch::window_switch_mode_key),
            ModeKind::Clock => Some(clock::window_clock_key),
            ModeKind::Panes => Some(panes::window_panes_mode_key),
        }
    }

    /// Only copy/view modes accept the `send-keys -X` command language.
    pub(crate) fn command_callback(kind: ModeKind) -> Option<ModeCommandCallback> {
        match kind {
            ModeKind::Copy | ModeKind::View => Some(commands::window_copy_mode_command),
            ModeKind::Tree
            | ModeKind::Client
            | ModeKind::Buffer
            | ModeKind::Customize
            | ModeKind::Switch
            | ModeKind::Clock
            | ModeKind::Panes => None,
        }
    }
}

use selection::{command_callback, key_callback};

/// Runs the optional key handler without retaining an entry-store borrow.
pub(crate) fn key(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    if let Some(callback) = key_callback(context.kind()) {
        callback(command, context, arguments);
    }
}

/// Runs the optional mode command handler without retaining an entry-store borrow.
pub fn command(command: CommandBorrow<'_>, context: &mut ModeCtx<'_>, arguments: ModeCommandArgs<'_>) {
    if let Some(callback) = command_callback(context.kind()) {
        callback(command, context, arguments);
    }
}

#[cfg(test)]
mod tests {
    use soma_ui::mode::copy::mode::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
    use soma_ui::mode::kind::ModeKind;
    use soma_ui::mode::modes::Modes;

    use super::selection::{command_callback, key_callback};
    use crate::mode::entry::ModeEntry;

    /// Input capabilities remain optional; copy/view presentation dispatch still uses live state and options.
    #[test]
    fn dispatch_preserves_optional_mode_capabilities() {
        use soma_runtime::runtime_startup;
        use soma_server::pane_mode;

        use crate::test_fixtures;
        use crate::test_fixtures::root;
        let runtime = runtime_startup::build_current_thread().unwrap();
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
            use soma_format::format_tree::FormatTree;
            use soma_format::jobs::cache_identity::FormatTag;
            use soma_language::args::Args;

            let core = test_fixtures::test_core();
            test_fixtures::initialize_options(core.mux_borrow());
            let (window, pane, _) = root::split_window(&core, 80, 24);
            let mut arguments = Args::default();
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                Some(pane),
                descriptor,
                None,
                None,
                Some(&mut arguments)
            ));
            for (keys, expected) in [(0, "copy-mode"), (1, "copy-mode-vi")] {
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
                        tree.defaults_by_key(None, None, None, Some(context.pane_key()));
                        assert_eq!(tree.expand(b"#{copy_cursor_x}"), b"0".as_slice());
                    })
                    .unwrap();
            }
            pane_mode::reset_all(core.server_borrow(), pane);
        }
    }
}
