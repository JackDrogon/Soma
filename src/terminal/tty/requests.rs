use super::*;

/// Seconds before the terminal queries may be repeated unforced.
const TTY_REQUEST_LIMIT: i64 = 30;

/// OSC 10 and 11 queries for the terminal's foreground and background.
const COLOUR_QUERIES: &[u8] = b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\";

/// Asks a started terminal for the attributes and colours it has not yet
/// reported.
pub unsafe fn tty_send_requests(tty: *mut Tty) {
    let flags = (*tty).flags;
    if !flags.contains(TtyFlags::STARTED) {
        return;
    }
    let term = (*tty).term();
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        if !flags.contains(TtyFlags::HAVE_DA) {
            tty_put_bytes(tty, b"\x1B[c");
        }
        if !flags.contains(TtyFlags::HAVE_DA2) {
            tty_put_bytes(tty, b"\x1B[>c");
        }
        if !flags.contains(TtyFlags::HAVE_XDA) {
            tty_put_bytes(tty, b"\x1B[>q");
        }
        if !flags.contains(TtyFlags::HAVE_SYNC) {
            tty_put_bytes(tty, b"\x1B[?2026$p");
        }
        tty_put_bytes(tty, COLOUR_QUERIES);
        (*tty).flags |= TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND;
    } else {
        (*tty).flags |= TtyFlags::ALL_REQUESTS;
    }
    (*tty).last_requests = time(ptr::null_mut());
}

/// Asks for the terminal's colours again, unless `force` is 0 and they were
/// asked for in the last [`TTY_REQUEST_LIMIT`] seconds.
pub unsafe fn tty_repeat_requests(tty: *mut Tty, force: i32) {
    let client_name = (&*tty).client_name();
    let now = time(ptr::null_mut());
    // Truncates like C: a clock stepped back gives a large count.
    let seconds = (now - (*tty).last_requests) as u32;
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        return;
    }
    if force == 0 && seconds <= TTY_REQUEST_LIMIT as u32 {
        crate::log_debug!("{}: not repeating requests ({seconds} seconds)", LogBytes(&client_name));
        return;
    }
    crate::log_debug!(
        "{}: {}repeating requests ({seconds} seconds)",
        LogBytes(&client_name),
        if force != 0 { "(force) " } else { "" }
    );
    (*tty).last_requests = now;
    let terminal = &*tty;
    let term = terminal.term();
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        tty_put_bytes(tty, COLOUR_QUERIES);
        (*tty).flags |= TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND;
    }
    tty_start_start_timer(tty);
}

/// Asks the terminal for its clipboard (OSC 52), unless a query is waiting.
pub unsafe fn tty_clipboard_query(tty: *mut Tty) {
    if (*tty)
        .flags
        .contains(TtyFlags::STARTED)
        && !(*tty)
            .flags
            .contains(TtyFlags::OSC52_QUERY)
    {
        tty_putcode_ss(tty, TtyCode::TTYC_MS, c"".as_ptr(), c"?".as_ptr());
        (*tty).flags |= TtyFlags::OSC52_QUERY;
        tty_arm_deadline(tty, DeadlineKind::TtyClipboard, TTY_QUERY_TIMEOUT);
    }
}
