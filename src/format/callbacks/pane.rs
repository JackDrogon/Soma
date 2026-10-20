use crate::config::options::OptionOwner;
use crate::format::FormatTree;
use crate::format::format_tree::FormatTargetKind;
use crate::format::joined_value::JoinedValue;
use crate::format::pane_styles::PaneStyles;
use crate::format::quoting::quote_shell_single;
use crate::format::value::{bool_value, composed_value, id_value, literal_value, number_value};
use crate::kernel::cell::Cell;
use crate::mux::window::{MIN_PANE_SIZE, ScrollbarMode};
use crate::mux::window::{Pane, PaneFlags, Window};
use crate::mux::{ModelRegistry, parse_window_name};
use crate::platform::command_words::cmd_stringify_words;
use crate::platform::osdep_linux::{osdep_get_cwd, osdep_get_name};
use crate::platform::sig2name;
use crate::process::PaneProcessRecord;
use bstr::{BString, ByteSlice};

/// Reads model and process state together; unregistered fixtures retain allocation-free empty-pane defaults.
/// Only synchronous field reads or preparation belong here, never format expansion or notifications.
fn with_pane_process<R>(tree: &FormatTree, read: impl FnOnce(&Pane, &PaneProcessRecord) -> R) -> Option<R> {
    tree.borrow()
        .with_registry_and_pane_process(|models, processes| {
            let key = tree.pane_key()?;
            let pane = models.pane(key)?;
            let empty = PaneProcessRecord::default();
            let process = processes
                .get(key)
                .unwrap_or(&empty);
            Some(read(pane, process))
        })
}

/// Port of `format_cb_start_command()`; produces `#{pane_start_command}` as the stringified startup arguments.
/// Returns `None` without a target pane; no arguments produces an empty value.
pub(super) fn format_cb_start_command(ft: &mut FormatTree) -> Option<BString> {
    let arguments = with_pane_process(ft, |_, pane| {
        let pane = pane.process();
        cmd_stringify_words(
            ft.borrow()
                .widths(),
            pane.argv()
                .iter()
                .map(|word| word.as_slice()),
        )
    })?;
    Some(composed_value(|value| value.bytes(&arguments)))
}
/// Port of `format_cb_start_command_list()`; produces `#{pane_start_command_list}` as single-quoted arguments.
/// Returns `None` without a target pane; no arguments produces an empty value.
pub(in crate::format) fn format_cb_start_command_list(ft: &mut FormatTree) -> Option<BString> {
    with_pane_process(ft, |_, pane| {
        join_start_command_arguments(
            pane.process()
                .argv(),
        )
    })
}

/// Joins startup arguments using tmux's single-quote escaping and one space between arguments.
/// Preserves argument bytes and order; an empty argument list yields an empty value.
pub(in crate::format) fn join_start_command_arguments(arguments: &[BString]) -> BString {
    if arguments.is_empty() {
        return literal_value(b"");
    }

    let mut joined = JoinedValue::new();
    for (index, argument) in arguments
        .iter()
        .enumerate()
    {
        // The quoting rules and the quoted copy's allocation both stay C's; the
        // copy is released before the next argument is quoted.
        let quoted = quote_shell_single(argument.as_slice());
        let argument = quoted.as_slice();
        if index == 0 {
            joined.append(&[argument]);
        } else {
            joined.append(&[b" ".as_slice(), argument]);
        }
    }
    joined.into_value()
}
/// Port of `format_cb_start_path()`; produces `#{pane_start_path}` as the pane's initial working directory.
/// Returns `None` without a target pane, or an empty value when no startup directory is stored.
pub(super) fn format_cb_start_path(ft: &mut FormatTree) -> Option<BString> {
    with_pane_process(ft, |_, pane| {
        match pane
            .process()
            .cwd()
        {
            Some(cwd) => literal_value(cwd),
            None => literal_value(b""),
        }
    })
}
/// Port of `format_cb_current_command()`; produces `#{pane_current_command}` using tmux's window-name rules.
/// Queries the foreground process synchronously, then falls back to startup arguments and the shell.
/// Returns `None` without a target pane or shell; name filtering may yield an empty value.
pub(super) fn format_cb_current_command(tree: &mut FormatTree) -> Option<BString> {
    let process_name = with_pane_process(tree, |_, record| {
        let process = record.process();
        process.shell()?;
        // This synchronous OS query cannot re-enter the registry; the descriptor stays borrowed from the pane.
        Some(osdep_get_name(
            record
                .io()
                .descriptor(),
            process.tty(),
        ))
    })??;
    let command = match process_name {
        Some(name)
            if !name
                .as_bytes()
                .is_empty() =>
        {
            name
        }
        _ => {
            let (shell, arguments) = tree
                .borrow()
                .with_pane_process(tree.pane_key()?, |pane| {
                    let pane = pane.process();
                    let shell = BString::from(
                        pane.shell()
                            .expect("pane shell present"),
                    );
                    let arguments = cmd_stringify_words(
                        tree.borrow()
                            .widths(),
                        pane.argv()
                            .iter()
                            .map(|word| word.as_slice()),
                    );
                    (shell, arguments)
                })?;
            if arguments.is_empty() {
                composed_value(|value| value.bytes(&shell))
            } else {
                composed_value(|value| value.bytes(&arguments))
            }
        }
    };
    Some(literal_value(&parse_window_name(
        tree.borrow()
            .widths(),
        &command,
    )))
}
/// Port of `format_cb_current_path()`; produces `#{pane_current_path}` by synchronously querying the pane's PTY.
/// Returns `None` without a target pane or when the OS cannot provide its current working directory.
pub(super) fn format_cb_current_path(tree: &mut FormatTree) -> Option<BString> {
    let cwd = with_pane_process(tree, |_, record| {
        osdep_get_cwd(
            record
                .io()
                .descriptor(),
        )
    })??;
    Some(literal_value(&cwd))
}

/// Port of `format_cb_pane_fg()`; produces `#{pane_fg}` as the effective default foreground colour.
/// Resolves pane styling and inherited options; returns `None` without a target pane.
pub(super) fn format_cb_pane_fg(tree: &mut FormatTree) -> Option<BString> {
    Some(BString::from(
        pane_default_colours(tree)?
            .foreground
            .to_string(),
    ))
}

/// Resolves default pane colours only after confirming the pane exists and releasing the registry borrow.
/// Returns `None` without a target pane; style resolution reads inherited options outside that borrow.
fn pane_default_colours(tree: &FormatTree) -> Option<Cell> {
    let key = tree.pane_key()?;
    tree.borrow()
        .with_registry(|registry| {
            registry
                .pane(key)
                .map(|_| ())
        })?;
    Some(
        PaneStyles::new(tree.borrow(), key)
            .colours()
            .0,
    )
}
/// Port of `format_cb_pane_flags()`; produces `#{pane_flags}` as printable pane flags using its parent window.
/// Returns `None` without a target pane or parent window; no flags produces an empty value.
pub(super) fn format_cb_pane_flags(tree: &mut FormatTree) -> Option<BString> {
    tree.borrow()
        .with_registry(|registry| {
            let pane = registry.pane(tree.pane_key()?)?;
            let window = registry.window_storage(pane.window_key()?)?;
            Some(literal_value(&pane.printable_flags(window)))
        })
}
/// Port of `format_cb_pane_floating_flag()`; produces `#{pane_floating_flag}` as `1` for a floating pane, else `0`.
/// No layout cell means `0`; returns `None` without a pane or the window needed to read its cell.
pub(super) fn format_cb_pane_floating_flag(ft: &mut FormatTree) -> Option<BString> {
    let (parent, cell) = ft.with_pane(|pane| (pane.window_key(), pane.layout_cell()))?;
    let floating = match cell {
        Some(cell) => ft.with_model(parent, ModelRegistry::window_storage, |window| {
            window
                .layout()
                .is_floating(cell)
        })?,
        None => false,
    };
    number_value(floating as u8)
}
/// Port of `format_cb_pane_modal_flag()`; produces `#{pane_modal_flag}` as `1` for the modal pane, else `0`.
/// Returns `None` without a target pane or parent window.
pub(super) fn format_cb_pane_modal_flag(ft: &mut FormatTree) -> Option<BString> {
    let (parent, key) = ft.with_pane(|pane| (pane.window_key(), pane.key()))?;
    let modal = ft.with_model(parent, ModelRegistry::window_storage, Window::modal_key)?;
    number_value((key == modal) as u8)
}
/// Port of `format_cb_pane_bg()`; produces `#{pane_bg}` as the effective default background colour.
/// Resolves pane styling and inherited options; returns `None` without a target pane.
pub(super) fn format_cb_pane_bg(tree: &mut FormatTree) -> Option<BString> {
    Some(BString::from(
        pane_default_colours(tree)?
            .background
            .to_string(),
    ))
}

/// Port of `format_cb_pane_in_mode()`; produces `#{pane_in_mode}` as the number of entries on the mode stack.
/// Returns `None` without a target pane; an empty mode stack produces `0`.
pub(super) fn format_cb_pane_in_mode(ft: &mut FormatTree) -> Option<BString> {
    number_value(
        ft.borrow()
            .pane_mode_summary(ft.pane_key()?)?
            .count as u32,
    )
}
/// Port of `format_cb_pane_at_top()`; produces `#{pane_at_top}` as `1` at the window's top edge, else `0`.
/// Accounts for a top pane-status row after releasing the pane borrow; returns `None` without a target pane.
pub(super) fn format_cb_pane_at_top(tree: &mut FormatTree) -> Option<BString> {
    let (key, yoff) = tree.with_pane(|pane| {
        (
            pane.model_key(),
            pane.position()
                .y,
        )
    })?;
    // The status lookup reads inherited options and must not hold the registry borrow.
    let borrow = tree.borrow();
    let mode = borrow
        .pane_mode_facts(key)
        .expect("pane disappeared");
    let status = crate::mux::window::PaneStatus::for_pane(
        borrow
            .mux()
            .mux(),
        borrow
            .clients()
            .options(),
        key,
        mode,
    );
    Some(bool_value(yoff == i32::from(status == crate::mux::window::PaneStatus::Top)))
}
/// Port of `format_cb_pane_at_bottom()`; produces `#{pane_at_bottom}` as `1` at the window's bottom edge, else `0`.
/// Accounts for a bottom pane-status row; returns `None` without a target pane or parent window.
pub(super) fn format_cb_pane_at_bottom(tree: &mut FormatTree) -> Option<BString> {
    let (key, parent, bottom) = tree.with_pane(|pane| {
        (
            pane.model_key(),
            pane.window_key(),
            pane.position()
                .y
                + pane
                    .size()
                    .height as i32,
        )
    })?;
    let height = tree.with_model(parent, ModelRegistry::window_storage, |window| {
        window
            .size()
            .height
    })?;
    let borrow = tree.borrow();
    let mode = borrow
        .pane_mode_facts(key)
        .expect("pane disappeared");
    let status = crate::mux::window::PaneStatus::for_pane(
        borrow
            .mux()
            .mux(),
        borrow
            .clients()
            .options(),
        key,
        mode,
    );
    Some(bool_value(bottom == height as i32 - i32::from(status == crate::mux::window::PaneStatus::Bottom)))
}

/// Port of `format_cb_pane_active()`; produces `#{pane_active}` as `1` for the window's active pane, else `0`.
/// Returns `None` without a target pane or parent window.
pub(super) fn format_cb_pane_active(tree: &mut FormatTree) -> Option<BString> {
    let (parent, key) = tree.with_pane(|pane| (pane.window_key(), pane.key()))?;
    let active = tree.with_model(parent, ModelRegistry::window_storage, Window::active_key)?;
    number_value((key == active) as u8)
}
/// Port of `format_cb_pane_at_left()`; produces `#{pane_at_left}` as `1` when the pane's X offset is zero, else `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_at_left(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        Some(bool_value(
            pane.position()
                .x
                == 0,
        ))
    })?
}

/// Port of `format_cb_pane_at_right()`; produces `#{pane_at_right}` as `1` at the window's right edge, else `0`.
/// Returns `None` without a target pane or parent window.
pub(super) fn format_cb_pane_at_right(tree: &mut FormatTree) -> Option<BString> {
    let (parent, right) = tree.with_pane(|pane| {
        (
            pane.window_key(),
            pane.position()
                .x
                + pane
                    .size()
                    .width as i32,
        )
    })?;
    let width = tree.with_model(parent, ModelRegistry::window_storage, |window| {
        window
            .size()
            .width
    })?;
    number_value((right == width as i32) as u8)
}
/// Port of `format_cb_pane_bottom()`; produces `#{pane_bottom}` as the inclusive, zero-based bottom row.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_bottom(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(|pane| {
        pane.position()
            .y
            + pane
                .size()
                .height as i32
            - 1
    })?)
}
/// Port of `format_cb_pane_dead()`; produces `#{pane_dead}` as `1` after PTY closure with a ready exit status.
/// Otherwise produces `0`; returns `None` without a target pane.
pub(super) fn format_cb_pane_dead(ft: &mut FormatTree) -> Option<BString> {
    let dead = with_pane_process(ft, |pane, record| {
        let has_fd = record
            .io()
            .endpoint()
            .and_then(|endpoint| endpoint.descriptor())
            .is_some();
        !has_fd
            && pane
                .flags()
                .contains(PaneFlags::STATUSREADY)
    })?;
    number_value(dead as u8)
}
/// Port of `format_cb_pane_dead_signal()`; produces `#{pane_dead_signal}` as the terminating signal's name.
/// Returns `None` without a target pane or a ready wait status indicating signal termination.
pub(super) fn format_cb_pane_dead_signal(ft: &mut FormatTree) -> Option<BString> {
    let (flags, status) = with_pane_process(ft, |pane, record| {
        (
            pane.flags(),
            record
                .process()
                .exit_status(),
        )
    })?;
    if flags.contains(PaneFlags::STATUSREADY)
        // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
        && ((status & 0x7f) + 1) as i8
            as i32
            >> 1
            > 0
    {
        return Some(literal_value(&sig2name(status & 0x7f)));
    }
    None
}
/// Port of `format_cb_pane_dead_status()`; produces `#{pane_dead_status}` as the normal process exit code.
/// Returns `None` without a target pane or a ready wait status indicating normal exit.
pub(super) fn format_cb_pane_dead_status(ft: &mut FormatTree) -> Option<BString> {
    let (flags, status) = with_pane_process(ft, |pane, record| {
        (
            pane.flags(),
            record
                .process()
                .exit_status(),
        )
    })?;
    if flags.contains(PaneFlags::STATUSREADY) && status & 0x7f == 0 {
        return number_value((status & 0xff00) >> 8);
    }
    None
}
/// Port of `format_cb_pane_dead_time()`; produces `#{pane_dead_time}` as process exit time in Unix seconds.
/// Returns `None` without a target pane or until its dead status has been drawn and its exit time recorded.
pub(super) fn format_cb_pane_dead_time(ft: &mut FormatTree) -> Option<i64> {
    with_pane_process(ft, |pane, process| {
        let process = process.process();
        if pane
            .flags()
            .contains(PaneFlags::STATUSDRAWN)
        {
            process.dead_time()
        } else {
            None
        }
    })?
}
/// Port of `format_cb_pane_last_output_time()`; produces `#{pane_last_output_time}` as Unix seconds.
/// Returns `None` without a target pane or when no nonzero output timestamp is recorded.
pub(super) fn format_cb_pane_last_output_time(ft: &mut FormatTree) -> Option<i64> {
    with_pane_process(ft, |_, record| {
        record
            .io()
            .last_output_time()
    })
    .filter(|time| *time != 0)
}
/// Port of `format_cb_pane_output_generation()`; produces `#{pane_output_generation}` as the output counter.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_output_generation(ft: &mut FormatTree) -> Option<BString> {
    number_value(with_pane_process(ft, |_, record| {
        record
            .io()
            .output_generation()
    })?)
}
/// Port of `format_cb_pane_last_prompt_time()`; produces `#{pane_last_prompt_time}` as OSC 133 prompt Unix seconds.
/// Returns `None` without a target pane or when no nonzero prompt timestamp is recorded.
pub(super) fn format_cb_pane_last_prompt_time(ft: &mut FormatTree) -> Option<i64> {
    with_pane_process(ft, |_, record| {
        record
            .process()
            .last_prompt_time()
    })
    .filter(|time| *time != 0)
}
/// Port of `format_cb_pane_command_start_time()`; produces `#{pane_command_start_time}` as OSC 133 Unix seconds.
/// Returns `None` without a target pane or when no nonzero command-start timestamp is recorded.
pub(super) fn format_cb_pane_command_start_time(ft: &mut FormatTree) -> Option<i64> {
    with_pane_process(ft, |_, record| {
        record
            .process()
            .command_start_time()
    })
    .filter(|time| *time != 0)
}
/// Port of `format_cb_pane_command_end_time()`; produces `#{pane_command_end_time}` as OSC 133 Unix seconds.
/// Returns `None` without a target pane or when no nonzero command-end timestamp is recorded.
pub(super) fn format_cb_pane_command_end_time(ft: &mut FormatTree) -> Option<i64> {
    with_pane_process(ft, |_, record| {
        record
            .process()
            .command_end_time()
    })
    .filter(|time| *time != 0)
}
/// Port of `format_cb_pane_command_running()`; produces `#{pane_command_running}` as `1` during OSC 133 execution.
/// Otherwise produces `0`; returns `None` without a target pane.
pub(super) fn format_cb_pane_command_running(ft: &mut FormatTree) -> Option<BString> {
    with_pane_process(ft, |_, record| {
        bool_value(
            record
                .process()
                .command_running(),
        )
    })
}
/// Port of `format_cb_pane_command_duration()`; produces `#{pane_command_duration}` as nonnegative seconds.
/// Uses the current clock while the OSC 133 command runs, otherwise its end time.
/// Returns `None` without a target pane or a nonzero command-start timestamp.
pub(super) fn format_cb_pane_command_duration(tree: &mut FormatTree) -> Option<BString> {
    let (running, start, end) = with_pane_process(tree, |_, process| {
        let process = process.process();
        (process.command_running(), process.command_start_time(), process.command_end_time())
    })?;
    if start == 0 {
        return None;
    }
    let end = if running {
        jiff::Timestamp::now().as_second()
    } else {
        end
    };
    number_value(end.max(start) - start)
}
/// Port of `format_cb_pane_command_status()`; produces `#{pane_command_status}` as the OSC 133 exit status.
/// Returns `None` without a target pane or a recorded command result.
pub(super) fn format_cb_pane_command_status(ft: &mut FormatTree) -> Option<BString> {
    let status = with_pane_process(ft, |_, record| {
        record
            .process()
            .command_status()
    })??;
    number_value(status)
}
/// Port of `format_cb_pane_format()`; produces `#{pane_format}` as `1` for a pane-format context, otherwise `0`.
/// Needs no target pane; an unknown target kind still produces `0`.
pub(super) fn format_cb_pane_format(tree: &mut FormatTree) -> Option<BString> {
    Some(bool_value(tree.target_kind() == FormatTargetKind::Pane))
}
/// Port of `format_cb_pane_height()`; produces `#{pane_height}` as pane height in rows.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.size()
                .height,
        )
    })?
}

/// Port of `format_cb_pane_id()`; produces `#{pane_id}` as the `%`-prefixed public pane ID.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_id(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        id_value(
            '%',
            pane.id()
                .get(),
        )
    })?
}

/// Port of `format_cb_pane_index()`; produces `#{pane_index}` with the window's `pane-base-index` applied.
/// Requires a registered pane's parent window; returns `None` without a pane or a matching window entry.
pub(super) fn format_cb_pane_index(tree: &mut FormatTree) -> Option<BString> {
    let (key, parent) = tree.with_pane(|pane| (pane.model_key(), pane.window_key()))?;
    let parent = parent.expect("registered pane has a window");
    let base = tree
        .borrow()
        .options(OptionOwner::Window(parent))
        .number(b"pane-base-index") as u32;
    let index =
        tree.with_model(Some(parent), ModelRegistry::window_storage, |window| window.pane_index(key, base))??;
    number_value(index)
}
/// Port of `format_cb_pane_input_off()`; produces `#{pane_input_off}` as `1` for disabled pane input, else `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_input_off(tree: &mut FormatTree) -> Option<BString> {
    pane_flag(tree, PaneFlags::INPUTOFF)
}

/// Port of `format_cb_pane_unseen_changes()`; produces `#{pane_unseen_changes}` as `1` for unseen changes, else `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_unseen_changes(tree: &mut FormatTree) -> Option<BString> {
    pane_flag(tree, PaneFlags::UNSEENCHANGES)
}

/// Port of `format_cb_pane_last()`; produces `#{pane_last}` as `1` for the last-used pane, otherwise `0`.
/// Returns `None` without a target pane or parent window; an empty last-pane stack produces `0`.
pub(super) fn format_cb_pane_last(tree: &mut FormatTree) -> Option<BString> {
    let (parent, key) = tree.with_pane(|pane| (pane.window_key(), pane.key()))?;
    let last = tree.with_model(parent, ModelRegistry::window_storage, |window| {
        window
            .last_panes()
            .first()
            .copied()
    })?;
    number_value((key == last) as u8)
}
/// Port of `format_cb_pane_left()`; produces `#{pane_left}` as the zero-based left column in the window.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_left(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .x,
        )
    })?
}

/// Port of `format_cb_pane_marked()`; produces `#{pane_marked}` as `1` for the valid marked pane, else `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_marked(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_pane(Pane::model_key)?;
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
            && marked.pane_key() == Some(key),
    ))
}
/// Port of `format_cb_pane_marked_set()`; produces `#{pane_marked_set}` as `1` if any valid pane mark exists.
/// Otherwise produces `0`, but returns `None` without a target pane even though the mark is server-wide.
pub(super) fn format_cb_pane_marked_set(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|_| ())?;
    let borrow = tree.borrow();
    Some(bool_value(
        borrow
            .mux()
            .mux()
            .has_valid_mark(),
    ))
}
/// Port of `format_cb_pane_mode()`; produces `#{pane_mode}` as the top mode descriptor's name.
/// Returns `None` without a target pane or active mode descriptor.
pub(super) fn format_cb_pane_mode(ft: &mut FormatTree) -> Option<BString> {
    let summary = ft
        .borrow()
        .pane_mode_summary(ft.pane_key()?)?;
    Some(literal_value(
        summary
            .name?
            .to_bytes(),
    ))
}
/// Port of `format_cb_pane_pid()`; produces `#{pane_pid}` as the first pane process's decimal PID.
/// Returns `None` without a target pane or an open pane endpoint descriptor.
pub(super) fn format_cb_pane_pid(tree: &mut FormatTree) -> Option<BString> {
    let pid = with_pane_process(tree, |_, record| {
        record
            .io()
            .endpoint()?
            .descriptor()?;
        Some(
            record
                .process()
                .pid(),
        )
    })??;
    number_value(i64::from(pid))
}
/// Port of `format_cb_pane_pipe()`; produces `#{pane_pipe}` as `1` for an open pipe endpoint, otherwise `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_pipe(ft: &mut FormatTree) -> Option<BString> {
    let active = with_pane_process(ft, |_, record| {
        record
            .io()
            .pipe_endpoint()
            .and_then(|endpoint| endpoint.descriptor())
            .is_some()
    })?;
    number_value(active as u8)
}
/// Port of `format_cb_pane_pipe_pid()`; produces `#{pane_pipe_pid}` as the pipe child's decimal PID.
/// An open pipe must have a child; returns `None` without a target pane or open pipe endpoint descriptor.
pub(super) fn format_cb_pane_pipe_pid(tree: &mut FormatTree) -> Option<BString> {
    let pid = with_pane_process(tree, |_, record| {
        record
            .io()
            .pipe_endpoint()?
            .descriptor()?;
        Some(
            record
                .process()
                .pipe_pid()
                .expect("active pipe has a child"),
        )
    })??;
    number_value(i64::from(pid.as_raw()))
}

/// Port of `format_cb_pane_right()`; produces `#{pane_right}` as the inclusive, zero-based right column.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_right(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(|pane| {
        pane.position()
            .x
            + pane
                .size()
                .width as i32
            - 1
    })?)
}
/// Port of `format_cb_pane_search_string()`; produces `#{pane_search_string}` as the last copy-mode search bytes.
/// Returns `None` without a target pane, or an empty value when no search is stored.
pub(super) fn format_cb_pane_search_string(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_pane(Pane::model_key)?;
    let mut value = BString::default();
    tree.borrow()
        .presentation()
        .with_pane_search(key, &mut |search, _| {
            if let Some(search) = search {
                value = BString::from(search);
            }
        });
    Some(value)
}

/// Port of `format_cb_pane_synchronized()`; produces `#{pane_synchronized}` as the `synchronize-panes` option bit.
/// Reads inherited options after releasing the pane borrow; returns `None` without a target pane.
pub(super) fn format_cb_pane_synchronized(tree: &mut FormatTree) -> Option<BString> {
    let owner = tree.with_pane(|pane| OptionOwner::Pane(pane.model_key()))?;
    let synchronized = tree
        .borrow()
        .options(owner)
        .number(b"synchronize-panes");
    Some(literal_value(if synchronized != 0 { b"1" } else { b"0" }))
}

/// Port of `format_cb_pane_top()`; produces `#{pane_top}` as the zero-based top row in the window.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_top(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .y,
        )
    })?
}

/// Port of `format_cb_pane_tty()`; produces `#{pane_tty}` as the pane's terminal device name.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_tty(tree: &mut FormatTree) -> Option<BString> {
    with_pane_process(tree, |_, record| {
        literal_value(
            record
                .process()
                .tty(),
        )
    })
}

/// Port of `format_cb_pane_unzoomed_height()`; produces `#{pane_unzoomed_height}` from saved or current layout.
/// Excludes a reserved horizontal border; returns `None` without a pane, parent window, layout cell or root.
pub(super) fn format_cb_pane_unzoomed_height(tree: &mut FormatTree) -> Option<BString> {
    let (key, parent, saved_cell, current_cell) = tree
        .with_pane(|pane| (pane.model_key(), pane.window_key(), pane.saved_layout_cell(), pane.layout_cell()))?;
    let cell = saved_cell.or(current_cell)?;
    let (mut height, floating, root) = tree.with_model(parent, ModelRegistry::window_storage, |window| {
        (
            window
                .layout()
                .geometry(cell)
                .sy,
            window
                .layout()
                .is_floating(cell),
            window
                .saved_layout_root()
                .or(window.layout_root()),
        )
    })?;
    let root = root?;
    let status = if saved_cell == Some(cell) && !floating {
        crate::mux::window::PaneStatus::for_window(
            tree.borrow()
                .clients()
                .options(),
            parent.expect("pane has a window"),
        )
    } else {
        let borrow = tree.borrow();
        let mode = borrow
            .pane_mode_facts(key)
            .expect("pane disappeared");
        crate::mux::window::PaneStatus::for_pane(
            borrow
                .mux()
                .mux(),
            borrow
                .clients()
                .options(),
            key,
            mode,
        )
    };
    let border = tree.with_model(parent, ModelRegistry::window_storage, |window| {
        window
            .layout()
            .add_horizontal_border(root, cell, status)
    })?;
    if !floating && border && height > 1 {
        height -= 1;
    }
    number_value(height)
}
/// Port of `format_cb_pane_unzoomed_width()`; produces `#{pane_unzoomed_width}` from saved or current layout.
/// Subtracts reserved scrollbar width/padding, clamped to minimum pane size.
/// Returns `None` without a target pane, parent window or layout cell.
pub(super) fn format_cb_pane_unzoomed_width(tree: &mut FormatTree) -> Option<BString> {
    let (mut width, reserve, scrollbar_width, scrollbar_pad) = tree
        .borrow()
        .with_registry_and_screens(|registry, screens| {
            let pane = registry.pane(tree.pane_key()?)?;
            let window = registry.window_storage(pane.window_key()?)?;
            let saved = pane.saved_layout_cell();
            let cell = saved.or(pane.layout_cell())?;
            let alternate = screens
                .get(pane.model_key())
                .is_some_and(|screens| screens.is_alternate());
            let reserve = if saved.is_some() {
                !alternate
                    && window
                        .scrollbar()
                        .0
                        == ScrollbarMode::On
            } else {
                pane.reserves_scrollbar(
                    window,
                    pane.scrollbar_modes(registry, window)
                        .active_hides,
                    alternate,
                )
            };
            Some((
                window
                    .layout()
                    .geometry(cell)
                    .sx,
                reserve,
                pane.scrollbar_style()
                    .scrollbar_width(),
                pane.scrollbar_style()
                    .scrollbar_pad(),
            ))
        })?;
    if reserve {
        let reserved = scrollbar_width.max(1) + scrollbar_pad.max(0);
        width = (width as i32 - reserved).max(MIN_PANE_SIZE as i32) as u32;
    }
    number_value(width)
}
/// Port of `format_cb_pane_width()`; produces `#{pane_width}` as pane width in columns.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.size()
                .width,
        )
    })?
}

/// Port of `format_cb_pane_x()`; produces `#{pane_x}` as the zero-based X offset, also exposed by `#{pane_left}`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_x(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .x,
        )
    })?
}

/// Port of `format_cb_pane_y()`; produces `#{pane_y}` as the zero-based Y offset, also exposed by `#{pane_top}`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_y(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .y,
        )
    })?
}

/// Port of `format_cb_pane_z()`; produces `#{pane_z}` as the pane's tmux stacking index.
/// Returns `None` without a target pane, parent window or matching entry in its Z-order list.
pub(super) fn format_cb_pane_z(tree: &mut FormatTree) -> Option<BString> {
    let index = tree
        .borrow()
        .with_registry(|registry| {
            crate::mux::window::WindowRegistry::new(registry).pane_zindex(tree.pane_key()?)
        })?;
    number_value(index)
}
/// Port of `format_cb_pane_zoomed_flag()`; produces `#{pane_zoomed_flag}` as `1` for a zoomed pane, otherwise `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_pane_zoomed_flag(ft: &mut FormatTree) -> Option<BString> {
    pane_flag(ft, PaneFlags::ZOOMED)
}

/// Reads a target pane's flag as decimal `0` or `1`; returns `None` without that pane.
fn pane_flag(tree: &FormatTree, flag: PaneFlags) -> Option<BString> {
    number_value(tree.with_pane(|pane| {
        pane.flags()
            .contains(flag)
    })? as u8)
}

#[cfg(test)]
mod tests {
    use super::{BString, format_cb_start_command_list, join_start_command_arguments};
    use crate::format::test_support::tree;

    /// A tree created before a mode change still reads status facts at each builtin query.
    #[test]
    fn status_formats_follow_the_current_hiding_mode_lazily() {
        use crate::kernel::geometry::Point;
        use crate::mux::window::PaneFlags;
        use crate::ui::mode::WindowModeEntry;
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;

        static MODE: ModeFixture =
            ModeFixture::new(&MODE, c"hidden-status", WindowPanesFlags::HIDE_PANE_STATUS, |_, ()| {});
        let fixture = crate::emulator::test_support::input::PaneFixture::new(0);
        let core = fixture.core();
        let ui = core.ui_borrow();
        let mux = core.mux_borrow();
        let globals = mux.globals();
        let key = fixture.pane();
        let mut formats = tree(core);
        formats.defaults_by_key(None, None, None, Some(key));
        for (status, y, visible, hidden) in
            [(1, 1, b"1|0|4".as_slice(), b"0|0|5".as_slice()), (2, -1, b"0|1|4", b"0|0|5")]
        {
            globals
                .global_window_options()
                .borrow_mut()
                .set_number(b"pane-border-status", status);
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.set_position(Point {
                    x: 0,
                    y,
                });
                pane.insert_flags(PaneFlags::ZOOMED);
            });
            let query = b"#{pane_at_top}|#{pane_at_bottom}|#{pane_unzoomed_height}";
            assert_eq!(formats.expand(query), visible);
            let entry = mux.with_registry(|registry| {
                WindowModeEntry::new(
                    registry
                        .pane(key)
                        .unwrap(),
                    None,
                    MODE.descriptor(),
                    ui.new_mode_instance(),
                )
            });
            ui.with_pane_ui_mut(key, |ui| ui.insert_mode_entry(0, entry))
                .unwrap();
            assert_eq!(formats.expand(query), hidden);
            ui.with_pane_ui_mut(key, |ui| {
                let id = ui.remove_mode_from_stack(0);
                drop(ui.take_mode_entry(id));
            });
            assert_eq!(formats.expand(query), visible);
        }
    }

    mod command_result {
        use super::super::{
            BString, Pane, format_cb_pane_command_duration, format_cb_pane_command_end_time,
            format_cb_pane_command_start_time, format_cb_pane_command_status, format_cb_pane_dead_signal,
            format_cb_pane_dead_status, format_cb_pane_dead_time, format_cb_pane_last_output_time,
            format_cb_pane_last_prompt_time, format_cb_pane_output_generation, format_cb_pane_pipe_pid,
        };
        use super::tree;
        use crate::emulator::test_support::input::PaneFixture;

        /// Direct model fixtures retain empty-pane process formats without creating a companion record.
        #[test]
        fn unregistered_process_reads_keep_empty_pane_defaults() {
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let pane = mux.with_registry_mut(|registry| registry.insert_pane(Box::new(Pane::empty())));
            let mut tree = tree(&core);
            tree.defaults_by_key(None, None, None, Some(pane));
            assert_eq!(mux.with_pane_process(pane, |_| ()), None);
            // The bare model has no parent/options identity; exercise the process callbacks directly.
            assert_eq!(format_cb_pane_dead_status(&mut tree), None);
            assert_eq!(format_cb_pane_dead_signal(&mut tree), None);
            assert_eq!(format_cb_pane_dead_time(&mut tree), None);
            assert_eq!(format_cb_pane_pipe_pid(&mut tree), None);
            assert_eq!(format_cb_pane_last_prompt_time(&mut tree), None);
            assert_eq!(format_cb_pane_last_output_time(&mut tree), None);
            assert_eq!(format_cb_pane_output_generation(&mut tree), Some(BString::from(b"0")));
            assert_eq!(format_cb_pane_command_start_time(&mut tree), None);
            assert_eq!(format_cb_pane_command_end_time(&mut tree), None);
            assert_eq!(format_cb_pane_command_duration(&mut tree), None);
            assert_eq!(format_cb_pane_command_status(&mut tree), Some(BString::from(b"0")));
            assert_eq!(mux.with_pane_process(pane, |_| ()), None);
        }

        /// Given OSC command events, when formatted, then an absent result is empty and byte statuses are decimal.
        #[test]
        fn shell_results_keep_absent_and_completed_output() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            for (input, expected) in [
                (b"".as_slice(), b"".as_slice()),
                (b"\x1b]133;C\x07", b""),
                (b"\x1b]133;D;0\x07", b"0"),
                (b"\x1b]133;C\x07\x1b]133;D;255\x07", b"255"),
                (b"\x1b]133;C\x07", b""),
            ] {
                // When
                fixture.parse(input);
                let mut tree = tree(core);
                tree.defaults_by_key(None, None, None, Some(fixture.pane()));
                let output = tree.expand(b"#{pane_command_status}");

                // Then
                assert_eq!(output, expected, "input {input:?}");
            }
        }
    }

    mod model_reads {
        use super::super::{BString, format_cb_pane_dead_signal};
        use super::tree;
        use crate::kernel::geometry::Point;

        /// Given pane geometry, process bytes and wait status, when expanded, then distinct fields keep their values.
        #[test]
        fn geometry_process_and_exit_values_keep_their_format_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            crate::config::test_support::install_non_command_defaults(&core);
            let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 31, 13, 0, 0);
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    for _ in 0..19 {
                        registry.allocate_pane_id();
                    }
                });
            let pane =
                crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let process = processes
                        .get_mut(pane)
                        .unwrap()
                        .process_mut();
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.set_position(Point {
                        x: 4,
                        y: 6,
                    });
                    process.set_argv(vec![BString::from(b"cmd-\xff"), BString::from(b"two words")]);
                    process.set_shell(BString::from(b"/bin/sh"));
                    process.set_cwd(BString::from(b"/cwd-\xfe"));
                    pane.record_exit_status(process, 7 << 8);
                    pane.mark_dead(process, 123);
                });
            let mut tree = tree(&core);
            tree.defaults_by_key(None, None, None, Some(pane));

            // When
            let format = concat!(
                "#{pane_id}|#{pane_width}x#{pane_height}|#{pane_left},#{pane_top},#{pane_right},#{pane_bottom}|",
                "#{pane_start_path}|#{pane_start_command_list}|#{pane_dead}|#{pane_dead_status}|#{pane_dead_time}",
            );
            let result = tree.expand(format.as_bytes());

            // Then
            assert_eq!(result, b"%19|31x13|4,6,34,18|/cwd-\xfe|'cmd-\xff' 'two words'|1|7|123", "{result:?}");
            assert_eq!(format_cb_pane_dead_signal(&mut tree), None);
        }
    }

    /// Output formats read the companion without altering parser generation or the timestamp sentinel.
    #[test]
    fn output_formats_read_io_metadata_and_preserve_the_zero_time_sentinel() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = crate::emulator::test_support::input::PaneFixture::new(0);
        let core = fixture.core();
        let key = fixture.pane();
        let mut tree = tree(core);
        tree.defaults_by_key(None, None, None, Some(key));
        assert_eq!(tree.expand(b"#{pane_output_generation}|#{pane_last_output_time}"), b"0|");
        core.mux_borrow()
            .with_pane_process_mut(key, |record| {
                record
                    .io_mut()
                    .record_output_time(123)
            });
        fixture.parse(b"A");
        fixture.parse(b"");
        assert_eq!(tree.expand(b"#{pane_output_generation}|#{pane_last_output_time}"), b"1|123");
        core.mux_borrow()
            .with_pane_process_mut(key, |record| {
                record
                    .io_mut()
                    .record_output_time(0)
            });
        assert_eq!(tree.expand(b"#{pane_output_generation}|#{pane_last_output_time}"), b"1|");
    }

    mod foreground_process {
        use super::super::{BString, Pane, format_cb_current_command, format_cb_current_path};
        use super::tree;
        use crate::runtime::test_support::pending_endpoint;

        /// Given raw foreground argv[0] and cwd, then the name keeps byte-wise rejection and cwd keeps bytes.
        #[test]
        fn foreground_process_name_and_directory_keep_non_utf8_bytes() {
            use std::io::{Read, Write};
            use std::os::unix::ffi::OsStrExt;
            use std::process::{Command, Stdio};

            // Given
            let root = std::path::Path::new(env!("SOMA_REPO_ROOT"))
                .join("_ref/tmp")
                .join(format!("foreground-process-{}", std::process::id()));
            let cwd = root.join(std::ffi::OsStr::from_bytes(b"cwd-\xfe"));
            std::fs::create_dir_all(&cwd).unwrap();
            struct Cleanup {
                child: std::process::Child,
                root: std::path::PathBuf,
            }
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    let _ = self
                        .child
                        .kill();
                    let _ = self
                        .child
                        .wait();
                    std::fs::remove_dir_all(&self.root).unwrap();
                }
            }
            let (pty_master, pty_slave) = crate::platform::pty::open_pty(None, None)
                .unwrap()
                .into_parts();
            let mut master = std::fs::File::from(
                pty_master
                    .try_clone()
                    .unwrap(),
            );
            // Keep the timeout wrapper's argv ASCII; only the child shell constructs the raw process name.
            let script = concat!(
                "exec -a \"$(printf 'foreground-\\377-job')\" /usr/bin/python3 ",
                "-c 'import os; os.write(1, os.read(0, 64)); os.read(0, 64)'",
            );
            let mut command = Command::new("/usr/bin/timeout");
            command
                .args(["--foreground", "3", "/usr/bin/setsid", "--ctty", "/bin/bash", "-c", script])
                .current_dir(&cwd);
            command
                .stdin(Stdio::from(pty_slave))
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit());
            let child = command
                .spawn()
                .unwrap();
            let mut cleanup = Cleanup {
                child,
                root,
            };
            // Synchronize through the real foreground process, not a polling loop or a timing assumption.
            master
                .write_all(b"ready\n")
                .unwrap();
            let mut ready = [0; 6];
            let stdout = cleanup
                .child
                .stdout
                .as_mut()
                .unwrap();
            stdout
                .read_exact(&mut ready)
                .unwrap();
            assert_eq!(&ready, b"ready\n");
            let process_group = rustix::termios::tcgetpgrp(&master)
                .unwrap()
                .as_raw_pid();
            let command_line = std::fs::read(format!("/proc/{process_group}/cmdline")).unwrap();
            assert!(command_line.starts_with(b"foreground-\xff-job\0"), "raw argv[0] was not installed");
            let core = crate::app::core::test_support::test_core();
            let pane = Pane::empty();
            let key = core
                .mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let key = registry.insert_pane(Box::new(pane));
                    use crate::process::PaneProcessRecord;
                    let mut record = PaneProcessRecord::default();
                    record
                        .io_mut()
                        .install_endpoint(*pending_endpoint(pty_master, true, true));
                    record
                        .process_mut()
                        .set_shell(BString::from(b"/bin/sh"));
                    processes
                        .register(key, record)
                        .unwrap();
                    key
                });
            let mut tree = tree(&core);
            tree.defaults_by_key(None, None, None, Some(key));

            // When / Then
            // The existing window-name rule rejects invalid UTF-8 in the middle, rather than replacing it.
            assert_eq!(format_cb_current_command(&mut tree), Some(BString::default()));
            assert_eq!(
                format_cb_current_path(&mut tree),
                Some(BString::from(
                    cwd.as_os_str()
                        .as_bytes()
                ))
            );
            master
                .write_all(b"\x04")
                .unwrap();
            assert!(
                cleanup
                    .child
                    .wait()
                    .unwrap()
                    .success(),
                "foreground fixture did not exit on EOF"
            );
        }

        /// Given no PTY or a non-terminal descriptor, when queried, then raw start-command bytes supply the name.
        #[test]
        fn missing_foreground_process_uses_the_start_command_and_has_no_cwd() {
            // Given
            for with_descriptor in [false, true] {
                let core = crate::app::core::test_support::test_core();
                let pane = Pane::empty();
                use crate::process::PaneProcessRecord;
                let mut record = PaneProcessRecord::default();
                if with_descriptor {
                    let file = std::fs::File::open("/dev/null").unwrap();
                    record
                        .io_mut()
                        .install_endpoint(*pending_endpoint(file.into(), true, true));
                }
                let key = core
                    .mux_borrow()
                    .with_registry_and_pane_process_mut(|registry, processes| {
                        let key = registry.insert_pane(Box::new(pane));
                        record
                            .process_mut()
                            .set_argv(vec![BString::from(b"/usr/bin/raw-\xff")]);
                        record
                            .process_mut()
                            .set_shell(BString::from(b"/bin/sh"));
                        processes
                            .register(key, record)
                            .unwrap();
                        key
                    });
                let mut tree = tree(&core);
                tree.defaults_by_key(None, None, None, Some(key));
                // When / Then
                assert_eq!(format_cb_current_command(&mut tree), Some(BString::from(b"raw-\\\\377")));
                assert_eq!(format_cb_current_path(&mut tree), None);
            }
        }
    }

    #[test]
    fn a_pane_without_a_start_command_has_no_value() {
        let core = crate::app::core::test_support::test_core();
        let mut tree = tree(&core);
        let value = format_cb_start_command_list(&mut tree);
        assert!(value.is_none(), "a tree without a pane produced a value");
    }

    #[test]
    fn a_pane_with_no_arguments_joins_to_an_empty_value() {
        assert_eq!(start_command_list(&[]), Some(Vec::new()));
    }

    #[test]
    fn arguments_are_quoted_and_separated_by_one_space() {
        assert_eq!(start_command_list(&[b"a"]), Some(b"'a'".to_vec()));
        assert_eq!(start_command_list(&[b"a", b"b c", b""]), Some(b"'a' 'b c' ''".to_vec()));
    }

    #[test]
    fn arguments_keep_their_raw_bytes_inside_the_quoting() {
        assert_eq!(start_command_list(&[b"it's"]), Some(br"'it'\''s'".to_vec()));
        assert_eq!(start_command_list(&[br"a\b"]), Some(br"'a\b'".to_vec()));
        assert_eq!(start_command_list(&[b"one\ntwo", b"\xff\xfe"]), Some(b"'one\ntwo' '\xff\xfe'".to_vec()));
    }

    fn start_command_list(arguments: &[&[u8]]) -> Option<Vec<u8>> {
        let owned: Vec<BString> = arguments
            .iter()
            .map(|argument| BString::from(*argument))
            .collect();
        Some(join_start_command_arguments(&owned).into())
    }
}
