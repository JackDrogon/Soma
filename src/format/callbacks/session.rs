use super::*;
use crate::mux::model::SessionGroupKey;

const ALERT_MARKERS: [(i32, u8); 3] = [(WINLINK_ACTIVITY, b'#'), (WINLINK_BELL, b'!'), (WINLINK_SILENCE, b'~')];

fn target_group(tree: &FormatTree) -> Option<SessionGroupKey> {
    let session = tree.with_session(|session| session.key)??;
    tree.core()
        .with_registry(|registry| {
            registry
                .session_records()
                .group_for(session)
        })
}

fn target_links(tree: &FormatTree) -> Option<Vec<(i32, i32)>> {
    let key = tree.with_session(|session| session.key)??;
    Some(
        tree.core()
            .with_registry(|registry| {
                let session = registry
                    .session(key)
                    .expect("target session disappeared");
                session
                    .windows
                    .values()
                    .map(|key| {
                        let link = registry
                            .winlink(*key)
                            .expect("session link disappeared");
                        (link.idx, link.flags)
                    })
                    .collect()
            }),
    )
}

fn append_bounded_list(output: &mut Vec<u8>, bytes: &[u8]) {
    // Session index lists used a 1024-byte C buffer, including the terminator.
    let available = 1023 - output.len();
    output.extend_from_slice(
        &bytes[..bytes
            .len()
            .min(available)],
    );
}

pub(super) fn format_cb_session_attached_list(ft: &mut FormatTree) -> Option<BString> {
    let session = ft.with_session(|session| session.key)??;
    let mut buffer = Vec::new();
    ft.core()
        .with_registry(|registry| {
            for key in registry.client_keys() {
                let client = registry
                    .client(key)
                    .expect("active client disappeared");
                if client.session_key() == Some(session) {
                    if !buffer.is_empty() {
                        buffer.push(b',');
                    }
                    buffer.extend_from_slice(client.name());
                }
            }
        });
    return nonempty_value(&buffer);
}
pub(super) fn format_cb_session_alert(ft: &mut FormatTree) -> Option<BString> {
    let links = target_links(ft)?;
    let mut alerts = Vec::with_capacity(3);
    let mut alerted = 0;
    for (_, flags) in links {
        for (flag, byte) in ALERT_MARKERS {
            if !alerted & flags & flag != 0 {
                alerts.push(byte);
                alerted |= flag;
            }
        }
    }
    Some(literal_value(&alerts))
}
pub(super) fn format_cb_session_alerts(ft: &mut FormatTree) -> Option<BString> {
    let mut alerts = Vec::new();
    for (index, flags) in target_links(ft)? {
        if flags & WINLINK_ALERTFLAGS == 0 {
            continue;
        }
        if !alerts.is_empty() {
            append_bounded_list(&mut alerts, b",");
        }
        append_bounded_list(
            &mut alerts,
            index
                .to_string()
                .as_bytes(),
        );
        for (flag, byte) in ALERT_MARKERS {
            if flags & flag != 0 {
                append_bounded_list(&mut alerts, &[byte]);
            }
        }
    }
    Some(literal_value(&alerts))
}
pub(super) fn format_cb_session_stack(ft: &mut FormatTree) -> Option<BString> {
    let (current, last) = ft.with_session(|session| {
        (
            session.current_key(),
            session
                .lastw
                .clone(),
        )
    })?;
    let current = current.expect("target session has no current window");
    let mut result = Vec::new();
    ft.core()
        .with_registry(|registry| {
            for key in std::iter::once(current).chain(last) {
                let link = registry
                    .winlink(key)
                    .expect("session stack link disappeared");
                if !result.is_empty() {
                    append_bounded_list(&mut result, b",");
                }
                append_bounded_list(
                    &mut result,
                    link.idx
                        .to_string()
                        .as_bytes(),
                );
            }
        });
    Some(literal_value(&result))
}
pub(super) fn format_cb_session_group_list(ft: &mut FormatTree) -> Option<BString> {
    let group = target_group(ft)?;
    let mut buffer = Vec::new();
    ft.core()
        .with_registry(|registry| {
            let group = registry
                .group(group)
                .expect("target group disappeared");
            for key in group.session_keys() {
                let session = registry
                    .session(key)
                    .expect("group member disappeared");
                if !buffer.is_empty() {
                    buffer.push(b',');
                }
                buffer.extend_from_slice(&session.name);
            }
        });
    return nonempty_value(&buffer);
}
pub(super) fn format_cb_session_group_attached_list(ft: &mut FormatTree) -> Option<BString> {
    let group = target_group(ft)?;
    let mut buffer = Vec::new();
    ft.core()
        .with_registry(|registry| {
            let group = registry
                .group(group)
                .expect("target group disappeared");
            for key in registry.client_keys() {
                let client = registry
                    .client(key)
                    .expect("active client disappeared");
                let Some(session) = client.session_key() else {
                    continue;
                };
                if group
                    .sessions
                    .contains(&session)
                {
                    if !buffer.is_empty() {
                        buffer.push(b',');
                    }
                    buffer.extend_from_slice(client.name());
                }
            }
        });
    return nonempty_value(&buffer);
}
pub(super) fn format_cb_session_active(tree: &mut FormatTree) -> Option<BString> {
    let session = tree.with_session(|session| session.key)?;
    let attached = tree.with_target_client(Client::session_key)?;
    number_value((session == attached) as u8)
}
pub(super) fn format_cb_session_activity_flag(tree: &mut FormatTree) -> Option<BString> {
    if tree.with_session(|session| {
        session
            .windows
            .is_empty()
    })? {
        return None;
    }
    let flags = tree.with_winlink(|link| link.flags)?;
    number_value((flags & WINLINK_ACTIVITY != 0) as u8)
}
pub(super) fn format_cb_session_bell_flag(tree: &mut FormatTree) -> Option<BString> {
    let first = tree.with_session(|session| {
        session
            .windows
            .first_key_value()
            .map(|(_, key)| *key)
    })?;
    let flags = tree.with_model(first, ModelRegistry::winlink, |link| link.flags)?;
    number_value((flags & WINLINK_BELL != 0) as u8)
}
pub(super) fn format_cb_session_silence_flag(tree: &mut FormatTree) -> Option<BString> {
    if tree.with_session(|session| {
        session
            .windows
            .is_empty()
    })? {
        return None;
    }
    let flags = tree.with_winlink(|link| link.flags)?;
    number_value((flags & WINLINK_SILENCE != 0) as u8)
}
pub(super) fn format_cb_session_attached(tree: &mut FormatTree) -> Option<BString> {
    tree.with_session(|session| number_value(session.attached))?
}

pub(super) fn format_cb_session_format(tree: &mut FormatTree) -> Option<BString> {
    Some(bool_value(tree.target_kind() == FormatTargetKind::FORMAT_TYPE_SESSION))
}
pub(super) fn format_cb_session_group(ft: &mut FormatTree) -> Option<BString> {
    ft.with_model(target_group(ft), ModelRegistry::group, |group| literal_value(&group.name))
}
pub(super) fn format_cb_session_group_attached(ft: &mut FormatTree) -> Option<BString> {
    let key = target_group(ft)?;
    let count = ft
        .core()
        .with_registry(|registry| {
            registry
                .session_records()
                .group_attached_count(key)
        });
    number_value(count)
}
pub(super) fn format_cb_session_group_many_attached(ft: &mut FormatTree) -> Option<BString> {
    let key = target_group(ft)?;
    let count = ft
        .core()
        .with_registry(|registry| {
            registry
                .session_records()
                .group_attached_count(key)
        });
    number_value((count > 1) as u8)
}
pub(super) fn format_cb_session_group_size(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_model(target_group(ft), ModelRegistry::group, |group| group.len())?)
}
pub(super) fn format_cb_session_grouped(ft: &mut FormatTree) -> Option<BString> {
    ft.with_session(|_| ())?;
    number_value(target_group(ft).is_some() as u8)
}
pub(super) fn format_cb_session_id(tree: &mut FormatTree) -> Option<BString> {
    tree.with_session(|session| {
        id_value(
            '$',
            session
                .id
                .get(),
        )
    })?
}

pub(super) fn format_cb_session_many_attached(tree: &mut FormatTree) -> Option<BString> {
    tree.with_session(|session| {
        if session.attached > 1 as u32 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    })?
}

pub(super) fn format_cb_session_marked(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_session(|session| session.key)?;
    Some(bool_value(
        server_check_marked(tree.core()) != 0 && marked_pane_state(tree.core()).session_key() == key,
    ))
}
pub(super) fn format_cb_session_name(tree: &mut FormatTree) -> Option<BString> {
    tree.with_session(|session| Some(literal_value(&session.name)))?
}

pub(super) fn format_cb_session_path(tree: &mut FormatTree) -> Option<BString> {
    tree.with_session(|session| {
        session
            .cwd
            .as_ref()
            .map(|cwd| literal_value(cwd))
    })?
}

pub(super) fn format_cb_session_windows(tree: &mut FormatTree) -> Option<BString> {
    number_value(tree.with_session(|session| {
        session
            .windows
            .len()
    })?)
}
pub(super) fn format_cb_active_window_index(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_session(Session::current_key)?;
    number_value(tree.with_model(key, ModelRegistry::winlink, |link| link.idx)?)
}
pub(super) fn format_cb_last_window_index(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_session(|session| {
        session
            .windows
            .last_key_value()
            .map(|(_, key)| *key)
    })?;
    number_value(tree.with_model(key, ModelRegistry::winlink, |link| link.idx)?)
}
pub(super) fn format_cb_session_activity(tree: &mut FormatTree) -> Option<i64> {
    tree.with_session(|session| {
        Some(
            session
                .activity_time
                .tv_sec as i64,
        )
    })?
}

pub(super) fn format_cb_session_created(tree: &mut FormatTree) -> Option<i64> {
    tree.with_session(|session| {
        Some(
            session
                .creation_time
                .tv_sec as i64,
        )
    })?
}

pub(super) fn format_cb_session_last_attached(tree: &mut FormatTree) -> Option<i64> {
    tree.with_session(|session| {
        Some(
            session
                .last_attached_time
                .tv_sec as i64,
        )
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_lists_keep_the_c_buffer_limit_and_partial_last_item() {
        let mut output = vec![b'x'; 1022];
        append_bounded_list(&mut output, b"12");
        append_bounded_list(&mut output, b",3#");
        assert_eq!(output.len(), 1023);
        assert_eq!(output[1022], b'1');
    }

    #[test]
    fn bounded_lists_preserve_bytes_and_empty_appends() {
        let mut output = Vec::new();
        append_bounded_list(&mut output, b"");
        append_bounded_list(&mut output, b"\xff,1");
        assert_eq!(output, b"\xff,1");
    }
}
