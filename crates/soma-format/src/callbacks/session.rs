use std::iter;

use bstr::BString;
use soma_client::client::Client;
use soma_kernel::model_key::SessionGroupKey;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::session::session::Session;
use soma_mux::window::flags::WinLinkFlags;
use soma_mux::window::win_link::WinLink;

use crate::format_tree::{FormatTargetKind, FormatTree};
use crate::value::{bool_value, id_value, literal_value, nonempty_value, number_value};

/// tmux's activity, bell and silence markers in the order appended within each alerted winlink.
const ALERT_MARKERS: [(WinLinkFlags, u8); 3] =
    [(WinLinkFlags::ACTIVITY, b'#'), (WinLinkFlags::BELL, b'!'), (WinLinkFlags::SILENCE, b'~')];

/// Resolves the target session's group identity without retaining a registry borrow.
/// Returns `None` without a registered target session or when it is ungrouped.
fn target_group(tree: &FormatTree<'_>) -> Option<SessionGroupKey> {
    let session = tree.with_session(Session::key)??;
    tree.borrow()
        .with_registry(|registry| {
            registry
                .session_records()
                .group_for(session)
        })
}

/// Snapshots a registered target session's winlink indexes and alert flags in ascending index order.
/// Returns `None` without that session; releases the registry borrow before list construction.
fn target_links(tree: &FormatTree<'_>) -> Option<Vec<(i32, WinLinkFlags)>> {
    let key = tree.with_session(Session::key)??;
    Some(
        tree.borrow()
            .with_registry(|registry| {
                let session = registry
                    .session(key)
                    .expect("target session disappeared");
                session
                    .windows()
                    .values()
                    .map(|key| {
                        let link = registry
                            .winlink(*key)
                            .expect("session link disappeared");
                        (link.index(), link.flags())
                    })
                    .collect()
            }),
    )
}

/// Appends as many bytes as fit in tmux's 1023-byte list payload, allowing a partial final item.
/// The caller must keep `output` within that bound; the C buffer's remaining byte held its terminator.
fn append_bounded_list(output: &mut Vec<u8>, bytes: &[u8]) {
    // Session index lists used a 1024-byte C buffer, including the terminator.
    let available = 1023 - output.len();
    output.extend_from_slice(
        &bytes[..bytes
            .len()
            .min(available)],
    );
}

/// Port of `format_cb_session_attached_list()`; produces `#{session_attached_list}` as comma-joined client names.
/// Preserves client iteration order; returns `None` without a registered session or when the joined list is empty.
pub(super) fn format_cb_session_attached_list(ft: &mut FormatTree<'_>) -> Option<BString> {
    let session = ft.with_session(Session::key)??;
    let mut buffer = Vec::new();
    ft.borrow()
        .with_clients(|clients| {
            for key in clients.client_keys() {
                let client = clients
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
    nonempty_value(&buffer)
}
/// Port of `format_cb_session_alert()`; produces `#{session_alert}` with each of `#`, `!`, `~` at most once.
/// Preserves first encounter in winlink-index order; no alerts yields an empty value, no session yields `None`.
pub(super) fn format_cb_session_alert(ft: &mut FormatTree<'_>) -> Option<BString> {
    let links = target_links(ft)?;
    let mut alerts = Vec::with_capacity(3);
    let mut alerted = WinLinkFlags::empty();
    for (_, flags) in links {
        for (flag, byte) in ALERT_MARKERS {
            if (!alerted & flags).intersects(flag) {
                alerts.push(byte);
                alerted |= flag;
            }
        }
    }
    Some(literal_value(&alerts))
}
/// Port of `format_cb_session_alerts()`; produces `#{session_alerts}` as ascending indexes with `#`, `!`, `~` flags.
/// Comma-joins and truncates to 1023 bytes; no alerts yields an empty value, no session yields `None`.
pub(super) fn format_cb_session_alerts(ft: &mut FormatTree<'_>) -> Option<BString> {
    let mut alerts = Vec::new();
    for (index, flags) in target_links(ft)? {
        if !flags.intersects(WinLinkFlags::ALERTS) {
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
            if flags.intersects(flag) {
                append_bounded_list(&mut alerts, &[byte]);
            }
        }
    }
    Some(literal_value(&alerts))
}
/// Port of `format_cb_session_stack()`; produces `#{session_stack}` as current then last-used window indexes.
/// Requires a current window; comma-joins up to 1023 bytes and returns `None` without a target session.
pub(super) fn format_cb_session_stack(ft: &mut FormatTree<'_>) -> Option<BString> {
    let (current, last) = ft.with_session(|session| {
        (
            session.current_key(),
            session
                .last_windows()
                .clone(),
        )
    })?;
    let current = current.expect("target session has no current window");
    let mut result = Vec::new();
    ft.borrow()
        .with_registry(|registry| {
            for key in iter::once(current).chain(last) {
                let link = registry
                    .winlink(key)
                    .expect("session stack link disappeared");
                if !result.is_empty() {
                    append_bounded_list(&mut result, b",");
                }
                append_bounded_list(
                    &mut result,
                    link.index()
                        .to_string()
                        .as_bytes(),
                );
            }
        });
    Some(literal_value(&result))
}
/// Port of `format_cb_session_group_list()`; produces `#{session_group_list}` as comma-joined member names.
/// Preserves group member order; returns `None` without a grouped session or when the joined list is empty.
pub(super) fn format_cb_session_group_list(ft: &mut FormatTree<'_>) -> Option<BString> {
    let group = target_group(ft)?;
    let mut buffer = Vec::new();
    ft.borrow()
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
                buffer.extend_from_slice(session.name());
            }
        });
    nonempty_value(&buffer)
}
/// Port of `format_cb_session_group_attached_list()`; produces `#{session_group_attached_list}` as client names.
/// Comma-joins clients attached to group members; returns `None` without a group or when the joined list is empty.
pub(super) fn format_cb_session_group_attached_list(ft: &mut FormatTree<'_>) -> Option<BString> {
    let group = target_group(ft)?;
    let mut buffer = Vec::new();
    ft.borrow()
        .with_registry_and_clients(|models, clients| {
            let group = models
                .group(group)
                .expect("target group disappeared");
            for key in clients.client_keys() {
                let client = clients
                    .client(key)
                    .expect("active client disappeared");
                let Some(session) = client.session_key() else {
                    continue;
                };
                if group
                    .session_keys()
                    .any(|member| member == session)
                {
                    if !buffer.is_empty() {
                        buffer.push(b',');
                    }
                    buffer.extend_from_slice(client.name());
                }
            }
        });
    nonempty_value(&buffer)
}
/// Port of `format_cb_session_active()`; produces `#{session_active}` as `1` for the client's session, else `0`.
/// Returns `None` without a target session or target client.
pub(super) fn format_cb_session_active(tree: &mut FormatTree<'_>) -> Option<BString> {
    let session = tree.with_session(Session::key)?;
    let attached = tree.with_target_client(Client::session_key)?;
    number_value((session == attached) as u8)
}
/// Reads an alert across all target-session winlinks, independently of the selected window.
/// An empty session has no alerts; a missing target session has no value.
fn session_alert_flag(tree: &FormatTree<'_>, flag: WinLinkFlags) -> Option<BString> {
    let links = target_links(tree)?;
    Some(bool_value(
        links
            .iter()
            .any(|(_, flags)| flags.intersects(flag)),
    ))
}

/// Port of `format_cb_session_activity_flag()`; true if any session window has activity.
pub(super) fn format_cb_session_activity_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    session_alert_flag(tree, WinLinkFlags::ACTIVITY)
}
/// Port of `format_cb_session_bell_flag()`; true if any session window has a bell.
pub(super) fn format_cb_session_bell_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    session_alert_flag(tree, WinLinkFlags::BELL)
}
/// Port of `format_cb_session_silence_flag()`; true if any session window has silence.
pub(super) fn format_cb_session_silence_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    session_alert_flag(tree, WinLinkFlags::SILENCE)
}
/// Port of `format_cb_session_attached()`; produces `#{session_attached}` as the attached client count.
/// Returns `None` without a target session; an unattached session produces `0`.
pub(super) fn format_cb_session_attached(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_session(|session| number_value(session.attached()))?
}

/// Port of `format_cb_session_format()`; produces `#{session_format}` as `1` for a session-format context, else `0`.
/// Needs no target session; an unknown target kind still produces `0`.
pub(super) fn format_cb_session_format(tree: &mut FormatTree<'_>) -> Option<BString> {
    Some(bool_value(tree.target_kind() == FormatTargetKind::Session))
}
/// Port of `format_cb_session_group()`; produces `#{session_group}` as the target session group's name.
/// Returns `None` without a grouped target session.
pub(super) fn format_cb_session_group(ft: &mut FormatTree<'_>) -> Option<BString> {
    ft.with_model(target_group(ft), ModelRegistry::group, |group| literal_value(group.name()))
}
/// Port of `format_cb_session_group_attached()`; produces `#{session_group_attached}` as attached clients summed.
/// Counts across all group members; returns `None` without a grouped target session, or `0` if none are attached.
pub(super) fn format_cb_session_group_attached(ft: &mut FormatTree<'_>) -> Option<BString> {
    let key = target_group(ft)?;
    let count = ft
        .borrow()
        .with_registry(|registry| {
            registry
                .session_records()
                .group_attached_count(key)
        });
    number_value(count)
}
/// Port of `format_cb_session_group_many_attached()`; produces `#{session_group_many_attached}` as `0` or `1`.
/// Tests whether the group's summed client count exceeds one; returns `None` without a grouped target session.
pub(super) fn format_cb_session_group_many_attached(ft: &mut FormatTree<'_>) -> Option<BString> {
    let key = target_group(ft)?;
    let count = ft
        .borrow()
        .with_registry(|registry| {
            registry
                .session_records()
                .group_attached_count(key)
        });
    number_value((count > 1) as u8)
}
/// Port of `format_cb_session_group_size()`; produces `#{session_group_size}` as the number of member sessions.
/// Returns `None` without a grouped target session.
pub(super) fn format_cb_session_group_size(ft: &mut FormatTree<'_>) -> Option<BString> {
    number_value(ft.with_model(target_group(ft), ModelRegistry::group, |group| group.len())?)
}
/// Port of `format_cb_session_grouped()`; produces `#{session_grouped}` as `1` for group membership, else `0`.
/// Returns `None` without a target session.
pub(super) fn format_cb_session_grouped(ft: &mut FormatTree<'_>) -> Option<BString> {
    ft.with_session(|_| ())?;
    number_value(target_group(ft).is_some() as u8)
}
/// Port of `format_cb_session_id()`; produces `#{session_id}` as the `$`-prefixed public session ID.
/// Returns `None` without a target session.
pub(super) fn format_cb_session_id(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_session(|session| {
        id_value(
            '$',
            session
                .id()
                .get(),
        )
    })?
}

/// Port of `format_cb_session_many_attached()`; produces `#{session_many_attached}` as `1` for multiple clients.
/// Otherwise produces `0`; returns `None` without a target session.
pub(super) fn format_cb_session_many_attached(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_session(|session| Some(bool_value(session.attached() > 1)))?
}

/// Port of `format_cb_session_marked()`; produces `#{session_marked}` as `1` for the valid mark's session, else `0`.
/// Returns `None` without a target session.
pub(super) fn format_cb_session_marked(tree: &mut FormatTree<'_>) -> Option<BString> {
    let key = tree.with_session(Session::key)?;
    let borrow = tree.borrow();
    let marked = borrow
        .mux()
        .mux()
        .marked();
    Some(bool_value(
        borrow
            .mux()
            .mux()
            .has_valid_mark()
            && marked.session_key() == key,
    ))
}
/// Port of `format_cb_session_name()`; produces `#{session_name}` as the session's raw name bytes.
/// Returns `None` without a target session.
pub(super) fn format_cb_session_name(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_session(|session| Some(literal_value(session.name())))?
}

/// Port of `format_cb_session_path()`; produces `#{session_path}` as the session's stored working directory.
/// Returns `None` without a target session or stored directory.
pub(super) fn format_cb_session_path(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_session(|session| {
        session
            .cwd()
            .map(|cwd| literal_value(cwd))
    })?
}

/// Port of `format_cb_session_windows()`; produces `#{session_windows}` as the session's winlink count.
/// Returns `None` without a target session; an empty window map produces `0`.
pub(super) fn format_cb_session_windows(tree: &mut FormatTree<'_>) -> Option<BString> {
    number_value(tree.with_session(|session| {
        session
            .windows()
            .len()
    })?)
}
/// Port of `format_cb_active_window_index()`; produces `#{active_window_index}` as the current winlink's index.
/// Returns `None` without a target session or current winlink.
pub(super) fn format_cb_active_window_index(tree: &mut FormatTree<'_>) -> Option<BString> {
    let key = tree.with_session(Session::current_key)?;
    number_value(tree.with_model(key, ModelRegistry::winlink, WinLink::index)?)
}
/// Port of `format_cb_last_window_index()`; produces `#{last_window_index}` as the highest window index.
/// This is not the last-used window; returns `None` without a target session or its highest-index winlink.
pub(super) fn format_cb_last_window_index(tree: &mut FormatTree<'_>) -> Option<BString> {
    let key = tree.with_session(|session| {
        session
            .windows()
            .last_key_value()
            .map(|(_, key)| *key)
    })?;
    number_value(tree.with_model(key, ModelRegistry::winlink, WinLink::index)?)
}
/// Port of `format_cb_session_activity()`; produces `#{session_activity}` as last activity in Unix seconds.
/// Returns `None` without a target session.
pub(super) fn format_cb_session_activity(tree: &mut FormatTree<'_>) -> Option<i64> {
    tree.with_session(|session| {
        Some(
            session
                .activity_time()
                .as_second(),
        )
    })?
}

/// Port of `format_cb_session_created()`; produces `#{session_created}` as creation time in Unix seconds.
/// Returns `None` without a target session.
pub(super) fn format_cb_session_created(tree: &mut FormatTree<'_>) -> Option<i64> {
    tree.with_session(|session| {
        Some(
            session
                .creation_time()
                .as_second(),
        )
    })?
}

/// Port of `format_cb_session_last_attached()`; produces `#{session_last_attached}` as Unix seconds last attached.
/// Returns `None` without a target session; a recorded zero is still returned as a timestamp.
pub(super) fn format_cb_session_last_attached(tree: &mut FormatTree<'_>) -> Option<i64> {
    tree.with_session(|session| {
        Some(
            session
                .last_attached_time()
                .as_second(),
        )
    })?
}

#[cfg(test)]
mod tests {
    use super::append_bounded_list;

    #[test]
    fn session_flags_include_later_windows_without_a_target_winlink() {
        use soma_kernel::geometry::Size;

        use super::{WinLinkFlags, session_alert_flag};
        use crate::test_fixtures::{
            FormatFixture, add_link_alerts, install_non_command_defaults,
            register_session_at as register_session,
        };

        let fixture = FormatFixture::new();
        let mux = fixture.mux();
        install_non_command_defaults(mux.globals());
        let session = register_session(mux, 0, b"alerts", 0);
        let mut tree = fixture.tree();
        tree.defaults_by_key(None, Some(session), None, None);
        let format = b"#{session_activity_flag}|#{session_bell_flag}|#{session_silence_flag}";
        assert_eq!(tree.expand(format), b"0|0|0");

        let mut links = Vec::new();
        for index in 0..2 {
            let pane = fixture.model_pane(Size::default());
            let window = mux.with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            links.push(
                soma_mux::session::sessions::Sessions::new(mux)
                    .link_window(session, window, index)
                    .unwrap(),
            );
        }
        for (flag, expected) in [
            (WinLinkFlags::ACTIVITY, b"1|0|0".as_slice()),
            (WinLinkFlags::BELL, b"0|1|0"),
            (WinLinkFlags::SILENCE, b"0|0|1"),
        ] {
            mux.with_registry_mut(|registry| {
                let link = registry
                    .winlink_mut(links[1])
                    .unwrap();
                link.clear_alerts();
            });
            add_link_alerts(mux, links[1], flag);
            assert_eq!(tree.expand(format), expected);
        }
        mux.with_registry_mut(|registry| {
            registry
                .winlink_mut(links[1])
                .unwrap()
                .clear_alerts()
        });
        assert_eq!(tree.expand(format), b"0|0|0");
        let absent = fixture.tree();
        assert_eq!(session_alert_flag(&absent, WinLinkFlags::ACTIVITY), None);
    }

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
