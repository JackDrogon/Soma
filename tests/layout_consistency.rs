#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

use std::mem::{align_of, offset_of, size_of};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Layout<const N: usize> {
    size: usize,
    alignment: usize,
    offsets: [usize; N],
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct SuiteLayout {
    event: Layout<1>,
    evbuffer: Layout<1>,
    bufferevent: Layout<1>,
    client: Layout<8>,
    client_file: Layout<4>,
    session: Layout<3>,
    window: Layout<6>,
    window_pane: Layout<10>,
    status_line: Layout<3>,
    tty: Layout<11>,
}

macro_rules! layout {
    ($type:ty; $($field:ident),+ $(,)?) => {
        Layout {
            size: size_of::<$type>(),
            alignment: align_of::<$type>(),
            offsets: [$(offset_of!($type, $field)),+],
        }
    };
}

macro_rules! suite_layout {
    ($module:ident) => {
        SuiteLayout {
            event: layout!(
                soma::src::$module::event;
                token,
            ),
            evbuffer: layout!(soma::src::$module::evbuffer; token),
            bufferevent: layout!(
                soma::src::$module::bufferevent;
                token,
            ),
            client: layout!(
                soma::src::$module::client;
                event, repeat_timer, click_timer, exit_timer, cycle_timer, message_timer,
                overlay_timer, entry,
            ),
            client_file: layout!(soma::src::$module::client_file; buffer, event, fd, entry),
            session: layout!(soma::src::$module::session; lock_timer, curw, entry),
            window: layout!(
                soma::src::$module::window;
                name_event, name_time, alerts_timer, offset_timer, activity_time, entry,
            ),
            window_pane: layout!(
                soma::src::$module::window_pane;
                sb_auto_timer, argc, event, offset, resize_timer, sync_timer, ictx, pipe_event,
                pipe_offset, tree_entry,
            ),
            status_line: layout!(soma::src::$module::status_line; timer, screen, entries),
            tty: layout!(
                soma::src::$module::tty;
                start_timer, clipboard_timer, last_requests, event_in, r#in, event_out, out,
                timer, discarded, key_timer, key_tree,
            ),
        }
    };
}

macro_rules! full_suite_table {
    ($($module:ident),+ $(,)?) => {
        const FULL_SUITES: &[(&str, SuiteLayout)] = &[
            $((stringify!($module), suite_layout!($module))),+
        ];
    };
}

const CANONICAL_SUITE: SuiteLayout = suite_layout!(alerts);

full_suite_table!(
    alerts,
    arguments,
    cfg,
    client,
    cmd,
    cmd_attach_session,
    cmd_bind_key,
    cmd_break_pane,
    cmd_capture_pane,
    cmd_choose_tree,
    cmd_command_prompt,
    cmd_confirm_before,
    cmd_copy_mode,
    cmd_detach_client,
    cmd_display_menu,
    cmd_display_message,
    cmd_find,
    cmd_find_window,
    cmd_if_shell,
    cmd_join_pane,
    cmd_kill_pane,
    cmd_kill_session,
    cmd_kill_window,
    cmd_list_buffers,
    cmd_list_clients,
    cmd_list_commands,
    cmd_list_keys,
    cmd_list_panes,
    cmd_list_sessions,
    cmd_list_windows,
    cmd_load_buffer,
    cmd_lock_server,
    cmd_move_window,
    cmd_new_session,
    cmd_new_window,
    cmd_parse,
    cmd_paste_buffer,
    cmd_pipe_pane,
    cmd_queue,
    cmd_refresh_client,
    cmd_rename_session,
    cmd_rename_window,
    cmd_resize_pane,
    cmd_resize_window,
    cmd_respawn_pane,
    cmd_respawn_window,
    cmd_rotate_window,
    cmd_run_shell,
    cmd_save_buffer,
    cmd_select_layout,
    cmd_select_pane,
    cmd_select_window,
    cmd_send_keys,
    cmd_server_access,
    cmd_set_buffer,
    cmd_set_environment,
    cmd_set_option,
    cmd_show_environment,
    cmd_show_messages,
    cmd_show_options,
    cmd_source_file,
    cmd_split_window,
    cmd_swap_pane,
    cmd_swap_window,
    cmd_switch_client,
    cmd_wait_for,
    colour,
    control,
    control_notify,
    environ,
    events,
    events_payload,
    file,
    format,
    format_draw,
    hooks,
    input,
    input_keys,
    job,
    key_bindings,
    layout,
    layout_custom,
    layout_set,
    menu,
    mode_tree,
    monitor,
    names,
    options,
    popup,
    prompt,
    resize,
    screen,
    screen_redraw,
    screen_write,
    server,
    server_acl,
    server_client,
    server_fn,
    session,
    sort,
    spawn,
    status,
    style,
    tty,
    tty_acs,
    tty_draw,
    tty_features,
    tty_keys,
    tty_term,
    window,
    window_border,
    window_buffer,
    window_client,
    window_clock,
    window_copy,
    window_customize,
    window_panes,
    window_switch,
    window_tree,
    window_visible,
);

fn field_layout<Parent, Field>(_: for<'a> fn(&'a Parent) -> &'a Field) -> (usize, usize) {
    (size_of::<Field>(), align_of::<Field>())
}

fn assert_field_in_bounds<Parent, Field>(
    name: &str,
    offset: usize,
    accessor: for<'a> fn(&'a Parent) -> &'a Field,
) {
    let (field_size, field_alignment) = field_layout(accessor);
    assert_eq!(
        offset % field_alignment,
        0,
        "{name} is not aligned for its actual Rust field type"
    );
    assert!(
        offset + field_size <= size_of::<Parent>(),
        "{name} extends past its parent"
    );
}

fn assert_anchor_after_field<Parent, Field>(
    name: &str,
    offset: usize,
    accessor: for<'a> fn(&'a Parent) -> &'a Field,
    anchor: usize,
) {
    assert_field_in_bounds(name, offset, accessor);
    assert!(
        anchor >= offset + size_of::<Field>(),
        "the trailing anchor overlaps {name}"
    );
}

#[test]
fn all_complete_generated_suites_match_the_canonical_peer() {
    assert_eq!(FULL_SUITES.len(), 120, "the suite table must stay exhaustive");
    for (module, actual) in FULL_SUITES {
        assert_eq!(
            *actual, CANONICAL_SUITE,
            "{module} layout differs from the canonical alerts copy"
        );
    }
}

#[test]
fn proc_partial_event_suite_matches_the_canonical_peer() {
    use soma::src::{alerts as canonical, proc as actual};

    assert_eq!(
        layout!(
            actual::event;
            token,
        ),
        layout!(
            canonical::event;
            token,
        ),
        "proc::event layout differs from the canonical alerts copy"
    );

    assert_anchor_after_field::<actual::tmuxpeer, actual::event>(
        "proc::tmuxpeer.event",
        offset_of!(actual::tmuxpeer, event),
        |value| &value.event,
        offset_of!(actual::tmuxpeer, uid),
    );

    let signal_offsets = [
        offset_of!(actual::tmuxproc, ev_sigint),
        offset_of!(actual::tmuxproc, ev_sighup),
        offset_of!(actual::tmuxproc, ev_sigchld),
        offset_of!(actual::tmuxproc, ev_sigcont),
        offset_of!(actual::tmuxproc, ev_sigterm),
        offset_of!(actual::tmuxproc, ev_sigusr1),
        offset_of!(actual::tmuxproc, ev_sigusr2),
        offset_of!(actual::tmuxproc, ev_sigwinch),
    ];
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sigint;
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sighup;
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sigchld;
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sigcont;
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sigterm;
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sigusr1;
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sigusr2;
    let _: for<'a> fn(&'a actual::tmuxproc) -> &'a actual::event =
        |value| &value.ev_sigwinch;

    for pair in signal_offsets.windows(2) {
        assert_eq!(
            pair[1],
            pair[0] + size_of::<actual::event>(),
            "proc::tmuxproc signal events must remain contiguous"
        );
    }
    assert!(
        offset_of!(actual::tmuxproc, peers)
            >= signal_offsets[signal_offsets.len() - 1] + size_of::<actual::event>(),
        "proc::tmuxproc.peers overlaps ev_sigwinch"
    );
}

#[test]
fn public_role_specific_event_parents_use_their_module_field_types() {
    use soma::src::window_panes;
    use soma::src::{cmd_run_shell, control, input, job, monitor, window_clock, window_copy};

    assert_anchor_after_field::<cmd_run_shell::cmd_run_shell_data, cmd_run_shell::event>(
        "cmd_run_shell::cmd_run_shell_data.timer",
        offset_of!(cmd_run_shell::cmd_run_shell_data, timer),
        |value| &value.timer,
        offset_of!(cmd_run_shell::cmd_run_shell_data, flags),
    );
    assert_field_in_bounds::<control::control_state, *mut control::bufferevent>(
        "control::control_state.read_event",
        offset_of!(control::control_state, read_event),
        |value| &value.read_event,
    );
    assert_anchor_after_field::<control::control_state, *mut control::bufferevent>(
        "control::control_state.write_event",
        offset_of!(control::control_state, write_event),
        |value| &value.write_event,
        offset_of!(control::control_state, subs),
    );
    assert_anchor_after_field::<input::input_ctx, *mut input::bufferevent>(
        "input::input_ctx.event",
        offset_of!(input::input_ctx, event),
        |value| &value.event,
        offset_of!(input::input_ctx, ctx),
    );
    assert_anchor_after_field::<input::input_ctx, input::event>(
        "input::input_ctx.request_timer",
        offset_of!(input::input_ctx, request_timer),
        |value| &value.request_timer,
        offset_of!(input::input_ctx, since_ground),
    );
    assert_anchor_after_field::<input::input_ctx, *mut input::evbuffer>(
        "input::input_ctx.since_ground",
        offset_of!(input::input_ctx, since_ground),
        |value| &value.since_ground,
        offset_of!(input::input_ctx, ground_timer),
    );
    assert_field_in_bounds::<input::input_ctx, input::event>(
        "input::input_ctx.ground_timer",
        offset_of!(input::input_ctx, ground_timer),
        |value| &value.ground_timer,
    );
    assert_anchor_after_field::<job::job, *mut job::bufferevent>(
        "job::job.event",
        offset_of!(job::job, event),
        |value| &value.event,
        offset_of!(job::job, updatecb),
    );
    assert_anchor_after_field::<monitor::monitor_set, monitor::event>(
        "monitor::monitor_set.timer",
        offset_of!(monitor::monitor_set, timer),
        |value| &value.timer,
        offset_of!(monitor::monitor_set, generation),
    );
    assert_field_in_bounds::<window_clock::window_clock_mode_data, window_clock::event>(
        "window_clock::window_clock_mode_data.timer",
        offset_of!(window_clock::window_clock_mode_data, timer),
        |value| &value.timer,
    );
    assert_field_in_bounds::<window_copy::window_copy_mode_data, window_copy::event>(
        "window_copy::window_copy_mode_data.dragtimer",
        offset_of!(window_copy::window_copy_mode_data, dragtimer),
        |value| &value.dragtimer,
    );
    assert_anchor_after_field::<window_copy::window_copy_mode_data, window_copy::event>(
        "window_copy::window_copy_mode_data.refresh_timer",
        offset_of!(window_copy::window_copy_mode_data, refresh_timer),
        |value| &value.refresh_timer,
        offset_of!(window_copy::window_copy_mode_data, refresh_active),
    );
    assert_anchor_after_field::<window_panes::window_panes_modedata, window_panes::event>(
        "window_panes::window_panes_modedata.timer",
        offset_of!(window_panes::window_panes_modedata, timer),
        |value| &value.timer,
        offset_of!(window_panes::window_panes_modedata, state),
    );
}
