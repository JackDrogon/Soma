use super::*;

pub unsafe fn server_client_update_theme_colours(client: *mut Client) {
    if client.is_null() {
        return;
    }
    let core = (*client)
        .core_handle
        .expect("client missing core handle");
    let option = option_number(core.state(), OptionOwner::Global, b"theme");
    if option == 1 {
        for theme_colour in ThemeColour::ALL {
            (*client).theme_colours[theme_colour.index()] = Colour::Basic(theme_colour.terminal_colour());
        }
        return;
    }
    let mut ft = FormatTree::new_no_jobs(core, client, None, FORMAT_NONE, FORMAT_NOJOBS);
    ft.defaults(client, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    let mut theme = (*client).theme;
    if theme == ClientTheme::THEME_UNKNOWN {
        theme = (*client)
            .tty
            .bg
            .map_or(ClientTheme::THEME_UNKNOWN, Colour::background_theme);
    }
    if option == 2 {
        theme = ClientTheme::THEME_LIGHT;
    } else if option == 3 {
        theme = ClientTheme::THEME_DARK;
    }
    for theme_colour in ThemeColour::ALL {
        (*client).theme_colours[theme_colour.index()] = Colour::Default;
        let option_name = theme_colour
            .option_name(theme)
            .to_bytes();
        let value = option_string(core.state(), OptionOwner::Global, option_name);
        let tree = &mut *ft;
        let expanded = tree.expand(&value);
        let colour = Colour::try_from(expanded.as_slice());
        // A theme colour cannot be defined as another theme colour.
        if let Ok(colour) = colour
            && !matches!(colour, Colour::Theme(_))
        {
            (*client).theme_colours[theme_colour.index()] = colour;
        }
    }
}

pub(super) unsafe fn server_client_set_title(client_pointer: *mut Client) {
    let session = &mut *(*client_pointer).session();
    let (core, _) = server_client_core(&*client_pointer);
    let owner = session.option_owner();
    let template = option_string(core.state(), owner, b"set-titles-string");
    let mut ft = FormatTree::new(core, client_pointer, None, FORMAT_NONE, 0);
    ft.defaults(client_pointer, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    let expanded = ft.expand_time(&template);
    let title = BString::from(c_string_bytes(&expanded));
    if (*client_pointer)
        .title
        .as_ref()
        .map(|title| title.as_slice())
        != Some(title.as_slice())
    {
        let title = (*client_pointer)
            .title
            .insert(title);
        let title = build_c_string_or_fatal(|writer| writer.bytes(title));
        tty_set_title(&raw mut (*client_pointer).tty, title.as_ptr());
    }
}
pub(super) unsafe fn server_client_set_path(c: *mut Client) {
    let session = &*(*c).session();
    let current_winlink_pointer = session.current();
    if current_winlink_pointer.is_null() {
        return;
    }
    let current_winlink = &*current_winlink_pointer;
    let window = &*current_winlink.window();
    let active_pointer = window.active();
    if active_pointer.is_null() {
        return;
    }
    let active_pane = &*active_pointer;
    let path = active_pane
        .base
        .path
        .as_deref()
        .map_or(b"".as_slice(), |path| path.as_slice());
    if (*c)
        .path
        .as_ref()
        .map(|path| path.as_slice())
        != Some(path)
    {
        let path = (*c)
            .path
            .insert(BString::from(path));
        let path = build_c_string_or_fatal(|value| value.bytes(path));
        tty_set_path(&raw mut (*c).tty, path.as_ptr());
    }
}
pub(super) unsafe fn server_client_set_progress_bar(c: *mut Client) {
    let session = &*(*c).session();
    let current_winlink_pointer = session.current();
    if current_winlink_pointer.is_null() {
        return;
    }
    let current_winlink = &*current_winlink_pointer;
    let window = &*current_winlink.window();
    let active_pointer = window.active();
    if active_pointer.is_null() {
        return;
    }
    let pane_progress = (*active_pointer)
        .base
        .progress_bar;
    if pane_progress
        .state
        .0
        == (*c)
            .progress_bar
            .state
            .0
        && pane_progress.progress
            == (*c)
                .progress_bar
                .progress
    {
        return;
    }
    (*c).progress_bar = pane_progress;
    tty_set_progress_bar(&raw mut (*c).tty, &raw mut (*c).progress_bar);
}
pub(super) unsafe fn server_client_report_theme(client_pointer: *mut Client, theme: ClientTheme) {
    let old_theme = (*client_pointer).theme;
    if theme == ClientTheme::THEME_LIGHT {
        (*client_pointer).theme = ClientTheme::THEME_LIGHT;
        events_fire(Notification::ClientLightTheme(NotificationData::for_client(&mut *client_pointer)));
    } else {
        (*client_pointer).theme = ClientTheme::THEME_DARK;
        events_fire(Notification::ClientDarkTheme(NotificationData::for_client(&mut *client_pointer)));
    }
    if (*client_pointer).theme != old_theme {
        server_client_update_theme_colours(client_pointer);
        if (*client_pointer)
            .tty
            .flags
            .contains(TtyFlags::OPENED)
        {
            tty_invalidate(&raw mut (*client_pointer).tty);
        }
        server_redraw_client(client_pointer);
    }
    tty_repeat_requests(&raw mut (*client_pointer).tty, 1);
}
