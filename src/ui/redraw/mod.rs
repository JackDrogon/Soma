mod scene;
mod screen_redraw;
mod window_border;

pub use scene::{RedrawScene, RedrawSpan};
pub use screen_redraw::ScreenRedraw;
pub use screen_redraw::redraw_get_status_border_cell_type;
pub use window_border::WindowBorder;
pub use window_border::window_pane_status_get_range;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::scene::test_hooks::{inside_cell, lines, menu_geometry, outside_cell};
    pub use super::screen_redraw::test_hooks::{
        MENU_SPANS, RedrawMenuCell, RedrawScrollbarCell, RedrawSpanContent, ScrollbarSlider, draw_all,
        make_scene, redraw_context, scrollbar_slider,
    };
    pub use super::window_border::test_hooks::make_pane_status;
}
