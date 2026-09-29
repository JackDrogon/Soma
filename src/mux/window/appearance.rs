use super::*;

impl Pane {
    pub(super) fn palette(&self, colour: Colour) -> Option<Colour> {
        self.palette
            .get(colour)
    }
}

/// Returns the user-visible flags for a linked window.
pub unsafe fn window_printable_flags(winlink_pointer: *mut WinLink, escape: i32) -> BString {
    let winlink = &*winlink_pointer;
    let session = &*winlink.session();
    let mut flags = Vec::with_capacity(9);
    if winlink.flags & WINLINK_ACTIVITY != 0 {
        flags.push(b'#');
        if escape != 0 {
            flags.push(b'#');
        }
    }
    if winlink.flags & WINLINK_BELL != 0 {
        flags.push(b'!');
    }
    if winlink.flags & WINLINK_SILENCE != 0 {
        flags.push(b'~');
    }
    if winlink_pointer == session.current() {
        flags.push(b'*');
    }
    if winlink_pointer == session.last_link() {
        flags.push(b'-');
    }
    if server_check_marked() != 0 && winlink_pointer == marked_pane_state().winlink() {
        flags.push(b'M');
    }
    let window = &*winlink.window();
    if !window
        .modal()
        .is_null()
    {
        flags.push(b'O');
    }
    if window.flags & WINDOW_ZOOMED != 0 {
        flags.push(b'Z');
    }
    flags.into()
}

/// Returns the user-visible flags for a pane.
pub unsafe fn window_pane_printable_flags(pane_pointer: *mut Pane) -> BString {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let mut flags = Vec::with_capacity(6);
    if pane_pointer == window.active() {
        flags.push(b'*');
    }
    if pane_pointer == window_pane_last_first(window_pointer) {
        flags.push(b'-');
    }
    if pane
        .flags
        .contains(PaneFlags::ZOOMED)
    {
        flags.push(b'Z');
    }
    if window_pane_is_floating(pane_pointer) != 0 {
        flags.push(b'F');
    }
    if pane
        .flags
        .contains(PaneFlags::FLOATOVERZOOM)
    {
        flags.push(b'A');
    }
    if pane_pointer == window.modal() {
        flags.push(b'O');
    }
    flags.into()
}

pub unsafe fn window_pane_is_visible(pane_pointer: *mut Pane) -> i32 {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    if window.flags & WINDOW_ZOOMED == 0 {
        return 1;
    }
    pane.layout_cell()
        .is_some() as i32
}

pub unsafe fn window_pane_exited(pane_pointer: *mut Pane) -> i32 {
    (window_pane_fd(pane_pointer).is_none()
        || (*pane_pointer)
            .flags
            .contains(PaneFlags::EXITED)) as i32
}

pub unsafe fn window_pane_default_cursor(pane: *mut Pane) {
    let pane = &mut *pane;
    let view = pane
        .model()
        .state()
        .options(OptionOwner::Pane(pane.model_key()));
    (&mut *pane.screen()).set_default_cursor(view);
}

/// Copies the matching border range so a later redraw cannot invalidate it.
pub unsafe fn window_pane_status_get_range(pane: *mut Pane, column: u32, row: u32) -> Option<StyleRange> {
    if pane.is_null() {
        return None;
    }
    let ranges = &(*pane)
        .border_status_line
        .ranges;
    let pane_status = window_pane_get_pane_status(pane);
    let status_row = match pane_status {
        PANE_STATUS_TOP => ((*pane).yoff - 1) as u32,
        PANE_STATUS_BOTTOM => ((*pane).yoff + (*pane).sy as i32) as u32,
        _ => 0,
    };
    if pane_status == PANE_STATUS_OFF || status_row != row {
        return None;
    }
    let range_column = column
        .wrapping_sub((*pane).xoff as u32)
        .wrapping_sub(2);
    ranges
        .get_range(range_column)
        .copied()
}

pub unsafe fn window_get_pane_lines(window: *mut Window) -> PaneBorderLines {
    let window = &*window;
    PaneBorderLines(option_number(
        window
            .model()
            .state(),
        window.option_owner(),
        b"pane-border-lines",
    ) as u32)
}

pub unsafe fn window_pane_get_pane_lines(pane: *mut Pane) -> PaneBorderLines {
    let pane_ref = &*pane;
    let owner = if window_pane_is_floating(pane) == 0 {
        OptionOwner::Window(
            pane_ref
                .window_key()
                .expect("registered pane has no parent window"),
        )
    } else {
        OptionOwner::Pane(pane_ref.model_key())
    };
    PaneBorderLines(option_number(
        pane_ref
            .model()
            .state(),
        owner,
        b"pane-border-lines",
    ) as u32)
}

pub unsafe fn window_get_pane_status(window: *mut Window) -> i32 {
    let window = &*window;
    let status = option_number(
        window
            .model()
            .state(),
        window.option_owner(),
        b"pane-border-status",
    ) as i32;
    if status == PANE_STATUS_TOP_FLOATING || status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_OFF;
    }
    status
}

pub unsafe fn window_pane_get_pane_status(pane: *mut Pane) -> i32 {
    let pane_ref = &*pane;
    let mode_hides_status = match pane_ref.current_mode_descriptor() {
        Some(descriptor) => descriptor.flags & WINDOW_MODE_HIDE_PANE_STATUS != 0,
        None => false,
    };
    if mode_hides_status
        && pane_ref
            .flags
            .contains(PaneFlags::ZOOMED)
    {
        return PANE_STATUS_OFF;
    }
    if window_pane_is_floating(pane) == 0 {
        return window_get_pane_status(pane_ref.window());
    }
    if window_pane_get_pane_lines(pane).0 == PaneBorderLines::PANE_LINES_NONE.0 {
        return PANE_STATUS_OFF;
    }
    let status = option_number(
        pane_ref
            .model()
            .state(),
        OptionOwner::Pane(pane_ref.model_key()),
        b"pane-border-status",
    ) as i32;
    if status == PANE_STATUS_TOP_FLOATING {
        return PANE_STATUS_TOP;
    }
    if status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_BOTTOM;
    }
    status
}

pub unsafe fn window_pane_is_floating(pane: *mut Pane) -> i32 {
    let pane = &*pane;
    let Some(layout_cell) = pane.layout_cell() else {
        return 0;
    };
    (&*pane.window())
        .layout
        .is_floating(layout_cell) as i32
}
