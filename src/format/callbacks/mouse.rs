use super::*;
use crate::geometry::Point;
use crate::mux::model::PaneKey;

fn mouse_pane_target(tree: &FormatTree) -> Option<(PaneKey, Point, Option<i32>)> {
    let mut target = FindState::default();
    if !target.fill_from_mouse(tree.core(), tree.mouse(), crate::command::cmd_find::FindFlags::empty()) {
        return None;
    }
    let key = target.pane_key()?;
    tree.core()
        .with_registry(|registry| {
            let pane = registry.pane(key)?;
            let (x, y) = pane.mouse_position(tree.mouse(), false)?;
            let mode = pane
                .current_mode_id()
                .map(|_| window_pane_mode(pane));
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

pub(super) fn format_cb_mouse_word(tree: &mut FormatTree) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == WINDOW_PANE_NO_MODE {
            return None;
        }
        return window_copy_get_word(tree.core(), key, position.x, position.y).map(|value| {
            value
                .into_bytes()
                .into()
        });
    }
    let separators = option_string(tree.core(), OptionOwner::GlobalSession, b"word-separators");
    tree.core()
        .with_registry(|registry| {
            let grid = registry
                .pane(key)?
                .base()
                .grid();
            super::super::text::grid_word(grid, &separators, position.x, grid.history_size + position.y).map(
                |value| {
                    value
                        .into_bytes()
                        .into()
                },
            )
        })
}

pub(super) fn format_cb_mouse_hyperlink(tree: &mut FormatTree) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == WINDOW_PANE_NO_MODE {
            return None;
        }
        return window_copy_get_hyperlink(tree.core(), key, position.x, position.y).map(|value| {
            value
                .into_bytes()
                .into()
        });
    }
    tree.core()
        .with_registry(|registry| {
            let screen = registry
                .pane(key)?
                .base();
            let grid = screen.grid();
            format_grid_hyperlink(grid, position.x, grid.history_size + position.y, screen).map(|value| {
                value
                    .into_bytes()
                    .into()
            })
        })
}

pub(super) fn format_cb_mouse_line(tree: &mut FormatTree) -> Option<BString> {
    let (key, position, mode) = mouse_pane_target(tree)?;
    if let Some(mode) = mode {
        if mode == WINDOW_PANE_NO_MODE {
            return None;
        }
        return window_copy_get_line(tree.core(), key, position.y).map(|value| {
            value
                .into_bytes()
                .into()
        });
    }
    tree.core()
        .with_registry(|registry| {
            let grid = registry
                .pane(key)?
                .base()
                .grid();
            format_grid_line(grid, grid.history_size + position.y).map(|value| {
                value
                    .into_bytes()
                    .into()
            })
        })
}
fn mouse_status_position(tree: &FormatTree) -> Option<(u32, u32)> {
    if !tree
        .mouse()
        .valid
        || !tree.with_target_client(|client| {
            client
                .tty
                .flags
                .contains(TtyFlags::STARTED)
        })?
    {
        return None;
    }
    let mouse = tree.mouse();
    let row = if mouse.status_at == 0 && mouse.y < mouse.status_lines {
        mouse.y
    } else if mouse.status_at > 0 && mouse.y >= mouse.status_at as u32 {
        mouse.y - mouse.status_at as u32
    } else {
        return None;
    };
    Some((mouse.x, row))
}

pub(super) fn format_cb_mouse_status_line(ft: &mut FormatTree) -> Option<BString> {
    let (_, row) = mouse_status_position(ft)?;
    number_value(row)
}
pub(super) fn format_cb_mouse_status_range(ft: &mut FormatTree) -> Option<BString> {
    let (column, row) = mouse_status_position(ft)?;
    let range = ft.with_target_client(|client| {
        let entry = client
            .status
            .entries
            .get(row as usize)?;
        entry
            .ranges
            .get_range(column)
            .copied()
    })??;
    match range.range_type {
        RangeType::None => return None,
        RangeType::Left => {
            return Some(literal_value(b"left"));
        }
        RangeType::Right => {
            return Some(literal_value(b"right"));
        }
        RangeType::Pane => {
            return Some(literal_value(b"pane"));
        }
        RangeType::Window => {
            return Some(literal_value(b"window"));
        }
        RangeType::Session => {
            return Some(literal_value(b"session"));
        }
        RangeType::User => {
            return Some(literal_value(
                range
                    .range_string
                    .as_bytes(),
            ));
        }
        RangeType::Control => {
            return Some(literal_value(b"control"));
        }
    }
}
pub(super) fn format_cb_mouse_pane(tree: &mut FormatTree) -> Option<BString> {
    if !tree
        .mouse()
        .valid
    {
        return None;
    }
    let mut target = FindState::default();
    if !target.fill_from_mouse(tree.core(), tree.mouse(), crate::command::cmd_find::FindFlags::empty()) {
        return None;
    }
    let id = tree.with_model(target.pane_key(), ModelRegistry::pane, |pane| {
        pane.id
            .get()
    })?;
    id_value('%', id)
}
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

fn mouse_pane_position(tree: &mut FormatTree) -> Option<crate::geometry::Point> {
    mouse_pane_target(tree).map(|(_, position, _)| position)
}
