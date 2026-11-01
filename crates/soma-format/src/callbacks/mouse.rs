use bstr::BString;
use soma_client::client::Client;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::geometry::Point;
use soma_kernel::model_key::PaneKey;
use soma_kernel::style::RangeType;
use soma_mux::model_registry::ModelRegistry;

use crate::format_tree::FormatTree;
use crate::pane_presentation_access::PaneModeKind;
use crate::value::{id_value, literal_value, number_value};

/// Resolves the mouse event's pane, pane-relative coordinates and optional mode under short registry borrows.
/// Returns `None` when the event has no resolvable pane or lies outside its content.
fn mouse_pane_target(tree: &FormatTree<'_>) -> Option<(PaneKey, Point, Option<PaneModeKind>)> {
    let target = tree
        .borrow()
        .with_registry(|registry| {
            registry
                .targets()
                .mouse_target(tree.mouse())
        })?;
    let key = target.pane?;
    let summary = tree
        .borrow()
        .pane_mode_summary(key)?;
    tree.borrow()
        .with_registry(|registry| {
            let pane = registry.pane(key)?;
            let (x, y) = pane.mouse_position(tree.mouse(), false)?;
            let mode = (summary.count != 0).then_some(summary.kind);
            Some((
                key,
                Point {
                    x,
                    y,
                },
                mode,
            ))
        })
}

/// Port of `format_cb_mouse_word()`; produces `#{mouse_word}` from copy mode or the base grid's word separators.
/// Returns `None` without a mouse pane/position, in an unsupported mode, or when no word is available.
pub(super) fn format_cb_mouse_word(tree: &mut FormatTree<'_>) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == PaneModeKind::Other {
            return None;
        }
        let separators = tree
            .borrow()
            .options(OptionOwner::GlobalSession)
            .string(b"word-separators");
        let text = tree
            .borrow()
            .presentation()
            .copy_word(key, &separators, position.x, position.y);
        return text;
    }
    let separators = tree
        .borrow()
        .options(OptionOwner::GlobalSession)
        .string(b"word-separators");
    tree.borrow()
        .with_base_screen(key, |screen| {
            let grid = screen.grid();
            grid.word_at(&separators, position.x, grid.history_size() + position.y)
        })?
}

/// Port of `format_cb_mouse_hyperlink()`; produces `#{mouse_hyperlink}` as the URI under the mouse.
/// Reads copy mode or the base grid; returns `None` without a hit, hyperlink data, or a supported mode.
pub(super) fn format_cb_mouse_hyperlink(tree: &mut FormatTree<'_>) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == PaneModeKind::Other {
            return None;
        }
        let text = tree
            .borrow()
            .presentation()
            .copy_hyperlink(key, position.x, position.y);
        return text;
    }
    tree.borrow()
        .with_base_screen(key, |screen| {
            let grid = screen.grid();
            grid.hyperlink_uri(position.x, grid.history_size() + position.y, screen.hyperlinks()?)
        })?
}

/// Port of `format_cb_mouse_line()`; produces `#{mouse_line}` as line text from copy mode or the base grid.
/// Returns `None` without a mouse pane/position, in an unsupported mode, or when the line is unavailable.
pub(super) fn format_cb_mouse_line(tree: &mut FormatTree<'_>) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == PaneModeKind::Other {
            return None;
        }
        let text = tree
            .borrow()
            .presentation()
            .copy_line(key, position.y);
        return text;
    }
    tree.borrow()
        .with_base_screen(key, |screen| {
            let grid = screen.grid();
            grid.line_text(grid.history_size() + position.y)
        })?
}
/// Converts a valid event to status-relative column/row coordinates for a started target client TTY.
/// Returns `None` without that client, before TTY startup, or outside its top/bottom status area.
fn mouse_status_position(tree: &FormatTree<'_>) -> Option<(u32, u32)> {
    if !tree
        .mouse()
        .valid
        || !tree.with_target_client(Client::terminal_started)?
    {
        return None;
    }
    let mouse = tree.mouse();
    let row = if mouse.status_at == Some(0) && mouse.y < mouse.status_lines {
        mouse.y
    } else if let Some(status_at) = mouse.bottom_status_row()
        && mouse.y >= status_at
    {
        mouse.y - status_at
    } else {
        return None;
    };
    Some((mouse.x, row))
}

/// Port of `format_cb_mouse_status_line()`; produces `#{mouse_status_line}` as the zero-based status row.
/// Returns `None` without a valid status-area event and a started target client TTY.
pub(super) fn format_cb_mouse_status_line(ft: &mut FormatTree<'_>) -> Option<BString> {
    let (_, row) = mouse_status_position(ft)?;
    number_value(row)
}
/// Port of `format_cb_mouse_status_range()`; produces `#{mouse_status_range}` as a range type or user argument.
/// Returns `None` without a valid status hit, started client TTY, or a non-`None` range.
pub(super) fn format_cb_mouse_status_range(ft: &mut FormatTree<'_>) -> Option<BString> {
    let (column, row) = mouse_status_position(ft)?;
    let range = ft.with_target_client(|client| {
        let entry = client
            .status_entries()
            .get(row as usize)?;
        entry
            .ranges()
            .get_range(column)
            .copied()
    })??;
    match range.range_type {
        RangeType::None => None,
        RangeType::Left => Some(literal_value(b"left")),
        RangeType::Right => Some(literal_value(b"right")),
        RangeType::Pane => Some(literal_value(b"pane")),
        RangeType::Window => Some(literal_value(b"window")),
        RangeType::Session => Some(literal_value(b"session")),
        RangeType::User => Some(literal_value(
            range
                .range_string
                .as_bytes(),
        )),
        RangeType::Control => Some(literal_value(b"control")),
    }
}
/// Port of `format_cb_mouse_pane()`; produces `#{mouse_pane}` as the mouse target's `%`-prefixed pane ID.
/// Returns `None` without a valid event or a resolvable mouse pane.
pub(super) fn format_cb_mouse_pane(tree: &mut FormatTree<'_>) -> Option<BString> {
    if !tree
        .mouse()
        .valid
    {
        return None;
    }
    let target = tree
        .borrow()
        .with_registry(|registry| {
            registry
                .targets()
                .mouse_target(tree.mouse())
        })?;
    let id = tree.with_model(target.pane, ModelRegistry::pane, |pane| {
        pane.id()
            .get()
    })?;
    id_value('%', id)
}
/// Port of `format_cb_mouse_x()`; produces `#{mouse_x}` as a pane-relative column, then a status column.
/// Returns `None` for an invalid event or one hitting neither pane content nor a started client's status area.
pub(super) fn format_cb_mouse_x(tree: &mut FormatTree<'_>) -> Option<BString> {
    if !tree
        .mouse()
        .valid
    {
        return None;
    }
    if let Some(position) = mouse_pane_position(tree) {
        return number_value(position.x);
    }
    let (column, _) = mouse_status_position(tree)?;
    number_value(column)
}
/// Port of `format_cb_mouse_y()`; produces `#{mouse_y}` as a pane-relative row, then a status-relative row.
/// Returns `None` for an invalid event or one hitting neither pane content nor a started client's status area.
pub(super) fn format_cb_mouse_y(tree: &mut FormatTree<'_>) -> Option<BString> {
    if !tree
        .mouse()
        .valid
    {
        return None;
    }
    if let Some(position) = mouse_pane_position(tree) {
        return number_value(position.y);
    }
    let (_, row) = mouse_status_position(tree)?;
    number_value(row)
}

fn mouse_pane_position(tree: &mut FormatTree<'_>) -> Option<Point> {
    mouse_pane_target(tree).map(|(_, position, _)| position)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_kernel::key_event::KeyEvent;
    use soma_kernel::model_key::PaneKey;
    use soma_kernel::mouse::MouseEvent;
    use soma_mux::window::panes::Panes;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_state::{QueueState, QueueStateFlags};

    use super::{FormatTree, Point, format_cb_mouse_pane, mouse_pane_target};
    use crate::format_tree::FormatFlags;
    use crate::jobs::cache_identity::FormatTag;
    use crate::test_fixtures::{
        FormatFixture, command_list, discard_global_queue, install_non_command_defaults,
    };

    #[test]
    fn mouse_target_projection_tracks_live_targets_without_caching() {
        let fixture = FormatFixture::new();
        let mux = fixture.mux();
        let session = fixture.session(b"mouse-projection");
        mux.with_registry_mut(|registry| registry.index_session(session));
        install_non_command_defaults(mux.globals());
        let first_link = fixture.link_window(session, 7, b"first");
        install_non_command_defaults(mux.globals());
        let other_link = fixture.link_window(session, 9, b"other");
        let (session_id, window, window_id, first, second, second_id, foreign, foreign_id) =
            mux.with_registry(|registry| {
                let window = registry
                    .winlink(first_link)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let first_window = registry
                    .window(window)
                    .unwrap();
                let first = first_window.panes()[0];
                let second = first_window.panes()[1];
                let other_window = registry
                    .winlink(other_link)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let foreign = registry
                    .window(other_window)
                    .unwrap()
                    .active_key()
                    .unwrap();
                (
                    registry
                        .session(session)
                        .unwrap()
                        .id(),
                    window,
                    first_window.id(),
                    first,
                    second,
                    registry
                        .pane(second)
                        .unwrap()
                        .id(),
                    foreign,
                    registry
                        .pane(foreign)
                        .unwrap()
                        .id(),
                )
            });
        let event = MouseEvent {
            valid: true,
            session_id: Some(session_id),
            window_id: None,
            pane_id: None,
            x: 3,
            y: 4,
            status_lines: 1,
            ..MouseEvent::default()
        };
        let tree_for_mouse = |mouse| {
            let event = KeyEvent {
                m: mouse,
                ..KeyEvent::default()
            };
            let state = Rc::new(
                mux.with_registry(|_registry| QueueState::new(None, Some(&event), QueueStateFlags::empty())),
            );
            let clients = fixture
                .borrow()
                .clients();
            let list = command_list(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
                &[b"display-message", b"-p", b"mouse-projection"],
            );
            let item = clients
                .admission()
                .append(None, cmdq_get_command(list, Some(state)));
            FormatTree::new_no_jobs(fixture.borrow(), None, item, FormatTag::None, FormatFlags::empty())
        };
        let trace = |stage: &str, tree: &mut FormatTree<'_>, pane: Option<PaneKey>, inside: bool| {
            eprintln!("TRACE mouse target projection stage={stage} expected={pane:?} inside={inside}");
            let expected_position = pane
                .filter(|_| inside)
                .map(|key| {
                    (
                        key,
                        Point {
                            x: 3,
                            y: 3,
                        },
                        None,
                    )
                });
            assert_eq!(mouse_pane_target(tree), expected_position, "{stage}");
            let expected_id = mux.with_registry(|registry| {
                pane.map(|key| {
                    format!(
                        "%{}",
                        registry
                            .pane(key)
                            .unwrap()
                            .id()
                            .get()
                    )
                    .into()
                })
            });
            assert_eq!(format_cb_mouse_pane(tree), expected_id, "{stage}");
        };

        let mut tree = tree_for_mouse(event);
        tree.defaults_by_key(None, Some(session), Some(first_link), Some(first));
        trace("current active pane", &mut tree, Some(first), true);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .set_active(Some(second))
        });
        trace("active pane changed on the same tree", &mut tree, Some(second), true);
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(session)
                .unwrap()
                .set_current_key(Some(other_link))
        });
        trace("current link changed on the same tree", &mut tree, Some(foreign), true);

        let explicit = MouseEvent {
            window_id: Some(window_id),
            pane_id: Some(second_id),
            ..event
        };
        let mut explicit_tree = tree_for_mouse(explicit);
        trace("explicit mouse target overrides current link", &mut explicit_tree, Some(second), true);
        for (stage, mouse, pane, inside) in [
            (
                "invalid event",
                MouseEvent {
                    valid: false,
                    ..explicit
                },
                None,
                false,
            ),
            (
                "missing session",
                MouseEvent {
                    session_id: None,
                    ..explicit
                },
                None,
                false,
            ),
            (
                "foreign window pane",
                MouseEvent {
                    pane_id: Some(foreign_id),
                    ..explicit
                },
                None,
                false,
            ),
            (
                "outside pane content",
                MouseEvent {
                    x: 80,
                    ..explicit
                },
                Some(second),
                false,
            ),
        ] {
            trace(stage, &mut tree_for_mouse(mouse), pane, inside);
        }
        let panes = Panes::new(mux);
        panes.detach_destroyed_pane(second);
        panes.finish_pane_destroy(second);
        assert!(
            panes
                .take_reclaimable_pane(second)
                .is_some()
        );
        trace("removed explicit pane on the same tree", &mut explicit_tree, None, false);
        drop(explicit_tree);
        drop(tree);
        discard_global_queue(
            fixture
                .borrow()
                .clients()
                .queue(),
        );
    }
}
