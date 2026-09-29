use super::*;

/// The default cell with the pane palette's default colours.
fn tty_window_default_style(pane: &Pane) -> Cell {
    Cell {
        foreground: pane
            .palette
            .foreground,
        background: pane
            .palette
            .background,
        ..grid_default_cell
    }
}

/// Recomputes the pane's cached `window-style` and `window-active-style`.
unsafe fn tty_style_changed(wp: *mut Pane) {
    let pane = &*wp;
    let options = pane
        .model()
        .state()
        .options(OptionOwner::Pane(pane.model_key()));
    crate::log_debug!(
        "%{}: style changed",
        (*wp)
            .id
            .get()
    );
    (*wp)
        .flags
        .remove(crate::mux::window::PaneFlags::STYLECHANGED);
    let mut ft = FormatTree::new_no_jobs(
        (*wp).model(),
        ptr::null_mut(),
        None,
        (FORMAT_PANE
            | (*wp)
                .id
                .get()) as i32,
        FORMAT_NOJOBS,
    );
    ft.defaults(ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), wp);
    let formats = ptr::from_mut(&mut *ft);
    (*wp).cached_active_gc = tty_window_default_style(&*wp);
    let active_style = style_add(&mut (*wp).cached_active_gc, options, c"window-active-style".as_ptr(), formats);
    (*wp).cached_active_dim = active_style.dim;
    (*wp).cached_gc = tty_window_default_style(&*wp);
    let style = style_add(&mut (*wp).cached_gc, options, c"window-style".as_ptr(), formats);
    (*wp).cached_dim = style.dim;
}

/// Fills `gc` with the pane's default colours from its window style (the
/// active style for the active pane where it sets one), and `dim` (unless
/// null) with how much the style dims.
pub unsafe fn tty_default_colours(gc: *mut Cell, wp: *mut Pane, dim: *mut u32) {
    if (*wp)
        .flags
        .contains(crate::mux::window::PaneFlags::STYLECHANGED)
    {
        tty_style_changed(wp);
    }
    let pane = &*wp;
    let window = &*pane.window();
    let active = wp == window.active();
    let cell = &mut *gc;
    *cell = grid_default_cell;
    cell.foreground = if active
        && pane
            .cached_active_gc
            .foreground
            != Colour::Default
    {
        pane.cached_active_gc
            .foreground
    } else {
        pane.cached_gc
            .foreground
    };
    cell.background = if active
        && pane
            .cached_active_gc
            .background
            != Colour::Default
    {
        pane.cached_active_gc
            .background
    } else {
        pane.cached_gc
            .background
    };
    if !dim.is_null() {
        *dim = if active {
            pane.cached_active_dim
        } else {
            pane.cached_dim
        };
    }
}
