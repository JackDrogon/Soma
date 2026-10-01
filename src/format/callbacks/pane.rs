use super::*;

pub(super) fn format_cb_start_command(ft: &mut FormatTree) -> Option<BString> {
    let arguments = ft.with_pane(|pane| {
        cmd_stringify_words(
            pane.argv
                .iter()
                .map(|word| word.as_slice()),
        )
    })?;
    Some(composed_value(|value| value.bytes(&arguments)))
}
pub(in crate::format) fn format_cb_start_command_list(ft: &mut FormatTree) -> Option<BString> {
    ft.with_pane(|pane| join_start_command_arguments(&pane.argv))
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
    ft.with_pane(|pane| match &pane.cwd {
        Some(cwd) => literal_value(cwd),
        None => literal_value(b""),
    })
}
pub(super) fn format_cb_current_command(tree: &mut FormatTree) -> Option<BString> {
    let process_name = tree.with_pane(|pane| {
        pane.shell
            .as_ref()?;
        // This synchronous OS query cannot re-enter the registry; the descriptor stays borrowed from the pane.
        Some(osdep_get_name(pane.descriptor(), &pane.tty))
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
                let shell = pane
                    .shell
                    .clone()
                    .expect("pane shell present");
                let arguments = cmd_stringify_words(
                    pane.argv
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
    Some(literal_value(&parse_window_name(&command)))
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
                .layout
                .is_floating(cell)
        })?,
        None => false,
    };
    number_value(floating as u8)
}
pub(super) fn format_cb_pane_modal_flag(ft: &mut FormatTree) -> Option<BString> {
    let (parent, key) = ft.with_pane(|pane| (pane.window_key(), pane.key))?;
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
    let (key, yoff) = tree.with_pane(|pane| (pane.model_key(), pane.yoff))?;
    // The status lookup reads inherited options and must not hold the registry borrow.
    let status = tree
        .core()
        .panes()
        .pane_status(key);
    Some(bool_value(yoff == i32::from(status == crate::mux::window::PaneStatus::Top)))
}
pub(super) fn format_cb_pane_at_bottom(tree: &mut FormatTree) -> Option<BString> {
    let (key, parent, bottom) =
        tree.with_pane(|pane| (pane.model_key(), pane.window_key(), pane.yoff + pane.sy as i32))?;
    let height = tree.with_model(parent, ModelRegistry::window_storage, |window| window.sy)?;
    let status = tree
        .core()
        .panes()
        .pane_status(key);
    Some(bool_value(bottom == height as i32 - i32::from(status == crate::mux::window::PaneStatus::Bottom)))
}

pub(super) fn format_cb_pane_active(tree: &mut FormatTree) -> Option<BString> {
    let (parent, key) = tree.with_pane(|pane| (pane.window_key(), pane.key))?;
    let active = tree.with_model(parent, ModelRegistry::window_storage, Window::active_key)?;
    number_value((key == active) as u8)
}
pub(super) fn format_cb_pane_at_left(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        if pane.xoff == 0 as i32 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    })?
}

pub(super) fn format_cb_pane_at_right(tree: &mut FormatTree) -> Option<BString> {
    let (parent, right) = tree.with_pane(|pane| (pane.window_key(), pane.xoff + pane.sx as i32))?;
    let width = tree.with_model(parent, ModelRegistry::window_storage, |window| window.sx)?;
    number_value((right == width as i32) as u8)
}
pub(super) fn format_cb_pane_bottom(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(|pane| pane.yoff + pane.sy as i32 - 1)?)
}
pub(super) fn format_cb_pane_dead(ft: &mut FormatTree) -> Option<BString> {
    let dead = ft.with_pane(|pane| {
        let has_fd = pane
            .endpoint()
            .and_then(|endpoint| endpoint.descriptor())
            .is_some();
        !has_fd
            && pane
                .flags
                .contains(PaneFlags::STATUSREADY)
    })?;
    number_value(dead as u8)
}
pub(super) fn format_cb_pane_dead_signal(ft: &mut FormatTree) -> Option<BString> {
    let (flags, status) = ft.with_pane(|pane| (pane.flags, pane.status))?;
    if flags.contains(PaneFlags::STATUSREADY)
        // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
        && ((status & 0x7f) + 1) as i8
            as i32
            >> 1 as i32
            > 0 as i32
    {
        return Some(literal_value(&sig2name(status & 0x7f)));
    }
    return None;
}
pub(super) fn format_cb_pane_dead_status(ft: &mut FormatTree) -> Option<BString> {
    let (flags, status) = ft.with_pane(|pane| (pane.flags, pane.status))?;
    if flags.contains(PaneFlags::STATUSREADY) && status & 0x7f == 0 {
        return number_value((status & 0xff00) >> 8);
    }
    return None;
}
pub(super) fn format_cb_pane_dead_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(|pane| {
        if pane
            .flags
            .contains(PaneFlags::STATUSDRAWN)
        {
            pane.dead_time
        } else {
            None
        }
    })?
}
pub(super) fn format_cb_pane_last_output_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(|pane| pane.last_output_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_output_generation(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(|pane| pane.output_generation)?)
}
pub(super) fn format_cb_pane_last_prompt_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(|pane| pane.last_prompt_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_command_start_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(|pane| pane.cmd_start_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_command_end_time(ft: &mut FormatTree) -> Option<i64> {
    ft.with_pane(|pane| pane.cmd_end_time)
        .filter(|time| *time != 0)
}
pub(super) fn format_cb_pane_command_running(ft: &mut FormatTree) -> Option<BString> {
    pane_flag(ft, PaneFlags::CMDRUNNING)
}
pub(super) fn format_cb_pane_command_duration(tree: &mut FormatTree) -> Option<BString> {
    let (flags, start, end) = tree.with_pane(|pane| (pane.flags, pane.cmd_start_time, pane.cmd_end_time))?;
    if start == 0 {
        return None;
    }
    let end = if flags.contains(PaneFlags::CMDRUNNING) {
        crate::mux::session::SessionTime::now().tv_sec
    } else {
        end
    };
    number_value(end.max(start) - start)
}
pub(super) fn format_cb_pane_command_status(ft: &mut FormatTree) -> Option<BString> {
    let status = ft.with_pane(|pane| pane.cmd_status)?;
    if status != -1 {
        return number_value(status);
    }
    return None;
}
pub(super) fn format_cb_pane_format(tree: &mut FormatTree) -> Option<BString> {
    Some(bool_value(tree.target_kind() == FormatTargetKind::FORMAT_TYPE_PANE))
}
pub(super) fn format_cb_pane_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| number_value(pane.sy))?
}

pub(super) fn format_cb_pane_id(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        id_value(
            '%',
            pane.id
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
    let (parent, key) = tree.with_pane(|pane| (pane.window_key(), pane.key))?;
    let last = tree.with_model(parent, ModelRegistry::window_storage, |window| {
        window
            .last_panes
            .first()
            .copied()
    })?;
    number_value((key == last) as u8)
}
pub(super) fn format_cb_pane_left(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| number_value(pane.xoff))?
}

pub(super) fn format_cb_pane_marked(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_pane(Pane::model_key)?;
    Some(bool_value(
        server_check_marked(tree.core()) != 0 && marked_pane_state(tree.core()).pane_key() == Some(key),
    ))
}
pub(super) fn format_cb_pane_marked_set(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|_| ())?;
    Some(bool_value(server_check_marked(tree.core()) != 0))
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
        Some(pane.pid)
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
            pane.pipe_pid
                .expect("active pipe has a child"),
        )
    })??;
    number_value(i64::from(pid.as_raw()))
}

pub(super) fn format_cb_pane_right(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(|pane| pane.xoff + pane.sx as i32 - 1)?)
}
pub(super) fn format_cb_pane_search_string(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        Some(match &pane.searchstr {
            Some(search) => BString::from(search.as_slice()),
            None => BString::default(),
        })
    })?
}

pub(super) fn format_cb_pane_synchronized(tree: &mut FormatTree) -> Option<BString> {
    let owner = tree.with_pane(|pane| OptionOwner::Pane(pane.model_key()))?;
    let synchronized = option_number(tree.core(), owner, b"synchronize-panes");
    Some(literal_value(if synchronized != 0 { b"1" } else { b"0" }))
}

pub(super) fn format_cb_pane_top(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| number_value(pane.yoff))?
}

pub(super) fn format_cb_pane_tty(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| Some(literal_value(&pane.tty)))?
}

pub(super) fn format_cb_pane_unzoomed_height(tree: &mut FormatTree) -> Option<BString> {
    let (key, parent, saved_cell, current_cell) = tree
        .with_pane(|pane| (pane.model_key(), pane.window_key(), pane.saved_layout_cell(), pane.layout_cell()))?;
    let cell = saved_cell.or(current_cell)?;
    let (mut height, floating, root) = tree.with_model(parent, ModelRegistry::window_storage, |window| {
        (
            window
                .layout
                .geometry(cell)
                .sy,
            window
                .layout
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
            .layout
            .add_horizontal_border(root, cell, status.into())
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
                    .saved_grid
                    .is_none()
                    && window.sb == PANE_SCROLLBARS_ALWAYS
            } else {
                pane.reserves_scrollbar(window, registry)
            };
            Some((
                window
                    .layout
                    .geometry(cell)
                    .sx,
                reserve,
                pane.scrollbar_style
                    .scrollbar_width(),
                pane.scrollbar_style
                    .scrollbar_pad(),
            ))
        })?;
    if reserve {
        let reserved = scrollbar_width.max(1) + scrollbar_pad.max(0);
        width = (width as i32 - reserved).max(PANE_MINIMUM) as u32;
    }
    number_value(width)
}
pub(super) fn format_cb_pane_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| number_value(pane.sx))?
}

pub(super) fn format_cb_pane_x(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| number_value(pane.xoff))?
}

pub(super) fn format_cb_pane_y(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| number_value(pane.yoff))?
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
        pane.flags
            .contains(flag)
    })? as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::test_support::{
        SCRATCH_CHILD_ENV, mark_scratch_proceeded, open_scratch_log, prove_scratch_fatal, tree,
    };
    use crate::platform::alloc_failure_harness::arm_interposer;

    const ARGUMENT_LEN: usize = 7350;
    const ARGUMENT_FAIL_SIZE: usize = 3 + 1 + (ARGUMENT_LEN + 2) + 1;
    const CHILD_TEST: &str = "format::callbacks::pane::tests::start_command_list_allocation_child";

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
            let pty = nix::pty::openpty(None, None).unwrap();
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
            let process_group = nix::unistd::tcgetpgrp(&master).unwrap();
            let command_line = std::fs::read(format!("/proc/{process_group}/cmdline")).unwrap();
            assert!(command_line.starts_with(b"foreground-\xff-job\0"), "raw argv[0] was not installed");
            let core = crate::app::core::test_core();
            let mut pane = Pane::empty();
            pane.shell = Some(BString::from(b"/bin/sh"));
            pane.endpoint = Some(*crate::app::endpoint::test_support::pending_endpoint(pty.master, true, true));
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_pane(Box::new(pane))
                    .ok()
                    .unwrap()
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
                let core = crate::app::core::test_core();
                let mut pane = Pane::empty();
                pane.shell = Some(BString::from(b"/bin/sh"));
                pane.argv = vec![BString::from(b"/usr/bin/raw-\xff")];
                if with_descriptor {
                    let file = std::fs::File::open("/dev/null").unwrap();
                    pane.endpoint =
                        Some(*crate::app::endpoint::test_support::pending_endpoint(file.into(), true, true));
                }
                let key = core.with_registry_mut(|registry| {
                    registry
                        .try_insert_pane(Box::new(pane))
                        .ok()
                        .expect("register foreground fixture")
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
        let core = crate::app::core::test_core();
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

    #[test]
    fn a_refused_argument_growth_exits_like_fatal() {
        prove_scratch_fatal("format-scratch-start-command-list", CHILD_TEST, ARGUMENT_FAIL_SIZE);
    }

    #[test]
    fn start_command_list_allocation_child() {
        if std::env::var_os(SCRATCH_CHILD_ENV).is_none() {
            return;
        }
        open_scratch_log();
        let argument = vec![b'x'; ARGUMENT_LEN];
        let value = read_start_command_list(&[b"a", &argument], true);
        assert!(value.is_some(), "the child joined no value for two arguments");
        mark_scratch_proceeded();
    }

    fn start_command_list(arguments: &[&[u8]]) -> Option<Vec<u8>> {
        read_start_command_list(arguments, false).map(Into::into)
    }

    fn read_start_command_list(arguments: &[&[u8]], arm: bool) -> Option<BString> {
        let owned: Vec<BString> = arguments
            .iter()
            .map(|argument| BString::from(*argument))
            .collect();
        // Arm after argument ownership so only the join's growth can match.
        if arm {
            arm_interposer();
        }
        Some(join_start_command_arguments(&owned))
    }
}
