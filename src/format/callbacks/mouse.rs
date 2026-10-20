use crate::client::Client;
use crate::config::options::OptionOwner;
use crate::format::FormatTree;
use crate::format::PaneModeKind;
use crate::format::value::{id_value, literal_value, number_value};
use crate::kernel::geometry::Point;
use crate::kernel::model_key::PaneKey;
use crate::kernel::style::RangeType;
use crate::mux::ModelRegistry;
use bstr::BString;

/// Resolves the mouse event's pane, pane-relative coordinates and optional mode under short registry borrows.
/// Returns `None` when the event has no resolvable pane or lies outside its content.
fn mouse_pane_target(tree: &FormatTree) -> Option<(PaneKey, Point, Option<PaneModeKind>)> {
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
pub(super) fn format_cb_mouse_word(tree: &mut FormatTree) -> Option<BString> {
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
        return text.map(|value| {
            value
                .into_bytes()
                .into()
        });
    }
    let separators = tree
        .borrow()
        .options(OptionOwner::GlobalSession)
        .string(b"word-separators");
    tree.borrow()
        .with_base_screen(key, |screen| {
            let grid = screen.grid();
            grid.word_at(&separators, position.x, grid.history_size() + position.y)
                .map(|value| {
                    value
                        .into_bytes()
                        .into()
                })
        })?
}

/// Port of `format_cb_mouse_hyperlink()`; produces `#{mouse_hyperlink}` as the URI under the mouse.
/// Reads copy mode or the base grid; returns `None` without a hit, hyperlink data, or a supported mode.
pub(super) fn format_cb_mouse_hyperlink(tree: &mut FormatTree) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == PaneModeKind::Other {
            return None;
        }
        let text = tree
            .borrow()
            .presentation()
            .copy_hyperlink(key, position.x, position.y);
        return text.map(|value| {
            value
                .into_bytes()
                .into()
        });
    }
    tree.borrow()
        .with_base_screen(key, |screen| {
            let grid = screen.grid();
            grid.hyperlink_uri(position.x, grid.history_size() + position.y, screen.hyperlinks()?)
                .map(|value| {
                    value
                        .into_bytes()
                        .into()
                })
        })?
}

/// Port of `format_cb_mouse_line()`; produces `#{mouse_line}` as line text from copy mode or the base grid.
/// Returns `None` without a mouse pane/position, in an unsupported mode, or when the line is unavailable.
pub(super) fn format_cb_mouse_line(tree: &mut FormatTree) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == PaneModeKind::Other {
            return None;
        }
        let text = tree
            .borrow()
            .presentation()
            .copy_line(key, position.y);
        return text.map(|value| {
            value
                .into_bytes()
                .into()
        });
    }
    tree.borrow()
        .with_base_screen(key, |screen| {
            let grid = screen.grid();
            grid.line_text(grid.history_size() + position.y)
                .map(|value| {
                    value
                        .into_bytes()
                        .into()
                })
        })?
}
/// Converts a valid event to status-relative column/row coordinates for a started target client TTY.
/// Returns `None` without that client, before TTY startup, or outside its top/bottom status area.
fn mouse_status_position(tree: &FormatTree) -> Option<(u32, u32)> {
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
pub(super) fn format_cb_mouse_status_line(ft: &mut FormatTree) -> Option<BString> {
    let (_, row) = mouse_status_position(ft)?;
    number_value(row)
}
/// Port of `format_cb_mouse_status_range()`; produces `#{mouse_status_range}` as a range type or user argument.
/// Returns `None` without a valid status hit, started client TTY, or a non-`None` range.
pub(super) fn format_cb_mouse_status_range(ft: &mut FormatTree) -> Option<BString> {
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
pub(super) fn format_cb_mouse_pane(tree: &mut FormatTree) -> Option<BString> {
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
pub(super) fn format_cb_mouse_x(tree: &mut FormatTree) -> Option<BString> {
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
pub(super) fn format_cb_mouse_y(tree: &mut FormatTree) -> Option<BString> {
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

fn mouse_pane_position(tree: &mut FormatTree) -> Option<Point> {
    mouse_pane_target(tree).map(|(_, position, _)| position)
}

#[cfg(test)]
mod tests {
    use super::{
        FormatTree, Point, format_cb_mouse_hyperlink, format_cb_mouse_line, format_cb_mouse_pane,
        format_cb_mouse_word, mouse_pane_target,
    };
    use crate::client::KeyEvent;
    use crate::command::test_support::{drain_global_queue, insert_session, link_window};
    use crate::format::{FormatFlags, FormatTag};
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::mouse::MouseEvent;
    use crate::queue::cmdq_get_command;
    use crate::queue::{QueueState, QueueStateFlags};
    use std::rc::Rc;

    /// C format.c:1310,1335,1360 reads the live base/copy/view mode; window-copy.c:1076 uses display coordinates.
    #[test]
    fn mouse_text_reads_mode_and_scroll_changes_after_tree_construction() {
        use crate::command::interaction::mode::copy::{window_copy_pagedown, window_copy_pageup};
        use crate::kernel::cell::Cell;
        use crate::kernel::colour::Colour;
        use crate::language::Args;
        use crate::text::utf8::Utf8Char;
        use crate::ui::mode::Modes;
        use crate::ui::mode::clock::WINDOW_CLOCK_MODE;
        use crate::ui::mode::copy::mode::window_copy_add;
        use crate::ui::mode::copy::{CopyModeState, WINDOW_COPY_MODE, WINDOW_VIEW_MODE};

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = crate::app::core::test_support::test_core();
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let session = mux.with_registry_mut(|registry| insert_session(registry, b"mouse-text", 0, 0));
        let link = link_window(&core, session, 0, b"mouse-text");
        let globals = mux.globals();
        globals
            .global_session_options()
            .borrow_mut()
            .set_string(b"word-separators", b" ", false);
        let (pane, session_id) = mux.with_registry(|registry| {
            let window = registry
                .winlink(link)
                .unwrap()
                .window_key()
                .unwrap();
            (
                registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap(),
                registry
                    .session(session)
                    .unwrap()
                    .id(),
            )
        });
        let mut tree = crate::format::test_support::tree(&core);
        tree.defaults_by_key(None, Some(session), Some(link), Some(pane));
        let mouse = MouseEvent {
            valid: true,
            session_id: Some(session_id),
            x: 2,
            y: 1,
            ..MouseEvent::default()
        };
        tree.set_queue_mouse(mouse);
        tree.add_callback(b"saved_mouse_line", format_cb_mouse_line);

        mux.with_registry_and_screens_mut(|_, screens| {
            let screen = screens
                .get_mut(pane)
                .unwrap()
                .base_mut();
            let history_link = screen
                .hyperlinks()
                .unwrap()
                .put(b"https://history/", None);
            let base_link = screen
                .hyperlinks()
                .unwrap()
                .put(b"https://base/", None);
            let grid = screen.grid_mut();
            let clock = ui.history_clock();
            grid.scroll_history(clock, Colour::Default);
            grid.scroll_history(clock, Colour::Default);
            for (row, bytes, link) in
                [(1, b"history-\xff".as_slice(), history_link), (3, b"base-\xfe".as_slice(), base_link)]
            {
                for (column, &byte) in bytes
                    .iter()
                    .enumerate()
                {
                    grid.set_cell(
                        column as u32,
                        row,
                        &Cell {
                            character: Utf8Char::from_byte(byte),
                            link,
                            ..Cell::default()
                        },
                    );
                }
            }
        });
        assert_eq!(format_cb_mouse_word(&mut tree), Some(b"base-\xfe".into()));
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"base-\xfe".into()));
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), Some(b"https://base/".into()));

        let mut arguments = Args::default();
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            Some(pane),
            &WINDOW_COPY_MODE,
            None,
            None,
            Some(&mut arguments)
        ));
        window_copy_pageup(core.command_borrow(), pane, 0);
        assert_eq!(format_cb_mouse_word(&mut tree), Some(b"history-\xff".into()));
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"history-\xff".into()));
        Modes::new(ui).with_current(pane, |context| {
            let state = context.state::<CopyModeState>();
            let data = state.borrow();
            assert_eq!(data.history_offset(), 2);
            let display = data.screen();
            assert_eq!(
                display
                    .grid()
                    .history_size(),
                0
            );
        });
        // The display already contains the scrolled row; applying the backing offset again is incorrect.
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), Some(b"https://history/".into()));
        assert_eq!(tree.expand(b"#{mouse_hyperlink}"), b"https://history/");
        assert_eq!(tree.get(b"saved_mouse_line"), Some(b"history-\xff".into()));
        tree.set_queue_mouse(MouseEvent {
            y: 2,
            ..mouse
        });
        assert_eq!(format_cb_mouse_word(&mut tree), None);
        assert_eq!(format_cb_mouse_line(&mut tree), None);
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), None);
        assert_eq!(tree.expand(b"#{mouse_word}|#{mouse_line}|#{mouse_hyperlink}"), b"||");
        tree.set_queue_mouse(mouse);
        window_copy_pagedown(core.command_borrow(), pane, 0, 0);
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"base-\xfe".into()));
        assert_eq!(tree.get(b"saved_mouse_line"), Some(b"history-\xff".into()));

        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_VIEW_MODE,
            None,
            None,
            None
        ));
        for row in 0..26 {
            window_copy_add(ui, pane, false, |message| write!(message, "view-{row:02}"));
        }
        window_copy_pagedown(core.command_borrow(), pane, 0, 0);
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"view-03".into()));
        window_copy_pageup(core.command_borrow(), pane, 0);
        assert_eq!(format_cb_mouse_word(&mut tree), Some(b"view-01".into()));
        assert_eq!(format_cb_mouse_line(&mut tree), Some(b"view-01".into()));
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), None);

        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
            pane,
            None,
            &WINDOW_CLOCK_MODE,
            None,
            None,
            None
        ));
        assert_eq!(format_cb_mouse_word(&mut tree), None);
        assert_eq!(format_cb_mouse_line(&mut tree), None);
        assert_eq!(format_cb_mouse_hyperlink(&mut tree), None);
        crate::server::pane_mode::reset_pane(core.server_borrow(), pane);
        for event in [
            MouseEvent {
                valid: false,
                ..mouse
            },
            MouseEvent {
                x: 80,
                ..mouse
            },
        ] {
            tree.set_queue_mouse(event);
            assert_eq!(format_cb_mouse_word(&mut tree), None);
            assert_eq!(format_cb_mouse_line(&mut tree), None);
            assert_eq!(format_cb_mouse_hyperlink(&mut tree), None);
        }
    }

    #[test]
    fn mouse_target_projection_tracks_live_targets_without_caching() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let session = mux.with_registry_mut(|registry| insert_session(registry, b"mouse-projection", 0, 0));
        let first_link = link_window(&core, session, 7, b"first");
        let other_link = link_window(&core, session, 9, b"other");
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
            let list = crate::command::parser::parse(
                core.command_borrow(),
                b"display-message -p mouse-projection",
                None,
            )
            .unwrap();
            let item = core
                .client_borrow()
                .admission()
                .append(None, cmdq_get_command(list, Some(state)));
            FormatTree::new_no_jobs(
                core.format_borrow(),
                None,
                Some(item),
                FormatTag::None,
                FormatFlags::empty(),
            )
        };
        let trace = |stage: &str, tree: &mut FormatTree, pane: Option<PaneKey>, inside: bool| {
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
        mux.with_registry_mut(|registry| {
            registry.detach_pane_index(second);
            registry
                .unpin_pane(second)
                .unwrap();
            assert!(
                registry
                    .remove_pane(second)
                    .is_some()
            );
        });
        trace("removed explicit pane on the same tree", &mut explicit_tree, None, false);
        drop(explicit_tree);
        drop(tree);
        drain_global_queue(core);
    }
}
