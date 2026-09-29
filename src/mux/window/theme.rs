use super::*;

pub unsafe fn window_pane_get_bg(pane: *mut Pane) -> i32 {
    let mut default_cell = Cell::default();
    let mut colour = window_pane_get_bg_control_client(pane);
    if colour == -1 {
        tty_default_colours(&raw mut default_cell, pane, ptr::null_mut());
        if default_cell
            .background
            .is_default_or_terminal()
        {
            colour = window_get_bg_client(pane);
        } else {
            colour = default_cell
                .background
                .into();
        }
    }
    colour
}

pub unsafe fn window_get_bg_client(pane: *mut Pane) -> i32 {
    let window = (&*pane).window();
    for client in server_clients!(snapshot) {
        if !(*client)
            .flags
            .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
            && !((*client)
                .session()
                .is_null()
                || session_has((*client).session(), window) == 0)
            && let Some(background) = (*client)
                .tty
                .bg
        {
            return background.into();
        }
    }
    -1
}

pub unsafe fn window_pane_get_bg_control_client(pane: *mut Pane) -> i32 {
    let Some(control_background) = (*pane).control_bg else {
        return -1;
    };
    for client in server_clients!(snapshot) {
        if (*client)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            return control_background.into();
        }
    }
    -1
}

pub unsafe fn window_pane_get_fg(pane: *mut Pane) -> i32 {
    let window = (&*pane).window();
    for client in server_clients!(snapshot) {
        if !(*client)
            .flags
            .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
            && !((*client)
                .session()
                .is_null()
                || session_has((*client).session(), window) == 0)
            && let Some(foreground) = (*client)
                .tty
                .fg
        {
            return foreground.into();
        }
    }
    -1
}

pub unsafe fn window_pane_get_fg_control_client(pane: *mut Pane) -> i32 {
    let Some(control_foreground) = (*pane).control_fg else {
        return -1;
    };
    for client in server_clients!(snapshot) {
        if (*client)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            return control_foreground.into();
        }
    }
    -1
}

pub unsafe fn window_pane_get_theme(pane: *mut Pane) -> ClientTheme {
    if pane.is_null() {
        return ClientTheme::THEME_UNKNOWN;
    }
    let window = (&*pane).window();
    let mut found_light = false;
    let mut found_dark = false;
    for client in server_clients!(snapshot) {
        if !(*client)
            .flags
            .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
            && !((*client)
                .session()
                .is_null()
                || session_has((*client).session(), window) == 0)
        {
            match (*client).theme {
                ClientTheme::THEME_LIGHT => found_light = true,
                ClientTheme::THEME_DARK => found_dark = true,
                ClientTheme::THEME_UNKNOWN | _ => {}
            }
        }
    }
    if found_dark && !found_light {
        return ClientTheme::THEME_DARK;
    }
    if found_light && !found_dark {
        return ClientTheme::THEME_LIGHT;
    }
    match Colour::try_from(window_pane_get_bg(pane)) {
        Ok(background) => background.background_theme(),
        Err(_) => ClientTheme::THEME_UNKNOWN,
    }
}

pub unsafe fn window_pane_send_theme_update(pane: *mut Pane) {
    if pane.is_null() || window_pane_exited(pane) != 0 {
        return;
    }
    if !(*pane)
        .flags
        .contains(PaneFlags::THEMECHANGED)
    {
        return;
    }
    let screen = &*(&*pane).screen();
    if !screen
        .mode
        .contains(ScreenMode::THEME_UPDATES)
    {
        return;
    }
    let theme = window_pane_get_theme(pane);
    if theme == (*pane).last_theme {
        return;
    }
    (*pane).last_theme = theme;
    (*pane)
        .flags
        .remove(PaneFlags::THEMECHANGED);
    let pane_id = (*pane)
        .id
        .get();
    match theme {
        ClientTheme::THEME_LIGHT => {
            crate::log_debug!("window_pane_send_theme_update: %{pane_id} light theme");
            window_pane_write(pane, b"\x1B[?997;2n");
        }
        ClientTheme::THEME_DARK => {
            crate::log_debug!("window_pane_send_theme_update: %{pane_id} dark theme");
            window_pane_write(pane, b"\x1B[?997;1n");
        }
        ClientTheme::THEME_UNKNOWN => {
            crate::log_debug!("window_pane_send_theme_update: %{pane_id} unknown theme");
        }
        _ => {}
    }
}
