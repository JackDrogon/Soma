use super::*;
use crate::mux::window::{MIN_PANE_SIZE, ScrollbarMode};

pub(super) fn format_cb_start_command(ft: &mut FormatTree) -> Option<BString> {
    let arguments = ft.with_pane(|pane| {
        cmd_stringify_words(
            ft.core()
                .utf8(),
            pane.argv()
                .iter()
                .map(|word| word.as_slice()),
        )
    })?;
    Some(composed_value(|value| value.bytes(&arguments)))
}
pub(in crate::format) fn format_cb_start_command_list(ft: &mut FormatTree) -> Option<BString> {
    ft.with_pane(|pane| join_start_command_arguments(pane.argv()))
}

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
pub(super) fn format_cb_start_path(ft: &mut FormatTree) -> Option<BString> {
    ft.with_pane(|pane| match pane.cwd() {
        Some(cwd) => literal_value(cwd),
        None => literal_value(b""),
    })
}
pub(super) fn format_cb_current_command(tree: &mut FormatTree) -> Option<BString> {
    let process_name = tree.with_pane(|pane| {
        pane.shell()?;
        // This synchronous OS query cannot re-enter the registry; the descriptor stays borrowed from the pane.
        Some(osdep_get_name(pane.descriptor(), pane.tty()))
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
            let (shell, arguments) = tree.with_pane(|pane| {
                let shell = BString::from(
                    pane.shell()
                        .expect("pane shell present"),
                );
                let arguments = cmd_stringify_words(
                    tree.core()
                        .utf8(),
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
        tree.core()
            .utf8(),
        &command,
    )))
}
pub(super) fn format_cb_current_path(tree: &mut FormatTree) -> Option<BString> {
    let cwd = tree.with_pane(|pane| osdep_get_cwd(pane.descriptor()))??;
    Some(literal_value(&cwd))
}

pub(super) fn format_cb_pane_fg(tree: &mut FormatTree) -> Option<BString> {
    Some(BString::from(
        pane_default_colours(tree)?
            .foreground
            .to_string(),
    ))
}

fn pane_default_colours(tree: &FormatTree) -> Option<Cell> {
    let key = tree.pane_key()?;
    tree.core()
        .with_registry(|registry| {
            registry
                .pane(key)
                .map(|_| ())
        })?;
    Some(
        TtyPaneStyle::new(tree.core(), key)
            .colours()
            .0,
    )
}
pub(super) fn format_cb_pane_flags(tree: &mut FormatTree) -> Option<BString> {
    tree.core()
        .with_registry(|registry| {
            let pane = registry.pane(tree.pane_key()?)?;
            let window = registry.window_storage(pane.window_key()?)?;
            Some(literal_value(&pane.printable_flags(window)))
        })
}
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
pub(super) fn format_cb_pane_modal_flag(ft: &mut FormatTree) -> Option<BString> {
    let (parent, key) = ft.with_pane(|pane| (pane.window_key(), pane.key()))?;
    let modal = ft.with_model(parent, ModelRegistry::window_storage, Window::modal_key)?;
    number_value((key == modal) as u8)
}
pub(super) fn format_cb_pane_bg(tree: &mut FormatTree) -> Option<BString> {
    Some(BString::from(
        pane_default_colours(tree)?
            .background
            .to_string(),
    ))
}

pub(super) fn format_cb_pane_in_mode(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(Pane::mode_count)? as u32)
}
pub(super) fn format_cb_pane_at_top(tree: &mut FormatTree) -> Option<BString> {
    let (key, yoff) = tree.with_pane(|pane| {
        (
            pane.model_key(),
            pane.position()
                .y,
        )
    })?;
    // The status lookup reads inherited options and must not hold the registry borrow.
    let status = tree
        .core()
        .panes()
        .pane_status(key);
    Some(bool_value(yoff == i32::from(status == crate::mux::window::PaneStatus::Top)))
}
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
    let status = tree
        .core()
        .panes()
        .pane_status(key);
    Some(bool_value(bottom == height as i32 - i32::from(status == crate::mux::window::PaneStatus::Bottom)))
}

pub(super) fn format_cb_pane_active(tree: &mut FormatTree) -> Option<BString> {
    let (parent, key) = tree.with_pane(|pane| (pane.window_key(), pane.key()))?;
    let active = tree.with_model(parent, ModelRegistry::window_storage, Window::active_key)?;
    number_value((key == active) as u8)
}
pub(super) fn format_cb_pane_at_left(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        Some(bool_value(
            pane.position()
                .x
                == 0,
        ))
    })?
}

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
pub(super) fn format_cb_pane_dead(ft: &mut FormatTree) -> Option<BString> {
    let dead = ft.with_pane(|pane| {
        let has_fd = pane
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
pub(super) fn format_cb_pane_dead_signal(ft: &mut FormatTree) -> Option<BString> {
    let (flags, status) = ft.with_pane(|pane| (pane.flags(), pane.exit_status()))?;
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
pub(super) fn format_cb_pane_dead_status(ft: &mut FormatTree) -> Option<BString> {
    let (flags, status) = ft.with_pane(|pane| (pane.flags(), pane.exit_status()))?;
    if flags.contains(PaneFlags::STATUSREADY) && status & 0x7f == 0 {
        return number_value((status & 0xff00) >> 8);
    }
    None
}
pub(super) fn format_cb_pane_dead_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(|pane| {
        if pane
            .flags()
            .contains(PaneFlags::STATUSDRAWN)
        {
            pane.dead_time()
        } else {
            None
        }
    })?
}
pub(super) fn format_cb_pane_last_output_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(Pane::last_output_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_output_generation(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(Pane::output_generation)?)
}
pub(super) fn format_cb_pane_last_prompt_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(Pane::last_prompt_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_command_start_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(Pane::command_start_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_command_end_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(Pane::command_end_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_command_running(ft: &mut FormatTree) -> Option<BString> {
    pane_flag(ft, PaneFlags::CMDRUNNING)
}
pub(super) fn format_cb_pane_command_duration(tree: &mut FormatTree) -> Option<BString> {
    let (flags, start, end) =
        tree.with_pane(|pane| (pane.flags(), pane.command_start_time(), pane.command_end_time()))?;
    if start == 0 {
        return None;
    }
    let end = if flags.contains(PaneFlags::CMDRUNNING) {
        jiff::Timestamp::now().as_second()
    } else {
        end
    };
    number_value(end.max(start) - start)
}
pub(super) fn format_cb_pane_command_status(ft: &mut FormatTree) -> Option<BString> {
    let status = ft.with_pane(Pane::command_status)??;
    number_value(status)
}
pub(super) fn format_cb_pane_format(tree: &mut FormatTree) -> Option<BString> {
    Some(bool_value(tree.target_kind() == FormatTargetKind::Pane))
}
pub(super) fn format_cb_pane_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.size()
                .height,
        )
    })?
}

pub(super) fn format_cb_pane_id(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        id_value(
            '%',
            pane.id()
                .get(),
        )
    })?
}

pub(super) fn format_cb_pane_index(tree: &mut FormatTree) -> Option<BString> {
    let (key, parent) = tree.with_pane(|pane| (pane.model_key(), pane.window_key()))?;
    let parent = parent.expect("registered pane has a window");
    let base = tree
        .core()
        .options(OptionOwner::Window(parent))
        .number(b"pane-base-index") as u32;
    let index =
        tree.with_model(Some(parent), ModelRegistry::window_storage, |window| window.pane_index(key, base))??;
    number_value(index)
}
pub(super) fn format_cb_pane_input_off(tree: &mut FormatTree) -> Option<BString> {
    pane_flag(tree, PaneFlags::INPUTOFF)
}

pub(super) fn format_cb_pane_unseen_changes(tree: &mut FormatTree) -> Option<BString> {
    pane_flag(tree, PaneFlags::UNSEENCHANGES)
}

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
pub(super) fn format_cb_pane_left(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .x,
        )
    })?
}

pub(super) fn format_cb_pane_marked(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_pane(Pane::model_key)?;
    let marked = tree
        .core()
        .server_state()
        .marked_pane();
    Some(bool_value(ServerActions::new(tree.core()).has_valid_mark() && marked.pane_key() == Some(key)))
}
pub(super) fn format_cb_pane_marked_set(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|_| ())?;
    Some(bool_value(ServerActions::new(tree.core()).has_valid_mark()))
}
pub(super) fn format_cb_pane_mode(ft: &mut FormatTree) -> Option<BString> {
    let descriptor = ft.with_pane(Pane::current_mode_descriptor)??;
    Some(literal_value(
        descriptor
            .name
            .to_bytes(),
    ))
}
pub(super) fn format_cb_pane_pid(tree: &mut FormatTree) -> Option<BString> {
    let pid = tree.with_pane(|pane| {
        pane.endpoint()?
            .descriptor()?;
        Some(pane.pid())
    })??;
    number_value(i64::from(pid))
}
pub(super) fn format_cb_pane_pipe(ft: &mut FormatTree) -> Option<BString> {
    let active = ft.with_pane(|pane| {
        pane.pipe_endpoint()
            .and_then(|endpoint| endpoint.descriptor())
            .is_some()
    })?;
    number_value(active as u8)
}
pub(super) fn format_cb_pane_pipe_pid(tree: &mut FormatTree) -> Option<BString> {
    let pid = tree.with_pane(|pane| {
        pane.pipe_endpoint()?
            .descriptor()?;
        Some(
            pane.pipe_pid()
                .expect("active pipe has a child"),
        )
    })??;
    number_value(i64::from(pid.as_raw()))
}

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
pub(super) fn format_cb_pane_search_string(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        Some(
            match pane
                .search()
                .0
            {
                Some(search) => BString::from(search),
                None => BString::default(),
            },
        )
    })?
}

pub(super) fn format_cb_pane_synchronized(tree: &mut FormatTree) -> Option<BString> {
    let owner = tree.with_pane(|pane| OptionOwner::Pane(pane.model_key()))?;
    let synchronized = option_number(tree.core(), owner, b"synchronize-panes");
    Some(literal_value(if synchronized != 0 { b"1" } else { b"0" }))
}

pub(super) fn format_cb_pane_top(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .y,
        )
    })?
}

pub(super) fn format_cb_pane_tty(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| Some(literal_value(pane.tty())))?
}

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
        tree.core()
            .window_pane_status(parent.expect("pane has a window"))
    } else {
        tree.core()
            .panes()
            .pane_status(key)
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
pub(super) fn format_cb_pane_unzoomed_width(tree: &mut FormatTree) -> Option<BString> {
    let (mut width, reserve, scrollbar_width, scrollbar_pad) = tree
        .core()
        .with_registry(|registry| {
            let pane = registry.pane(tree.pane_key()?)?;
            let window = registry.window_storage(pane.window_key()?)?;
            let saved = pane.saved_layout_cell();
            let cell = saved.or(pane.layout_cell())?;
            let reserve = if saved.is_some() {
                pane.base()
                    .saved_grid()
                    .is_none()
                    && window
                        .scrollbar()
                        .0
                        == ScrollbarMode::On
            } else {
                pane.reserves_scrollbar(window, registry)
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
pub(super) fn format_cb_pane_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.size()
                .width,
        )
    })?
}

pub(super) fn format_cb_pane_x(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .x,
        )
    })?
}

pub(super) fn format_cb_pane_y(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.position()
                .y,
        )
    })?
}

pub(super) fn format_cb_pane_z(tree: &mut FormatTree) -> Option<BString> {
    let index = tree
        .core()
        .with_registry(|registry| {
            crate::mux::window::WindowRegistry::new(registry).pane_zindex(tree.pane_key()?)
        })?;
    number_value(index)
}
pub(super) fn format_cb_pane_zoomed_flag(ft: &mut FormatTree) -> Option<BString> {
    pane_flag(ft, PaneFlags::ZOOMED)
}

fn pane_flag(tree: &FormatTree, flag: PaneFlags) -> Option<BString> {
    number_value(tree.with_pane(|pane| {
        pane.flags()
            .contains(flag)
    })? as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::test_support::tree;

    mod command_result {
        use super::*;

        /// Given OSC command events, when formatted, then an absent result is empty and byte statuses are decimal.
        #[test]
        fn shell_results_keep_absent_and_completed_output() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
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
        use super::*;
        use crate::geometry::Point;

        /// Given pane geometry, process bytes and wait status, when expanded, then distinct fields keep their values.
        #[test]
        fn geometry_process_and_exit_values_keep_their_format_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            crate::config::options::test_support::install_non_command_defaults(&core);
            let window = core
                .windows()
                .create_window(31, 13, 0, 0);
            core.with_registry_mut(|registry| {
                for _ in 0..19 {
                    registry.allocate_pane_id();
                }
            });
            let pane = core
                .panes()
                .add(window, None, 0, Default::default());
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                pane.set_position(Point {
                    x: 4,
                    y: 6,
                });
                pane.set_argv(vec![BString::from(b"cmd-\xff"), BString::from(b"two words")]);
                pane.set_shell(BString::from(b"/bin/sh"));
                pane.set_cwd(BString::from(b"/cwd-\xfe"));
                pane.record_exit_status(7 << 8);
                pane.mark_dead(123);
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

    mod foreground_process {
        use super::*;

        /// Given raw foreground argv[0] and cwd, then the name keeps byte-wise rejection and cwd keeps bytes.
        #[test]
        fn foreground_process_name_and_directory_keep_non_utf8_bytes() {
            use std::io::{Read, Write};
            use std::os::unix::ffi::OsStrExt;
            use std::process::{Command, Stdio};

            // Given
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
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
            let pty = crate::platform::pty::open_pty(None, None).unwrap();
            let mut master = std::fs::File::from(
                pty.master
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
                .stdin(Stdio::from(pty.slave))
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
            let mut pane = Pane::empty();
            pane.set_shell(BString::from(b"/bin/sh"));
            pane.install_endpoint(*crate::app::endpoint::test_support::pending_endpoint(pty.master, true, true));
            let key = core.with_registry_mut(|registry| registry.insert_pane(Box::new(pane)));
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
                let mut pane = Pane::empty();
                pane.set_argv(vec![BString::from(b"/usr/bin/raw-\xff")]);
                pane.set_shell(BString::from(b"/bin/sh"));
                if with_descriptor {
                    let file = std::fs::File::open("/dev/null").unwrap();
                    pane.install_endpoint(*crate::app::endpoint::test_support::pending_endpoint(
                        file.into(),
                        true,
                        true,
                    ));
                }
                let key = core.with_registry_mut(|registry| registry.insert_pane(Box::new(pane)));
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
