use soma_kernel::key::key::Key;

use super::customize_mode_state::{CustomizeModeState, window_customize_draw_waiting};
use crate::mode::descriptor::WindowModeDescriptor;
use crate::mode::kind::ModeKind;
use crate::mode::mode_ctx::ModeCtx;
use crate::mode::modes::ModeFreed;
use crate::mode::panes::flags::WindowPanesFlags;
use crate::pane::editor_completion::spawn_cancel_editor;

/// Tree context menu labels and the keys they replay, in upstream `window_customize_menu_items` order.
pub const WINDOW_CUSTOMIZE_MENU_ITEMS: [(&[u8], Key); 11] = [
    (b"Select", Key::from_char('\r')),
    (b"Edit", Key::from_char('e')),
    (b"Expand", Key::RIGHT),
    (b"", Key::NONE),
    (b"Tag", Key::from_char('t')),
    (b"Tag All", Key::from_char('\u{14}')),
    (b"Tag None", Key::from_char('T')),
    (b"", Key::NONE),
    (b"Changed Only", Key::from_char('C')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];
/// Metadata for the `options-mode` view used to customize options, bindings and environment variables.
pub static WINDOW_CUSTOMIZE_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::Customize, "options-mode", WindowPanesFlags::empty());

pub(super) const WINDOW_CUSTOMIZE_HELP_LINES: [&[u8]; 12] = [
    b"#[fg=themelightgrey]   Enter, s #[#{E:tree-mode-border-style},acs]x#[default] Set %1 value",
    b"#[fg=themelightgrey]          S #[#{E:tree-mode-border-style},acs]x#[default] Set global %1 value",
    b"#[fg=themelightgrey]          w #[#{E:tree-mode-border-style},acs]x#[default] Set window %1 value",
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Set to default value",
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Set tagged %1s to default value",
    b"#[fg=themelightgrey]          u #[#{E:tree-mode-border-style},acs]x#[default] Unset an %1",
    b"#[fg=themelightgrey]          U #[#{E:tree-mode-border-style},acs]x#[default] Unset tagged %1s",
    b"#[fg=themelightgrey]          a #[#{E:tree-mode-border-style},acs]x#[default] Change array key",
    b"#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 value in editor",
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter",
    b"#[fg=themelightgrey]          C #[#{E:tree-mode-border-style},acs]x#[default] Toggle only changed items",
    b"#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle information",
];
/// Port of `window_customize_free()`: takes the editor handle, closes the tree, then cancels any active editor.
/// Releases the state borrow before cleanup because tree/prompt teardown may reenter the mode.
/// Returns the zoom the tree applied, for the caller to undo.
pub(crate) fn window_customize_mode_teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
    let state = context.state::<CustomizeModeState>();
    let (tree, editor) = {
        let mut state = state.borrow_mut();
        (
            state
                .tree()
                .clone(),
            state.take_editor(),
        )
    };
    let freed = tree.close(context.ui());
    if let Some(editor) = editor.as_deref() {
        spawn_cancel_editor(Some(editor));
    }
    freed
}

/// Port of `window_customize_resize()`: resizes the shared tree to pane dimensions in cells without a state borrow.
pub(crate) fn window_customize_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<CustomizeModeState>()
        .borrow()
        .tree()
        .clone();
    tree.resize(context.ui(), sx, sy);
}

/// Port of `window_customize_update()`: refreshes the editor-waiting overlay on the mode screen.
pub(crate) fn window_customize_mode_update(context: &mut ModeCtx<'_>) {
    window_customize_draw_waiting(context);
}
