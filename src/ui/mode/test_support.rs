use crate::app::core::CoreState;
use crate::emulator::screen::CursorStyle;
use crate::kernel::geometry::Size;
use crate::kernel::model_key::PaneKey;
use crate::mux::window::test_support;

/// A registered pane in a window, as required by format defaults.
pub(super) fn mode_pane(core: &CoreState) -> PaneKey {
    let pane = test_support::pane(core, Size::default());
    core.mux_borrow()
        .with_registry_and_screens_mut(|_, screens| {
            let pane = screens
                .get_mut(pane)
                .unwrap();
            pane.base_mut()
                .set_cursor_style(CursorStyle::Block);
        });
    pane
}
