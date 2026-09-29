use super::*;

/// Opens the terminal output log in the current directory; a file that cannot
/// be opened leaves the log off.
pub fn tty_create_log(core: crate::app::core::CoreHandle) {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(format!("tmux-out-{}.log", std::process::id()))
        .ok();
    // SAFETY: the server role owns this handle and initializes the log before
    // terminal output is dispatched.
    unsafe {
        core.state()
            .set_tty_log(file)
    };
}

/// Loads the client's terminal description and starts the terminal; -1 with
/// `cause` set when the description cannot be made.
pub unsafe fn tty_open(tty: *mut Tty, cause: *mut *mut ::core::ffi::c_char) -> i32 {
    let client = (&*tty).client_access();
    let (term_name, term_caps) = client.read(|client| {
        (
            client
                .term_name
                .clone()
                .expect("identified client has no terminal name"),
            client
                .term_caps
                .clone(),
        )
    });
    match client.with_core(|core| tty_term_create(core, tty, &term_name, &term_caps)) {
        Ok(term) => (*tty).term = Some(term),
        Err(message) => {
            (*tty).term = None;
            *cause = xstrdup(message.as_ptr());
            tty_close(tty);
            return -1;
        }
    }
    (*tty).flags |= TtyFlags::OPENED;
    (*tty).flags &= !(TtyFlags::NO_CURSOR | TtyFlags::FREEZE | TtyFlags::BLOCK | TtyFlags::KEY_TIMER);
    tty_start_tty(tty);
    tty_keys_build(tty);
    0
}

pub(super) unsafe fn tty_start_timer_expired(tty: *mut Tty) {
    let client_name = (&*tty).client_name();
    crate::log_debug!("{}: start timer fired", LogBytes(&client_name));
    if !(*tty)
        .flags
        .intersects(TtyFlags::HAVE_DA | TtyFlags::HAVE_DA2 | TtyFlags::HAVE_XDA)
    {
        tty_update_features(tty);
    }
    (*tty).flags |= TtyFlags::ALL_REQUESTS;
    (*tty).flags &= !(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
}

pub(super) unsafe fn tty_start_start_timer(tty: *mut Tty) {
    let client_name = (&*tty).client_name();
    crate::log_debug!("{}: start timer started", LogBytes(&client_name));
    tty_arm_deadline(tty, DeadlineKind::TtyStart, TTY_QUERY_TIMEOUT);
}

pub unsafe fn tty_start_tty(tty: *mut Tty) {
    let terminal = &mut *tty;
    terminal
        .native
        .requested_start = true;
}

pub(super) unsafe fn tty_start_tty_core(tty: *mut Tty) {
    let client = (&*tty).client_access();
    let (client_fd, client_name) = client.read(|client| {
        (
            client.fd,
            client
                .name()
                .to_vec(),
        )
    });
    let Some(mut tio) = (*tty)
        .tio
        .clone()
    else {
        return;
    };
    tio.input_flags
        .remove(
            InputFlags::IXON
                | InputFlags::IXOFF
                | InputFlags::ICRNL
                | InputFlags::INLCR
                | InputFlags::IGNCR
                | InputFlags::IMAXBEL
                | InputFlags::ISTRIP,
        );
    tio.input_flags
        .insert(InputFlags::IGNBRK);
    tio.output_flags
        .remove(OutputFlags::OPOST | OutputFlags::ONLCR | OutputFlags::OCRNL | OutputFlags::ONLRET);
    tio.local_flags
        .remove(
            LocalFlags::IEXTEN
                | LocalFlags::ICANON
                | LocalFlags::ECHO
                | LocalFlags::ECHOE
                | LocalFlags::ECHONL
                | LocalFlags::ECHOCTL
                | LocalFlags::ECHOPRT
                | LocalFlags::ECHOKE
                | LocalFlags::ISIG,
        );
    tio.control_chars[SpecialCharacterIndices::VMIN as usize] = 1;
    tio.control_chars[SpecialCharacterIndices::VTIME as usize] = 0;
    let fd = BorrowedFd::borrow_raw(client_fd);
    if nix_tcsetattr(fd, SetArg::TCSANOW, &tio).is_ok() {
        let _ = nix_tcflush(fd, FlushArg::TCOFLUSH);
    }
    let term = (*tty).term();
    if (&*tty).global_option_number(b"clear-on-attach") != 0 {
        tty_putcode(tty, TtyCode::TTYC_SMCUP);
        tty_putcode(tty, TtyCode::TTYC_CLEAR);
    } else if let Some(last_row) = (*tty).last_row() {
        let scrolled_rows = (*tty)
            .height
            .wrapping_add(1);
        tty_putcode_ii(tty, TtyCode::TTYC_CSR, 0, last_row as i32);
        tty_putcode_ii(tty, TtyCode::TTYC_CUP, 0, last_row as i32);
        if term.has(TtyCode::TTYC_INDN) {
            tty_putcode_i(tty, TtyCode::TTYC_INDN, scrolled_rows as i32);
        } else if term.has(TtyCode::TTYC_IND) {
            for _ in 0..scrolled_rows {
                tty_putcode(tty, TtyCode::TTYC_IND);
            }
        } else {
            tty_putcode(tty, TtyCode::TTYC_CLEAR);
        }
    } else {
        tty_putcode(tty, TtyCode::TTYC_CLEAR);
    }
    tty_putcode(tty, TtyCode::TTYC_SMKX);
    if tty_acs_needed(tty) {
        crate::log_debug!("{}: using capabilities for ACS", LogBytes(&client_name));
        tty_putcode(tty, TtyCode::TTYC_ENACS);
    } else {
        crate::log_debug!("{}: using UTF-8 for ACS", LogBytes(&client_name));
    }
    tty_putcode(tty, TtyCode::TTYC_CNORM);
    if term.has(TtyCode::TTYC_KMOUS) {
        tty_put_bytes(tty, b"\x1B[?1000l\x1B[?1002l\x1B[?1003l");
        tty_put_bytes(tty, b"\x1B[?1006l\x1B[?1005l");
    }
    if term.has(TtyCode::TTYC_ENBP) {
        tty_putcode(tty, TtyCode::TTYC_ENBP);
    }
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        tty_put_bytes(tty, b"\x1B[?2031h\x1B[?996n");
    }
    tty_start_start_timer(tty);
    (*tty).flags |= TtyFlags::STARTED;
    tty_invalidate(tty);
    if (*tty).cursor_colour != Colour::Unset {
        tty_force_cursor_colour(tty, Colour::Unset);
    }
    (*tty).mouse_drag_flag = 0;
    (*tty).mouse_drag_update = None;
    (*tty).mouse_drag_release = None;
}

unsafe fn tty_restore_plan(tty: *mut Tty) -> Option<RestorePlan> {
    let saved_termios = (*tty)
        .tio
        .clone()?;
    let terminal = &*tty;
    let Some(term) = terminal
        .term
        .as_deref()
    else {
        return Some(RestorePlan {
            saved_termios,
            csr_format: None,
            controls: Vec::new(),
        });
    };
    let csr_format = match term.capability(TtyCode::TTYC_CSR) {
        TermCapValue::String(csr) => Some(
            csr.to_bytes()
                .to_vec(),
        ),
        _ => None,
    };
    let mut controls = Vec::new();
    if tty_acs_needed(tty) {
        push_control(&mut controls, term.string(TtyCode::TTYC_RMACS));
    }
    push_control(&mut controls, term.string(TtyCode::TTYC_SGR0));
    push_control(&mut controls, term.string(TtyCode::TTYC_RMKX));
    if (&*tty).global_option_number(b"clear-on-attach") != 0 {
        push_control(&mut controls, term.string(TtyCode::TTYC_CLEAR));
    }
    if (*tty).cursor_style != CursorStyle::Default {
        if term.has(TtyCode::TTYC_SE) {
            push_control(&mut controls, term.string(TtyCode::TTYC_SE));
        } else if term.has(TtyCode::TTYC_SS) {
            controls.push(tty_term_string_i(term, TtyCode::TTYC_SS, 0));
        }
    }
    if (*tty).cursor_colour != Colour::Unset {
        push_control(&mut controls, term.string(TtyCode::TTYC_CR));
    }
    push_control(&mut controls, term.string(TtyCode::TTYC_CNORM));
    if term.has(TtyCode::TTYC_KMOUS) {
        controls.push(b"\x1b[?1000l\x1b[?1002l\x1b[?1003l".to_vec());
        controls.push(b"\x1b[?1006l\x1b[?1005l".to_vec());
    }
    if term.has(TtyCode::TTYC_DSBP) {
        push_control(&mut controls, term.string(TtyCode::TTYC_DSBP));
    }
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        controls.push(b"\x1b[?7727l".to_vec());
    }
    push_control(&mut controls, term.string(TtyCode::TTYC_DSFCS));
    push_control(&mut controls, term.string(TtyCode::TTYC_DSEKS));
    if term
        .flags
        .contains(TermFlags::DECSLRM)
    {
        push_control(&mut controls, term.string(TtyCode::TTYC_DSMG));
    }
    if (&*tty).global_option_number(b"clear-on-attach") != 0 {
        push_control(&mut controls, term.string(TtyCode::TTYC_RMCUP));
    } else {
        push_control(&mut controls, term.string(TtyCode::TTYC_CLEAR));
    }
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        controls.push(b"\x1b[?2031l".to_vec());
    }
    Some(RestorePlan {
        saved_termios,
        csr_format,
        controls,
    })
}

fn push_control(controls: &mut Vec<Vec<u8>>, value: &CStr) {
    controls.push(
        value
            .to_bytes()
            .to_vec(),
    );
}

unsafe fn tty_request_close(tty: *mut Tty, notify_peer: bool) {
    let terminal = &*tty;
    if terminal
        .native
        .lifecycle
        == TtyNativeLifecycle::Closed
    {
        return;
    }
    if (*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        tty_stop_tty(tty);
    } else if terminal
        .native
        .restore_plan
        .is_none()
    {
        let restore_plan = tty_restore_plan(tty);
        let terminal = &mut *tty;
        terminal
            .native
            .restore_plan = restore_plan;
    }
    let terminal = &mut *tty;
    terminal
        .native
        .requested_stop = Some(QuiesceIntent::Close);
    terminal
        .native
        .notify_closed |= notify_peer;
}

pub(super) unsafe fn tty_finish_close(tty: *mut Tty) {
    tty_remove_deadline_owner(tty);
    if (*tty)
        .flags
        .contains(TtyFlags::OPENED)
    {
        drop(
            (*tty)
                .term
                .take(),
        );
        *(*tty).key_trie = KeyTrie::default();
        (*tty).flags &= !TtyFlags::OPENED;
    }
    (*tty)
        .r
        .ranges = Vec::new();
    let terminal = &mut *tty;
    terminal
        .input
        .clear();
    terminal
        .native
        .output_backlog
        .clear();
    terminal
        .native
        .output_backlog_bytes = 0;
}

pub unsafe fn tty_stop_tty(tty: *mut Tty) {
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        tty_remove_deadline_owner(tty);
        return;
    }
    (*tty).flags &= !TtyFlags::STARTED;
    (*tty).flags &= !TtyFlags::BLOCK;
    for kind in
        [DeadlineKind::TtyKey, DeadlineKind::TtyStart, DeadlineKind::TtyClipboard, DeadlineKind::TtyBlock]
    {
        tty_cancel_deadline(tty, kind);
    }
    tty_remove_deadline_owner(tty);
    let restore_plan = tty_restore_plan(tty);
    let terminal = &mut *tty;
    terminal
        .native
        .restore_plan = restore_plan;
    terminal
        .native
        .requested_stop = Some(QuiesceIntent::Suspend);
}

pub unsafe fn tty_close(tty: *mut Tty) {
    tty_request_close(tty, true);
}

pub unsafe fn tty_free(tty: *mut Tty) {
    tty_remove_deadline_owner(tty);
    tty_request_close(tty, false);
}

pub unsafe fn tty_update_features(tty: *mut Tty) {
    let client = (&*tty).client_access();
    let features = client.read(|client| {
        client
            .term_features
            .difference(client.term_nofeatures)
    });
    let (changed, enable_utf8) = tty_apply_features((&mut *tty).term_mut(), features);
    if enable_utf8 {
        client.update(|client| {
            client
                .flags
                .insert(ClientFlags::UTF8)
        });
    }
    if changed {
        client.with_core(|core| tty_term_apply_overrides(core, (&mut *tty).term_mut()));
    }
    let terminal = &*tty;
    let term = terminal.term();
    let has_margins = term
        .flags
        .contains(TermFlags::DECSLRM);
    let enable_extended_keys = terminal.global_option_number(b"extended-keys") != 0;
    let enable_focus_events = terminal.global_option_number(b"focus-events") != 0;
    let is_vt100_like = term
        .flags
        .contains(TermFlags::VT100_LIKE);
    if has_margins {
        tty_putcode(tty, TtyCode::TTYC_ENMG);
    }
    if enable_extended_keys {
        tty_putcode(tty, TtyCode::TTYC_ENEKS);
    }
    if enable_focus_events {
        tty_putcode(tty, TtyCode::TTYC_ENFCS);
    }
    if is_vt100_like {
        tty_put_bytes(tty, b"\x1B[?7727h");
    }
    client.update(|client| {
        client
            .flags
            .insert(ClientFlags::ALL_REDRAW)
    });
    tty_invalidate(tty);
}
