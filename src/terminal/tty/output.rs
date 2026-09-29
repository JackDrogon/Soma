use super::*;

/// The block timer: once little enough output was discarded during the
/// interval, the terminal is redrawn; otherwise the block goes on.
pub(super) unsafe fn tty_block_timer_expired(tty: *mut Tty) {
    let client = (&*tty).client_access();
    let client_name = (&*tty).client_name();
    crate::log_debug!("{}: {} discarded", LogBytes(&client_name), (*tty).discarded);
    let discarded = (*tty).discarded;
    client.update(|client| {
        client
            .flags
            .insert(crate::app::server_client::ClientFlags::ALL_REDRAW);
        client.discarded += discarded;
    });
    // Wraps like C: the terminal reports its own size (CSI 8 t), which may be
    // anything.
    let limit = (*tty)
        .width
        .wrapping_mul((*tty).height)
        / 8
        + 1;
    if (*tty).discarded < limit as usize {
        (*tty).flags &= !TtyFlags::BLOCK;
        tty_invalidate(tty);
        return;
    }
    (*tty).discarded = 0;
    tty_arm_deadline(tty, DeadlineKind::TtyBlock, TTY_BLOCK_INTERVAL);
}

/// Starts discarding output (1) when more is pending than the terminal can
/// show eight times over; returns 0 while output may still be queued.
pub(crate) unsafe fn tty_block_maybe(tty: *mut Tty) -> i32 {
    let client = (&*tty).client_access();
    let size = tty_output_len(tty);
    if size == 0 {
        (*tty).flags &= !TtyFlags::NO_BLOCK;
    } else if (*tty)
        .flags
        .contains(TtyFlags::NO_BLOCK)
    {
        return 0;
    }
    // Wraps like C: the terminal reports its own size, so the product may
    // pass u32.
    let limit = (*tty)
        .width
        .wrapping_mul((*tty).height)
        .wrapping_mul(8)
        .wrapping_add(1);
    if size < limit as usize {
        return 0;
    }
    if (*tty)
        .flags
        .contains(TtyFlags::BLOCK)
    {
        return 1;
    }
    (*tty).flags |= TtyFlags::BLOCK;
    let client_name = (&*tty).client_name();
    crate::log_debug!("{}: can't keep up, {size} discarded", LogBytes(&client_name));
    let terminal = &mut *tty;
    let native = &mut *terminal.native;
    let submitted = native
        .progress
        .as_ref()
        .map_or(0, |progress| {
            progress
                .discard_submitted()
                .bytes
        });
    let owner = native.output_backlog_bytes;
    native
        .output_backlog
        .clear();
    native.output_backlog_bytes = 0;
    client.update(|client| client.discarded += submitted + owner);
    (*tty).discarded = 0;
    tty_arm_deadline(tty, DeadlineKind::TtyBlock, TTY_BLOCK_INTERVAL);
    1
}

pub(crate) unsafe fn tty_output_len(tty: *const Tty) -> usize {
    let terminal = &*tty;
    let native = &*terminal.native;
    native.output_backlog_bytes
        + native
            .progress
            .as_ref()
            .map_or(0, |progress| progress.outstanding())
}

pub(crate) unsafe fn tty_submit_output(tty: *mut Tty) {
    let terminal = &mut *tty;
    let native = &mut *terminal.native;
    let (Some(output), Some(progress)) = (
        native
            .output
            .as_ref(),
        native
            .progress
            .as_ref(),
    ) else {
        return;
    };
    loop {
        let Ok(permit) = output.try_reserve() else {
            break;
        };
        let Some(bytes) = native
            .output_backlog
            .pop_front()
        else {
            break;
        };
        let length = bytes.len();
        let Some(sequence) = progress.submit(length) else {
            native
                .output_backlog
                .push_front(bytes);
            break;
        };
        native.output_backlog_bytes -= length;
        permit.send(TtyOutputChunk {
            sequence,
            bytes,
        });
    }
}

/// Sets the terminal's title, if it can have one.
pub unsafe fn tty_set_title(tty: *mut Tty, title: *const ::core::ffi::c_char) {
    tty_put_status_string(tty, TtyCode::TTYC_TSL, title);
}

/// Sets the terminal's working directory, if it can have one.
pub unsafe fn tty_set_path(tty: *mut Tty, path: *const ::core::ffi::c_char) {
    tty_put_status_string(tty, TtyCode::TTYC_SWD, path);
}

unsafe fn tty_put_status_string(tty: *mut Tty, start: TtyCode, value: *const ::core::ffi::c_char) {
    let term = (&*tty).term();
    if !term.has(start) || !term.has(TtyCode::TTYC_FSL) {
        return;
    }
    tty_putcode(tty, start);
    tty_puts(tty, value);
    tty_putcode(tty, TtyCode::TTYC_FSL);
}

/// Writes `count` spaces, at most [`SPACES`]' length at a time.
pub unsafe fn tty_repeat_space(tty: *mut Tty, count: u32) {
    const SPACES: [u8; 500] = [b' '; 500];
    let mut remaining = count as usize;
    while remaining > SPACES.len() {
        tty_putn(
            tty,
            SPACES
                .as_ptr()
                .cast(),
            SPACES.len(),
            SPACES.len() as u32,
        );
        remaining -= SPACES.len();
    }
    if remaining != 0 {
        tty_putn(
            tty,
            SPACES
                .as_ptr()
                .cast(),
            remaining,
            remaining as u32,
        );
    }
}

/// Shows the progress bar on terminals that have one (`Spb`).
pub unsafe fn tty_set_progress_bar(tty: *mut Tty, pb: *mut ProgressBar) {
    let term = (*tty).term();
    if term.has(TtyCode::TTYC_SPB) {
        tty_putcode_ii(
            tty,
            TtyCode::TTYC_SPB,
            (*pb)
                .state
                .0 as i32,
            (*pb).progress,
        );
    }
}

// The `tty_putcode*` family sends one expanded capability. A negative number
// or a missing string argument sends nothing, as in tmux.

pub unsafe fn tty_putcode(tty: *mut Tty, code: TtyCode) {
    let value = (&*tty)
        .term()
        .string(code);
    tty_put_bytes(tty, value.to_bytes());
}

pub unsafe fn tty_putcode_i(tty: *mut Tty, code: TtyCode, a: i32) {
    if a < 0 {
        return;
    }
    tty_put_bytes(tty, &tty_term_string_i((*tty).term(), code, a));
}

pub unsafe fn tty_putcode_ii(tty: *mut Tty, code: TtyCode, a: i32, b: i32) {
    if a < 0 || b < 0 {
        return;
    }
    tty_put_bytes(tty, &tty_term_string_ii((*tty).term(), code, a, b));
}

pub unsafe fn tty_putcode_iii(tty: *mut Tty, code: TtyCode, a: i32, b: i32, c: i32) {
    if a < 0 || b < 0 || c < 0 {
        return;
    }
    tty_put_bytes(tty, &tty_term_string_iii((*tty).term(), code, a, b, c));
}

pub unsafe fn tty_putcode_s(tty: *mut Tty, code: TtyCode, a: *const ::core::ffi::c_char) {
    if !a.is_null() {
        let expanded = tty_term_string_s((*tty).term(), code, CStr::from_ptr(a).to_bytes());
        tty_put_bytes(tty, &expanded);
    }
}

pub unsafe fn tty_putcode_ss(
    tty: *mut Tty,
    code: TtyCode,
    a: *const ::core::ffi::c_char,
    b: *const ::core::ffi::c_char,
) {
    if !a.is_null() && !b.is_null() {
        let expanded =
            tty_term_string_ss((*tty).term(), code, CStr::from_ptr(a).to_bytes(), CStr::from_ptr(b).to_bytes());
        tty_put_bytes(tty, &expanded);
    }
}

/// Queues `bytes` for the terminal, or counts them as discarded while output
/// is blocked, and copies them to the output log.
pub(super) unsafe fn tty_add(tty: *mut Tty, bytes: &[u8]) {
    let client = (&*tty).client_access();
    if (*tty)
        .flags
        .contains(TtyFlags::BLOCK)
    {
        (*tty).discarded += bytes.len();
        return;
    }
    let native = &mut *(*tty).native;
    if let Some(last) = native
        .output_backlog
        .back_mut()
        && last
            .try_reserve(bytes.len())
            .is_ok()
    {
        last.extend_from_slice(bytes);
    } else {
        let mut chunk = Vec::new();
        if chunk
            .try_reserve_exact(bytes.len())
            .is_err()
        {
            crate::fatalx!("out of memory");
        }
        chunk.extend_from_slice(bytes);
        native
            .output_backlog
            .push_back(chunk);
    }
    native.output_backlog_bytes += bytes.len();
    // C logged with `%.*s`, which stops at a NUL.
    crate::log_debug!(
        "{}: {}",
        LogBytes(&(&*tty).client_name()),
        LogBytes(
            bytes
                .split(|&byte| byte == 0)
                .next()
                .unwrap_or_default()
        )
    );
    client.update(|client| client.written += bytes.len());
    (&*tty)
        .core()
        .state()
        .with_tty_log(|log| {
            if let Some(log) = log {
                // A short or failed write is ignored, as C ignored it.
                let _ = log.write(bytes);
            }
        });
}

/// Queues a C string for the terminal.
pub unsafe fn tty_puts(tty: *mut Tty, s: *const ::core::ffi::c_char) {
    tty_put_bytes(tty, CStr::from_ptr(s).to_bytes());
}

/// Queues `bytes` for the terminal; nothing at all for none.
pub(super) unsafe fn tty_put_bytes(tty: *mut Tty, bytes: &[u8]) {
    if !bytes.is_empty() {
        tty_add(tty, bytes);
    }
}

/// Whether `byte` is printable and so moves the cursor.
pub(super) fn is_printable(byte: u8) -> bool {
    byte >= 0x20 && byte != 0x7f
}

/// Writes one byte, drawn from the alternate character set when the current
/// cell asks for it, and moves the known cursor past a printable one.
pub unsafe fn tty_putc(tty: *mut Tty, ch: u8) {
    let terminal = &*tty;
    let term = terminal.term();
    if term
        .flags
        .contains(TermFlags::NO_AM)
        && is_printable(ch)
        && (*tty)
            .cursor_y
            .is_some()
        && (*tty).cursor_y == (*tty).last_row()
        && (*tty)
            .cursor_x
            // A CSI size reply may put the cursor at u32::MAX.
            .is_some_and(|x| x.wrapping_add(1) >= (*tty).width)
    {
        return;
    }
    let acs = if (*tty)
        .cell
        .attributes
        .contains(CellAttributes::CHARSET)
    {
        tty_acs_get(tty, ch)
    } else {
        None
    };
    match acs {
        Some(drawn) => tty_add(tty, drawn),
        None => tty_add(tty, &[ch]),
    }
    if !is_printable(ch) {
        return;
    }
    if (*tty)
        .cursor_x
        .is_none_or(|x| x >= (*tty).width)
    {
        // The terminal wrapped before this character: it is now in column 0.
        (*tty).cursor_x = Some(1);
        if (*tty).cursor_y != Some((*tty).scroll_lower) {
            (*tty).cursor_y = Some(
                (*tty)
                    .cursor_y
                    // The outer terminal may report u32::MAX rows.
                    .map_or(0, |row| row.wrapping_add(1)),
            );
        }
        let terminal = &*tty;
        let term = terminal.term();
        if term
            .flags
            .contains(TermFlags::NO_AM)
        {
            tty_putcode_ii(
                tty,
                TtyCode::TTYC_CUP,
                (*tty)
                    .cursor_y
                    .unwrap_or(0) as i32,
                1,
            );
        }
    } else {
        (*tty).cursor_x = (*tty)
            .cursor_x
            .map(|x| x + 1);
    }
}

/// Writes `len` bytes that take `width` columns and moves the known cursor.
/// Without automatic margins nothing is written past the last column.
pub unsafe fn tty_putn(tty: *mut Tty, buf: *const ::core::ffi::c_void, mut len: usize, width: u32) {
    let terminal = &*tty;
    let term = terminal.term();
    if term
        .flags
        .contains(TermFlags::NO_AM)
        && (*tty)
            .cursor_y
            .is_some()
        && (*tty).cursor_y == (*tty).last_row()
        && (*tty)
            .cursor_x
            .is_some_and(|x| (x as u64) + len as u64 >= u64::from((*tty).width))
    {
        len = (*tty)
            .width
            .saturating_sub(
                (*tty)
                    .cursor_x
                    .unwrap_or(0),
            )
            .saturating_sub(1) as usize;
    }
    tty_add(tty, ::core::slice::from_raw_parts(buf.cast::<u8>(), len));
    let end = match (*tty).cursor_x {
        Some(x) => {
            // Wraps like C: terminal-reported dimensions are not bounded by pane sizes.
            x.wrapping_add(width)
        }
        None => {
            let Some(end) = width.checked_sub(1) else {
                return;
            };
            end
        }
    };
    if end > (*tty).width {
        let next_x = end - (*tty).width;
        if next_x > (*tty).width {
            (*tty).cursor_x = None;
            (*tty).cursor_y = None;
        } else {
            (*tty).cursor_x = Some(next_x);
            (*tty).cursor_y = Some(
                // The outer terminal may report u32::MAX rows.
                (*tty)
                    .cursor_y
                    .map_or(0, |row| row.wrapping_add(1)),
            );
        }
    } else {
        (*tty).cursor_x = Some(end);
    }
}
