//! Pure terminal restoration and query primitives from tmux `tty.c`.

use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::process;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use soma_emulator::screen::default_cursor::CursorStyle;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::colour::colour::Colour;
use soma_terminfo::tparm::Variables;

use crate::client_tty::tty::Tty;
use crate::driver::tty_restore::RestorePlan;
use crate::term::{TermCapValue, TermFlags, TtyCode};
use crate::tty_state::TtyState;

/// Seconds before the terminal queries may be repeated unforced.
pub(super) const TTY_REQUEST_LIMIT: u32 = 30;

/// How long the terminal start and clipboard queries wait for their replies.
pub const TTY_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

/// OSC 10 and 11 queries for the terminal's foreground and background.
pub(super) const COLOUR_QUERIES: &[u8] = b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\";

/// Samples wall-clock seconds for `tty_send_requests()` and `tty_repeat_requests()`.
/// Floors fractional seconds on either side of the Unix epoch, matching `time(2)`.
pub fn request_time() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs() as i64,
        Err(error) => {
            let elapsed = error.duration();
            -(elapsed.as_secs() as i64) - i64::from(elapsed.subsec_nanos() != 0)
        }
    }
}

/// Opens the terminal output log in the current directory; a file that cannot
/// be opened leaves the log off.
/// Port of `tty_create_log()`; replaces the role's previous log with a truncated, process-named file.
pub fn tty_create_log(state: &TtyState) {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(format!("tmux-out-{}.log", process::id()))
        .ok();
    state.set_tty_log(file);
}

/// Captures the saved termios and ordered restore controls before transport quiescence.
/// Ports the restore sequence of `tty_stop_tty()`; the driver expands the full-height CSR
/// after reading the actual terminal size. Returns `None` without saved settings; without
/// capabilities the plan restores settings only. No terminal output is performed here.
pub(super) fn tty_restore_plan(
    variables: &Variables,
    terminal: &Tty,
    clear_on_attach: bool,
    client_flags: ClientFlags,
) -> Option<RestorePlan> {
    let saved_termios = terminal
        .saved_termios()
        .cloned()?;
    let Some(term) = terminal.optional_term() else {
        return Some(RestorePlan::new(saved_termios, None, Vec::new()));
    };
    let csr_format = match term.capability(TtyCode::TTYC_CSR) {
        TermCapValue::String(csr) => Some(csr.to_vec()),
        _ => None,
    };
    let mut controls = Vec::new();
    if term.needs_acs(client_flags) {
        push_control(&mut controls, term.string(TtyCode::TTYC_RMACS));
    }
    push_control(&mut controls, term.string(TtyCode::TTYC_SGR0));
    push_control(&mut controls, term.string(TtyCode::TTYC_RMKX));
    if clear_on_attach {
        push_control(&mut controls, term.string(TtyCode::TTYC_CLEAR));
    }
    if terminal
        .cursor()
        .style()
        != CursorStyle::Default
    {
        if term.has(TtyCode::TTYC_SE) {
            push_control(&mut controls, term.string(TtyCode::TTYC_SE));
        } else if term.has(TtyCode::TTYC_SS) {
            controls.push(term.string_i(variables, TtyCode::TTYC_SS, 0));
        }
    }
    if terminal
        .cursor()
        .colour()
        != Colour::Unset
    {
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
    let flags = term.flags();
    push_control(&mut controls, term.string(TtyCode::TTYC_DSESC));
    push_control(&mut controls, term.string(TtyCode::TTYC_DSFCS));
    push_control(&mut controls, term.string(TtyCode::TTYC_DSEKS));
    if flags.contains(TermFlags::DECSLRM) {
        push_control(&mut controls, term.string(TtyCode::TTYC_DSMG));
    }
    if clear_on_attach {
        push_control(&mut controls, term.string(TtyCode::TTYC_RMCUP));
    } else {
        push_control(&mut controls, term.string(TtyCode::TTYC_CLEAR));
    }
    if flags.contains(TermFlags::VT100_LIKE) {
        controls.push(b"\x1b[?2031l".to_vec());
    }
    Some(RestorePlan::new(saved_termios, csr_format, controls))
}

/// Owns one capability's bytes in the restore plan, preserving empty controls and sequence order.
fn push_control(controls: &mut Vec<Vec<u8>>, value: &[u8]) {
    controls.push(value.to_vec());
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;

    use soma_config::options::option_def::OptionDef;
    use soma_runtime::io_resources::lifecycle::QuiesceIntent;

    use super::*;
    use crate::client_tty::tty::TtyFlags;
    use crate::test_fixtures::TtyFixture;

    mod restoration {
        use soma_platform::pty;

        use super::*;

        /// An identified terminal with distinguishable restore capabilities and saved PTY settings.
        fn terminal(clear_on_attach: bool) -> TtyFixture {
            let fixture = TtyFixture::new();
            let (_master, slave) = pty::open_pty(None, None)
                .expect("restore PTY")
                .into_parts();
            fixture
                .tty_mut()
                .initialize_from_fd(slave.as_fd())
                .expect("saved PTY settings");
            let globals = fixture.globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            let definition = OptionDef::find(b"clear-on-attach").expect("clear-on-attach option");
            options.set_default(definition, None);
            options.set_number(b"clear-on-attach", i64::from(clear_on_attach));
            drop(options);
            let capabilities =
                [b"clear=clear".as_slice(), b"cup=cursor", b"XT=1", b"Cmg=margins", b"Clmg=margins"]
                    .map(bstr::BString::from);
            let mut term = fixture
                .create_term(b"test", &capabilities)
                .expect("restore terminal capabilities");
            term.apply(b"rmacs=acs:sgr0=attrs:rmkx=keys:clear=clear:cnorm=cursor:rmcup=screen:csr=%p1%d;%p2%d:kmous=mouse:Dsbp=paste:Dsesc=\x1b[?7727l:Dsfcs=focus:Dseks=extended:Dsmg=margins", true);
            term.apply_overrides(
                fixture
                    .state()
                    .tparm_variables(),
                &[],
            );
            fixture
                .tty_mut()
                .install_term(term);
            fixture
        }

        /// Given a started terminal, when stopped and then freed, then suspend becomes close without losing restore order.
        #[test]
        fn close_keeps_the_stop_restore_plan_and_order() {
            // Given
            let fixture = terminal(true);
            fixture
                .tty_mut()
                .insert_flags(TtyFlags::STARTED | TtyFlags::BLOCK);
            // When
            fixture.with_tty(|tty| {
                tty.stop(
                    fixture.deadlines(),
                    fixture
                        .state()
                        .tparm_variables(),
                    true,
                    ClientFlags::empty(),
                )
            });
            // Then
            assert!(
                !fixture
                    .tty()
                    .flags()
                    .intersects(TtyFlags::STARTED | TtyFlags::BLOCK),
                "stop flags"
            );
            assert_eq!(
                fixture
                    .tty()
                    .native()
                    .stop_intent(),
                Some(QuiesceIntent::Suspend),
                "stop intent"
            );
            let tty_state = fixture.state();
            let plan = tty_restore_plan(tty_state.tparm_variables(), &fixture.tty(), true, ClientFlags::empty())
                .expect("restore plan");
            assert_eq!(plan.csr_format(), Some(b"%p1%d;%p2%d".as_slice()), "restore region");
            assert_eq!(
                plan.controls(),
                [
                    b"acs".as_slice(),
                    b"attrs",
                    b"keys",
                    b"clear",
                    b"cursor",
                    b"\x1b[?1000l\x1b[?1002l\x1b[?1003l",
                    b"\x1b[?1006l\x1b[?1005l",
                    b"paste",
                    b"\x1b[?7727l",
                    b"focus",
                    b"extended",
                    b"margins",
                    b"screen",
                    b"\x1b[?2031l"
                ],
                "restore controls"
            );
            // When
            fixture.with_tty(|tty| {
                tty.retire_deadlines(fixture.deadlines());
                tty.request_close(
                    fixture.deadlines(),
                    fixture
                        .state()
                        .tparm_variables(),
                    true,
                    ClientFlags::empty(),
                    false,
                );
            });
            // Then
            assert_eq!(
                fixture
                    .tty()
                    .native()
                    .stop_intent(),
                Some(QuiesceIntent::Close),
                "close intent"
            );
            assert!(
                fixture
                    .tty()
                    .native()
                    .has_restore_plan(),
                "close lost saved restore plan"
            );
        }

        /// Given clear-on-attach disabled, when planning restoration, then the alternate screen is not left.
        #[test]
        fn non_clearing_attach_finishes_with_clear_instead_of_rmcup() {
            // Given
            let fixture = terminal(false);
            // When
            let tty_state = fixture.state();
            let plan =
                tty_restore_plan(tty_state.tparm_variables(), &fixture.tty(), false, ClientFlags::empty())
                    .expect("restore plan");
            // Then
            let controls = plan.controls();
            assert_eq!(
                &controls[controls.len() - 2..],
                [b"clear".to_vec(), b"\x1b[?2031l".to_vec()],
                "restore tail"
            );
            assert!(
                !controls
                    .iter()
                    .any(|control| control == b"screen"),
                "unexpected rmcup"
            );
        }

        #[test]
        fn vt100_restoration_without_application_escape_does_not_disable_it() {
            let fixture = terminal(true);
            fixture
                .tty_mut()
                .term_mut()
                .apply(b"Dsesc@", true);
            let tty_state = fixture.state();
            let plan = tty_restore_plan(tty_state.tparm_variables(), &fixture.tty(), true, ClientFlags::empty())
                .expect("restore plan");
            assert!(
                !plan
                    .controls()
                    .iter()
                    .any(|control| control == b"\x1b[?7727l")
            );
        }
    }
}
