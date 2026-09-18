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
    ($($module:ident)::+) => {
        SuiteLayout {
            event: layout!(
                crate::src::$($module)::+::event;
                token,
            ),
            evbuffer: layout!(crate::src::$($module)::+::evbuffer; token),
            bufferevent: layout!(
                crate::src::$($module)::+::bufferevent;
                token,
            ),
            client: layout!(
                crate::src::$($module)::+::client;
                event, repeat_timer, click_timer, exit_timer, cycle_timer, message_timer,
                overlay_timer, entry,
            ),
            client_file: layout!(crate::src::$($module)::+::client_file; buffer, event, fd, entry),
            session: layout!(crate::src::$($module)::+::session; lock_timer, curw, entry),
            window: layout!(
                crate::src::$($module)::+::window;
                name_event, name_time, alerts_timer, offset_timer, activity_time, entry,
            ),
            window_pane: layout!(
                crate::src::$($module)::+::window_pane;
                sb_auto_timer, argc, event, offset, resize_timer, sync_timer, ictx, pipe_event,
                pipe_offset, tree_entry,
            ),
            status_line: layout!(crate::src::$($module)::+::status_line; timer, screen, entries),
            tty: layout!(
                crate::src::$($module)::+::tty;
                start_timer, clipboard_timer, last_requests, event_in, r#in, event_out, out,
                timer, discarded, key_timer, key_tree,
            ),
        }
    };
}

macro_rules! full_suite_table {
    ($($($module:ident)::+),+ $(,)?) => {
        const FULL_SUITES: &[(&str, SuiteLayout)] = &[
            $((stringify!($($module)::+), suite_layout!($($module)::+))),+
        ];
    };
}

const CANONICAL_SUITE: SuiteLayout = suite_layout!(mux::alerts);

full_suite_table!(
    mux::alerts,
    command::arguments,
    config::cfg,
    app::client,
    command::cmd,
    command::cmd_attach_session,
    command::cmd_bind_key,
    command::cmd_break_pane,
    command::cmd_capture_pane,
    command::cmd_choose_tree,
    command::cmd_command_prompt,
    command::cmd_confirm_before,
    command::cmd_copy_mode,
    command::cmd_detach_client,
    command::cmd_display_menu,
    command::cmd_display_message,
    command::cmd_find,
    command::cmd_find_window,
    command::cmd_if_shell,
    command::cmd_join_pane,
    command::cmd_kill_pane,
    command::cmd_kill_session,
    command::cmd_kill_window,
    command::cmd_list_buffers,
    command::cmd_list_clients,
    command::cmd_list_commands,
    command::cmd_list_keys,
    command::cmd_list_panes,
    command::cmd_list_sessions,
    command::cmd_list_windows,
    command::cmd_load_buffer,
    command::cmd_lock_server,
    command::cmd_move_window,
    command::cmd_new_session,
    command::cmd_new_window,
    command::cmd_parse,
    command::cmd_paste_buffer,
    command::cmd_pipe_pane,
    command::cmd_queue,
    command::cmd_refresh_client,
    command::cmd_rename_session,
    command::cmd_rename_window,
    command::cmd_resize_pane,
    command::cmd_resize_window,
    command::cmd_respawn_pane,
    command::cmd_respawn_window,
    command::cmd_rotate_window,
    command::cmd_run_shell,
    command::cmd_save_buffer,
    command::cmd_select_layout,
    command::cmd_select_pane,
    command::cmd_select_window,
    command::cmd_send_keys,
    command::cmd_server_access,
    command::cmd_set_buffer,
    command::cmd_set_environment,
    command::cmd_set_option,
    command::cmd_show_environment,
    command::cmd_show_messages,
    command::cmd_show_options,
    command::cmd_source_file,
    command::cmd_split_window,
    command::cmd_swap_pane,
    command::cmd_swap_window,
    command::cmd_switch_client,
    command::cmd_wait_for,
    terminal::colour,
    control,
    control::notify,
    environment,
    events,
    events::payload,
    app::file,
    format,
    format::draw,
    events::hooks,
    terminal::input,
    terminal::input_keys,
    process::job,
    config::key_bindings,
    mux::layout,
    mux::layout_custom,
    mux::layout_set,
    ui::menu,
    ui::mode_tree,
    events::monitor,
    mux::names,
    config::options,
    ui::popup,
    ui::prompt,
    mux::resize,
    terminal::screen,
    ui::screen_redraw,
    terminal::screen_write,
    app::server,
    app::server_acl,
    app::server_client,
    app::server_fn,
    mux::session,
    ui::sort,
    mux::spawn,
    ui::status,
    terminal::style,
    terminal::tty,
    terminal::tty_acs,
    terminal::tty_draw,
    terminal::tty_features,
    terminal::tty_keys,
    terminal::tty_term,
    mux::window,
    ui::window_border,
    ui::window_buffer,
    ui::window_client,
    ui::window_clock,
    ui::window_copy,
    ui::window_customize,
    ui::window_panes,
    ui::window_switch,
    ui::window_tree,
    mux::window_visible,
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

fn assert_same_pointer_type<T>(_: *mut T, _: *mut T, _: *mut T) {}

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
fn recursive_session_window_family_uses_canonical_nominal_types() {
    use crate::src::command::cmd_new_session;
    use crate::src::mux::session;
    use crate::src::mux::window;

    assert_same_pointer_type(
        ::core::ptr::null_mut::<session::session>(),
        ::core::ptr::null_mut::<window::session>(),
        ::core::ptr::null_mut::<cmd_new_session::session>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<window::winlinks>(),
        ::core::ptr::null_mut::<session::winlinks>(),
        ::core::ptr::null_mut::<cmd_new_session::winlinks>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<window::winlink>(),
        ::core::ptr::null_mut::<session::winlink>(),
        ::core::ptr::null_mut::<cmd_new_session::winlink>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<window::window>(),
        ::core::ptr::null_mut::<session::window>(),
        ::core::ptr::null_mut::<cmd_new_session::window>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<window::window_pane>(),
        ::core::ptr::null_mut::<session::window_pane>(),
        ::core::ptr::null_mut::<cmd_new_session::window_pane>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<window::layout_cell>(),
        ::core::ptr::null_mut::<session::layout_cell>(),
        ::core::ptr::null_mut::<cmd_new_session::layout_cell>(),
    );
}

#[test]
fn client_cycle_family_uses_canonical_nominal_and_by_value_types() {
    use crate::src::mux::window;
    use crate::src::command::cmd_new_session;
    use crate::src::terminal::{grid, screen, style, tty};
    use crate::src::ui::status;
    use crate::src::app::{client, server_client};

    assert_same_pointer_type(
        ::core::ptr::null_mut::<server_client::client>(),
        ::core::ptr::null_mut::<client::client>(),
        ::core::ptr::null_mut::<cmd_new_session::client>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<tty::tty>(),
        ::core::ptr::null_mut::<server_client::tty>(),
        ::core::ptr::null_mut::<client::tty>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<status::status_line>(),
        ::core::ptr::null_mut::<server_client::status_line>(),
        ::core::ptr::null_mut::<client::status_line>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<grid::grid_cell>(),
        ::core::ptr::null_mut::<screen::grid_cell>(),
        ::core::ptr::null_mut::<style::grid_cell>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<screen::screen>(),
        ::core::ptr::null_mut::<status::screen>(),
        ::core::ptr::null_mut::<tty::screen>(),
    );
    assert_same_pointer_type(
        ::core::ptr::null_mut::<style::style>(),
        ::core::ptr::null_mut::<tty::style>(),
        ::core::ptr::null_mut::<window::style>(),
    );

    let _: for<'a> fn(&'a server_client::client) -> &'a tty::tty = |value| &value.tty;
    let _: for<'a> fn(&'a server_client::client) -> &'a status::status_line =
        |value| &value.status;
    let _: for<'a> fn(&'a status::status_line) -> &'a screen::screen =
        |value| &value.screen;
    let _: for<'a> fn(&'a tty::tty) -> &'a grid::grid_cell = |value| &value.cell;
    let _: for<'a> fn(&'a screen::screen) -> &'a grid::grid_cell = |value| &value.saved_cell;
    let _: for<'a> fn(&'a style::style) -> &'a grid::grid_cell = |value| &value.gc;
    let _: for<'a> fn(&'a window::window_pane) -> &'a style::style =
        |value| &value.scrollbar_style;
}

#[test]
fn cmd_find_state_paths_share_canonical_nominal_and_field_types() {
    use crate::src::mux::session;
    use crate::src::mux::window;
    use crate::src::command::{cmd_find, cmd_new_session};
    use crate::src::terminal::tty;
    use crate::src::ui::status;
    use crate::src::app::{client, server_client};

    let _: fn(cmd_find::cmd_find_state) -> client::cmd_find_state = |value| value;
    let _: fn(cmd_find::cmd_find_state) -> session::cmd_find_state = |value| value;
    let _: fn(cmd_find::cmd_find_state) -> window::cmd_find_state = |value| value;
    let _: fn(cmd_find::cmd_find_state) -> tty::cmd_find_state = |value| value;
    let _: fn(cmd_find::cmd_find_state) -> status::cmd_find_state = |value| value;
    let _: fn(cmd_find::cmd_find_state) -> server_client::cmd_find_state = |value| value;
    let _: fn(cmd_find::cmd_find_state) -> cmd_new_session::cmd_find_state = |value| value;

    let _: for<'a> fn(&'a cmd_find::cmd_find_state) -> &'a *mut cmd_find::cmd_find_state =
        |value| &value.current;
    let _: for<'a> fn(&'a cmd_find::cmd_find_state) -> &'a *mut session::session =
        |value| &value.s;
    let _: for<'a> fn(&'a cmd_find::cmd_find_state) -> &'a *mut window::winlink =
        |value| &value.wl;
    let _: for<'a> fn(&'a cmd_find::cmd_find_state) -> &'a *mut window::window =
        |value| &value.w;
    let _: for<'a> fn(&'a cmd_find::cmd_find_state) -> &'a *mut window::window_pane =
        |value| &value.wp;
}

#[test]
fn proc_partial_event_suite_matches_the_canonical_peer() {
    use crate::src::mux::alerts as canonical;
    use crate::src::process::proc as actual;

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
    use crate::src::ui::{window_clock, window_copy, window_panes};
    use crate::src::command::cmd_run_shell;
    use crate::src::terminal::input;
    use crate::src::{control, events::monitor, process::job};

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
