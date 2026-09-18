const PROC: &str = include_str!("../src/process/proc.rs");
const INPUT: &str = include_str!("../src/terminal/input.rs");
const WINDOW: &str = include_str!("../src/mux/window.rs");
const SESSION: &str = include_str!("../src/mux/session.rs");
const STATUS: &str = include_str!("../src/ui/status.rs");
const TTY: &str = include_str!("../src/terminal/tty.rs");
const MONITOR: &str = include_str!("../src/events/monitor.rs");
const WINDOW_COPY: &str = include_str!("../src/ui/window_copy.rs");
const WINDOW_CLOCK: &str = include_str!("../src/ui/window_clock.rs");
const WINDOW_PANES: &str = include_str!("../src/ui/window_panes.rs");
const CMD_RUN_SHELL: &str = include_str!("../src/command/cmd_run_shell.rs");
const SERVER_CLIENT: &str = include_str!("../src/app/server_client.rs");
const SERVER: &str = include_str!("../src/app/server.rs");
const TMUX: &str = include_str!("../src/app/tmux.rs");

fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    source
        .split_once(start)
        .unwrap_or_else(|| panic!("missing section start: {start}"))
        .1
        .split_once(end)
        .unwrap_or_else(|| panic!("missing section end: {end}"))
        .0
}

fn assert_contains_all(section: &str, calls: &[&str]) {
    for call in calls {
        assert!(section.contains(call), "missing source call: {call}");
    }
}

fn assert_order(section: &str, calls: &[&str]) {
    let mut offset = 0;
    for call in calls {
        let found = section[offset..]
            .find(call)
            .unwrap_or_else(|| panic!("missing ordered source call: {call}"));
        offset += found + call.len();
    }
}

#[test]
fn final_owner_gateways_release_embedded_events() {
    assert_contains_all(
        section(PROC, "fn proc_remove_peer", "fn proc_kill_peer"),
        &["event_release(&raw mut (*peer).event)"],
    );
    assert_contains_all(
        section(INPUT, "fn input_free", "fn input_reset"),
        &[
            "event_release(&raw mut (*ictx).request_timer)",
            "event_release(&raw mut (*ictx).ground_timer)",
        ],
    );
    assert_contains_all(
        section(WINDOW, "fn window_destroy(", "fn window_pane_destroy_ready"),
        &[
            "event_release(&raw mut (*w).name_event)",
            "event_release(&raw mut (*w).alerts_timer)",
            "event_release(&raw mut (*w).offset_timer)",
        ],
    );
    assert_contains_all(
        section(WINDOW, "fn window_pane_destroy(", "fn window_pane_free"),
        &[
            "event_release(&raw mut (*wp).resize_timer)",
            "event_release(&raw mut (*wp).sync_timer)",
            "event_release(&raw mut (*wp).sb_auto_timer)",
        ],
    );
    assert_contains_all(
        section(SESSION, "fn session_destroy", "fn session_lock_timer"),
        &["event_release(&raw mut (*s).lock_timer)"],
    );
    assert_contains_all(
        section(STATUS, "fn status_free", "fn status_redraw"),
        &["event_release(&raw mut (*sl).timer)"],
    );
    assert_contains_all(
        section(MONITOR, "fn monitor_destroy", "fn monitor_parse"),
        &["event_release(&raw mut (*ms).timer)"],
    );
    assert_contains_all(
        section(WINDOW_COPY, "fn window_copy_free", "fn window_copy_add"),
        &[
            "event_release(&raw mut (*data).dragtimer)",
            "event_release(&raw mut (*data).refresh_timer)",
        ],
    );
    assert_contains_all(
        section(
            WINDOW_CLOCK,
            "fn window_clock_free",
            "fn window_clock_resize",
        ),
        &["event_release(&raw mut (*data).timer)"],
    );
    assert_contains_all(
        section(
            WINDOW_PANES,
            "fn window_panes_free",
            "fn window_panes_resize",
        ),
        &["event_release(&raw mut (*data).timer)"],
    );
    assert_contains_all(
        CMD_RUN_SHELL
            .split_once("fn cmd_run_shell_free")
            .expect("missing cmd_run_shell_free")
            .1,
        &["event_release(&raw mut (*cdata).timer)"],
    );
}

#[test]
fn tty_close_releases_events_after_terminal_stop_in_existing_cleanup_order() {
    let close = section(TTY, "fn tty_close", "fn tty_free");
    assert_order(
        close,
        &[
            "event_release(&raw mut (*tty).key_timer)",
            "tty_stop_tty(tty)",
            "event_release(&raw mut (*tty).start_timer)",
            "event_release(&raw mut (*tty).clipboard_timer)",
            "event_release(&raw mut (*tty).timer)",
            "evbuffer_free((*tty).r#in)",
            "event_release(&raw mut (*tty).event_in)",
            "evbuffer_free((*tty).out)",
            "event_release(&raw mut (*tty).event_out)",
            "tty_term_free((*tty).term)",
            "tty_keys_free(tty)",
            "(*tty).flags &= !TTY_OPENED",
        ],
    );
}

#[test]
fn client_lost_keeps_cancellations_then_releases_before_peer_and_fd_teardown() {
    let lost = section(
        SERVER_CLIENT,
        "fn server_client_lost",
        "fn server_client_unref",
    );
    assert_contains_all(
        lost,
        &[
            "event_del(&raw mut (*c).repeat_timer)",
            "event_del(&raw mut (*c).click_timer)",
            "event_del(&raw mut (*c).exit_timer)",
            "event_del(&raw mut (*c).cycle_timer)",
            "event_del(&raw mut (*c).message_timer)",
            "event_release(&raw mut (*c).overlay_timer)",
        ],
    );
    assert_order(
        lost,
        &[
            "format_lost_client(c)",
            "event_release(&raw mut (*c).repeat_timer)",
            "event_release(&raw mut (*c).click_timer)",
            "event_release(&raw mut (*c).exit_timer)",
            "event_release(&raw mut (*c).cycle_timer)",
            "event_release(&raw mut (*c).message_timer)",
            "event_release(&raw mut (*c).overlay_timer)",
            "proc_remove_peer((*c).peer)",
            "close((*c).fd)",
            "server_client_unref(c)",
        ],
    );
}

#[test]
fn resumable_and_process_role_operations_remain_disarms() {
    let stop = section(TTY, "fn tty_stop_tty", "fn tty_close");
    assert_contains_all(
        stop,
        &[
            "event_del(&raw mut (*tty).start_timer)",
            "event_del(&raw mut (*tty).clipboard_timer)",
            "event_del(&raw mut (*tty).timer)",
            "event_del(&raw mut (*tty).event_in)",
            "event_del(&raw mut (*tty).event_out)",
        ],
    );
    assert!(!stop.contains("event_release("));

    let clear_overlay = section(
        SERVER_CLIENT,
        "fn server_client_clear_overlay",
        "fn server_client_set_key_table",
    );
    assert!(clear_overlay.contains("event_del(&raw mut (*c).overlay_timer)"));
    assert!(!clear_overlay.contains("event_release("));

    let clear_signals = section(PROC, "fn proc_clear_signals", "fn proc_add_peer");
    assert!(clear_signals.contains("event_del(&raw mut (*tp).ev_sigint)"));
    assert!(!clear_signals.contains("event_release("));
}

#[test]
fn normal_process_gateways_shutdown_after_application_cleanup() {
    assert_order(
        section(SERVER, "fn server_start", "fn server_loop"),
        &[
            "proc_loop(",
            "job_kill_all()",
            "prompt_save_history()",
            "crate::runtime::backend::shutdown()",
            "exit(0 as ::core::ffi::c_int)",
        ],
    );
    assert_order(
        section(TMUX, "unsafe fn main_0", "pub const TMUX_VERSION"),
        &[
            "let retval = client_main(",
            "crate::runtime::backend::shutdown()",
            "exit(retval)",
        ],
    );
}
