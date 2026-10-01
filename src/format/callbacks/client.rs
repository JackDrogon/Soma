use super::*;

fn client_flag(tree: &FormatTree, flag: crate::app::server_client::ClientFlags) -> Option<BString> {
    number_value(tree.with_target_client(|client| {
        client
            .flags
            .intersects(flag)
    })? as u8)
}

pub(super) fn format_cb_window_bigger(tree: &mut FormatTree) -> Option<BString> {
    let (bigger, _) = tree.with_target_client(|client| {
        client
            .tty
            .window_view()
    })?;
    Some(bool_value(bigger))
}
pub(super) fn format_cb_window_offset_x(tree: &mut FormatTree) -> Option<BString> {
    let (bigger, view) = tree.with_target_client(|client| {
        client
            .tty
            .window_view()
    })?;
    if !bigger {
        return None;
    }
    number_value(
        view.origin
            .x,
    )
}
pub(super) fn format_cb_window_offset_y(tree: &mut FormatTree) -> Option<BString> {
    let (bigger, view) = tree.with_target_client(|client| {
        client
            .tty
            .window_view()
    })?;
    if !bigger {
        return None;
    }
    number_value(
        view.origin
            .y,
    )
}

pub(super) fn format_cb_client_cell_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        if !client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        number_value(
            client
                .tty
                .ypixel,
        )
    })?
}
pub(super) fn format_cb_client_cell_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        if !client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        number_value(
            client
                .tty
                .xpixel,
        )
    })?
}
pub(super) fn format_cb_client_colours(ft: &mut FormatTree) -> Option<BString> {
    ft.with_target_client(|client| {
        let mut colours: u32;
        if !client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        let term = client
            .tty
            .term();
        if term
            .flags
            .contains(TermFlags::RGB_COLOURS)
        {
            colours = 16777216 as i32 as u32;
        } else if term
            .flags
            .contains(TermFlags::COLOURS_256)
        {
            colours = 256 as u32;
        } else {
            colours = term.number(TtyCode::TTYC_COLORS) as u32;
            if colours < 8 as u32 {
                colours = 2 as u32;
            } else if colours < 16 as u32 {
                colours = 8 as u32;
            } else {
                colours = 16 as u32;
            }
        }
        return number_value(colours);
    })?
}
pub(super) fn format_cb_client_control_mode(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, crate::app::server_client::ClientFlags::CONTROL)
}

pub(super) fn format_cb_client_discarded(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| number_value(client.discarded))?
}

pub(super) fn format_cb_client_flags(ft: &mut FormatTree) -> Option<BString> {
    ft.with_target_client(|client| literal_value(&server_client_get_flags(client)))
}
pub(super) fn format_cb_client_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        if !client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        number_value(
            client
                .tty
                .height,
        )
    })?
}
pub(super) fn format_cb_client_key_table(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let key_table = client
            .key_table_ref()
            .expect("active client has a key table");
        return Some(literal_value(
            key_table
                .table()
                .name(),
        ));
    })?
}

pub(super) fn format_cb_client_last_session(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_target_client(Client::last_session_key)??;
    tree.core()
        .with_registry(|registry| {
            let session = registry.session(key)?;
            if !registry
                .session_records()
                .is_alive(key)
            {
                return None;
            }
            Some(literal_value(&session.name))
        })
}
pub(super) fn format_cb_client_name(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| Some(literal_value(client.name())))?
}

pub(super) fn format_cb_client_pid(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        number_value(i64::from(
            client
                .pid
                .as_raw(),
        ))
    })?
}

pub(super) fn format_cb_client_prefix(tree: &mut FormatTree) -> Option<BString> {
    let (session, table) = tree.with_target_client(|client| {
        let key_table = client
            .key_table_ref()
            .expect("active client has a key table");
        (client.session_key(), key_table.clone())
    })?;
    let name = match session {
        Some(session) => tree
            .core()
            .options(OptionOwner::Session(session))
            .string(b"key-table"),
        None => BString::default(),
    };
    let name = if name.is_empty() {
        b"root".as_slice()
    } else {
        name.as_slice()
    };
    Some(bool_value(
        table
            .table()
            .name()
            != name,
    ))
}
pub(super) fn format_cb_client_readonly(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, crate::app::server_client::ClientFlags::READ_ONLY)
}

pub(super) fn format_cb_client_session(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_target_client(Client::session_key)?;
    tree.with_model(key, ModelRegistry::session, |session| literal_value(&session.name))
}
pub(super) fn format_cb_client_termfeatures(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        Some(
            tty_get_features(client.term_features)
                .into_bytes()
                .into(),
        )
    })?
}

pub(super) fn format_cb_client_termname(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let term_name = client
            .term_name
            .as_ref()
            .map_or(b"".as_slice(), |name| name.as_slice());
        return Some(literal_value(term_name));
    })?
}

pub(super) fn format_cb_client_termtype(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        let term_type = client
            .term_type
            .as_ref()
            .map_or(b"".as_slice(), |name| name.as_slice());
        return Some(literal_value(term_type));
    })?
}

pub(super) fn format_cb_client_tty(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| Some(literal_value(client.tty_name())))?
}

pub(super) fn format_cb_client_uid(tree: &mut FormatTree) -> Option<BString> {
    let peer_id = tree.with_target_client(Client::peer_id)??;
    let uid = tree
        .core()
        .server_state()
        .with_process(|process| proc_get_peer_uid(process, peer_id));
    if uid != u32::MAX {
        return number_value(i64::from(uid));
    }
    None
}
pub(super) fn format_cb_client_user(tree: &mut FormatTree) -> Option<BString> {
    let user_or_peer = tree.with_target_client(|client| match &client.user {
        Some(user) => Ok(literal_value(user)),
        None => Err(client.peer_id()),
    })?;
    let peer = match user_or_peer {
        Ok(user) => return Some(user),
        Err(peer) => peer?,
    };
    let uid = tree
        .core()
        .server_state()
        .with_process(|process| proc_get_peer_uid(process, peer));
    if uid == u32::MAX {
        return None;
    }
    let user = user_name(nix::unistd::Uid::from_raw(uid))?;
    tree.core()
        .with_registry_mut(|registry| {
            let client = registry.client_mut(tree.target_client_key()?)?;
            Some(literal_value(
                client
                    .user
                    .insert(user),
            ))
        })
}
pub(super) fn format_cb_client_utf8(tree: &mut FormatTree) -> Option<BString> {
    client_flag(tree, crate::app::server_client::ClientFlags::UTF8)
}

pub(super) fn format_cb_client_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| {
        number_value(
            client
                .tty
                .width,
        )
    })?
}

pub(super) fn format_cb_client_written(tree: &mut FormatTree) -> Option<BString> {
    tree.with_target_client(|client| number_value(client.written))?
}

pub(super) fn format_cb_client_theme(tree: &mut FormatTree) -> Option<BString> {
    match tree.with_target_client(|client| client.theme)? {
        crate::app::server_client::ClientTheme::THEME_DARK => {
            return Some(literal_value(b"dark"));
        }
        crate::app::server_client::ClientTheme::THEME_LIGHT => {
            return Some(literal_value(b"light"));
        }
        crate::app::server_client::ClientTheme::THEME_UNKNOWN => return None,
        _ => {}
    }
    return None;
}
pub(super) fn format_cb_client_activity(tree: &mut FormatTree) -> Option<i64> {
    tree.with_target_client(|client| {
        Some(
            client
                .activity_time
                .tv_sec as i64,
        )
    })?
}

pub(super) fn format_cb_client_created(tree: &mut FormatTree) -> Option<i64> {
    tree.with_target_client(|client| {
        Some(
            client
                .creation_time
                .tv_sec as i64,
        )
    })?
}

pub(super) fn format_cb_client_mode_format(_ft: &mut FormatTree) -> Option<BString> {
    Some(literal_value(
        window_client_mode
            .default_format?
            .to_bytes(),
    ))
}
