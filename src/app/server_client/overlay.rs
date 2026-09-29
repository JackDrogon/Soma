use super::*;

impl Client {
    pub(crate) fn has_overlay(&self) -> bool {
        self.overlay
            .is_some()
    }

    pub(crate) fn overlay_checks_content(&self) -> bool {
        let Some(overlay) = &self.overlay else {
            return false;
        };
        overlay.checks_content()
    }

    pub(crate) fn overlay_pointer(&mut self) -> Option<*mut PopupState> {
        match self
            .overlay
            .as_deref_mut()
        {
            Some(overlay) => Some(ptr::from_mut(overlay)),
            None => None,
        }
    }
}

pub unsafe fn server_client_set_overlay(client: *mut Client, delay: u32, overlay: Box<PopupState>) {
    let (core, client_key) = server_client_core(&*client);
    let owner = DeadlineOwner::Client(client_key);
    if (&*client).has_overlay() {
        server_client_clear_overlay(client);
    }
    core.disarm(owner, DeadlineKind::ClientOverlay);
    if delay != 0 {
        core.try_arm(
            owner,
            DeadlineKind::ClientOverlay,
            (*client)
                .overlay_deadline_order
                .expect("client missing overlay deadline order"),
            Instant::now() + Duration::from_millis(u64::from(delay)),
        )
        .unwrap_or_else(|_| crate::fatalx!("client overlay deadline registration failed"));
    }
    (*client).overlay = Some(overlay);
    let client_ref = &*client;
    let session = &*client_ref.session();
    let current_winlink = &*session.current();
    window_update_focus(current_winlink.window());
    server_redraw_client(client);
}
pub unsafe fn server_client_clear_overlay(client: *mut Client) {
    if !(&*client).has_overlay() {
        return;
    }
    let (core, client_key) = server_client_core(&*client);
    core.disarm(DeadlineOwner::Client(client_key), DeadlineKind::ClientOverlay);
    let overlay = (&mut *client)
        .overlay
        .take()
        .expect("client overlay disappeared while clearing");
    overlay.close();
    (*client)
        .tty
        .flags &= !(TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
    if !(*client)
        .session()
        .is_null()
    {
        let client_ref = &*client;
        let session = &*client_ref.session();
        let current_winlink = &*session.current();
        window_update_focus(current_winlink.window());
    }
    server_redraw_client(client);
}

pub(crate) unsafe fn server_client_draw_overlay(client_pointer: *mut Client) {
    let Some(overlay_pointer) = (&mut *client_pointer).overlay_pointer() else {
        return;
    };
    PopupState::draw(client_pointer, overlay_pointer);
}

pub(super) unsafe fn server_client_overlay_screen(
    client_pointer: *mut Client,
    cursor_x: *mut u32,
    cursor_y: *mut u32,
) -> *mut Screen {
    let overlay_pointer = (&mut *client_pointer)
        .overlay_pointer()
        .expect("client overlay disappeared while reading its screen");
    let overlay = &mut *overlay_pointer;
    overlay.screen_with_cursor(&mut *cursor_x, &mut *cursor_y)
}
