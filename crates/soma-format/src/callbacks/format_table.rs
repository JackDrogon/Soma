use bstr::BString;
use soma_kernel::error::bytes::ByteWriter;

use super::buffer::{
    format_cb_buffer_created, format_cb_buffer_full, format_cb_buffer_mode_format, format_cb_buffer_name,
    format_cb_buffer_sample, format_cb_buffer_size,
};
use super::client::{
    format_cb_client_activity, format_cb_client_cell_height, format_cb_client_cell_width,
    format_cb_client_colours, format_cb_client_control_mode, format_cb_client_created,
    format_cb_client_discarded, format_cb_client_flags, format_cb_client_height, format_cb_client_key_table,
    format_cb_client_last_session, format_cb_client_mode_format, format_cb_client_name, format_cb_client_pid,
    format_cb_client_prefix, format_cb_client_readonly, format_cb_client_session, format_cb_client_termfeatures,
    format_cb_client_termname, format_cb_client_termtype, format_cb_client_theme, format_cb_client_tty,
    format_cb_client_uid, format_cb_client_user, format_cb_client_utf8, format_cb_client_width,
    format_cb_client_written, format_cb_window_bigger, format_cb_window_offset_x, format_cb_window_offset_y,
};
use super::mouse::{
    format_cb_mouse_hyperlink, format_cb_mouse_line, format_cb_mouse_pane, format_cb_mouse_status_line,
    format_cb_mouse_status_range, format_cb_mouse_word, format_cb_mouse_x, format_cb_mouse_y,
};
use super::pane::{
    format_cb_current_command, format_cb_current_path, format_cb_pane_active, format_cb_pane_at_bottom,
    format_cb_pane_at_left, format_cb_pane_at_right, format_cb_pane_at_top, format_cb_pane_bg,
    format_cb_pane_bottom, format_cb_pane_command_duration, format_cb_pane_command_end_time,
    format_cb_pane_command_running, format_cb_pane_command_start_time, format_cb_pane_command_status,
    format_cb_pane_dead, format_cb_pane_dead_signal, format_cb_pane_dead_status, format_cb_pane_dead_time,
    format_cb_pane_fg, format_cb_pane_flags, format_cb_pane_floating_flag, format_cb_pane_format,
    format_cb_pane_height, format_cb_pane_id, format_cb_pane_in_mode, format_cb_pane_index,
    format_cb_pane_input_off, format_cb_pane_last, format_cb_pane_last_output_time,
    format_cb_pane_last_prompt_time, format_cb_pane_left, format_cb_pane_marked, format_cb_pane_marked_set,
    format_cb_pane_modal_flag, format_cb_pane_mode, format_cb_pane_output_generation, format_cb_pane_pid,
    format_cb_pane_pipe, format_cb_pane_pipe_pid, format_cb_pane_right, format_cb_pane_search_string,
    format_cb_pane_synchronized, format_cb_pane_top, format_cb_pane_tty, format_cb_pane_unseen_changes,
    format_cb_pane_unzoomed_height, format_cb_pane_unzoomed_width, format_cb_pane_width, format_cb_pane_x,
    format_cb_pane_y, format_cb_pane_z, format_cb_pane_zoomed_flag, format_cb_start_command,
    format_cb_start_command_list, format_cb_start_path,
};
use super::screen::{
    format_cb_alternate_on, format_cb_alternate_saved_x, format_cb_alternate_saved_y,
    format_cb_bracket_paste_flag, format_cb_cursor_blinking, format_cb_cursor_character,
    format_cb_cursor_colour, format_cb_cursor_flag, format_cb_cursor_shape, format_cb_cursor_very_visible,
    format_cb_cursor_x, format_cb_cursor_y, format_cb_history_added, format_cb_history_all_bytes,
    format_cb_history_bytes, format_cb_history_collected, format_cb_history_generation, format_cb_history_limit,
    format_cb_history_size, format_cb_insert_flag, format_cb_keypad_cursor_flag, format_cb_keypad_flag,
    format_cb_mouse_all_flag, format_cb_mouse_any_flag, format_cb_mouse_button_flag, format_cb_mouse_sgr_flag,
    format_cb_mouse_standard_flag, format_cb_mouse_utf8_flag, format_cb_origin_flag, format_cb_pane_key_mode,
    format_cb_pane_path, format_cb_pane_pb_progress, format_cb_pane_pb_state, format_cb_pane_private_modes,
    format_cb_pane_tabs, format_cb_pane_title, format_cb_scroll_region_lower, format_cb_scroll_region_upper,
    format_cb_synchronized_output_flag, format_cb_wrap_flag,
};
use super::server::{
    format_cb_config_files, format_cb_host, format_cb_host_short, format_cb_next_session_id, format_cb_pid,
    format_cb_server_sessions, format_cb_sixel_support, format_cb_socket_path, format_cb_start_time,
    format_cb_tree_mode_format, format_cb_uid, format_cb_user, format_cb_version,
};
use super::session::{
    format_cb_active_window_index, format_cb_last_window_index, format_cb_session_active,
    format_cb_session_activity, format_cb_session_activity_flag, format_cb_session_alert,
    format_cb_session_alerts, format_cb_session_attached, format_cb_session_attached_list,
    format_cb_session_bell_flag, format_cb_session_created, format_cb_session_format, format_cb_session_group,
    format_cb_session_group_attached, format_cb_session_group_attached_list, format_cb_session_group_list,
    format_cb_session_group_many_attached, format_cb_session_group_size, format_cb_session_grouped,
    format_cb_session_id, format_cb_session_last_attached, format_cb_session_many_attached,
    format_cb_session_marked, format_cb_session_name, format_cb_session_path, format_cb_session_silence_flag,
    format_cb_session_stack, format_cb_session_windows,
};
use super::window::{
    format_cb_window_active, format_cb_window_active_clients, format_cb_window_active_clients_list,
    format_cb_window_active_sessions, format_cb_window_active_sessions_list, format_cb_window_activity,
    format_cb_window_activity_flag, format_cb_window_bell_flag, format_cb_window_cell_height,
    format_cb_window_cell_width, format_cb_window_end_flag, format_cb_window_flags, format_cb_window_format,
    format_cb_window_height, format_cb_window_id, format_cb_window_index, format_cb_window_last_flag,
    format_cb_window_layout, format_cb_window_linked, format_cb_window_linked_sessions,
    format_cb_window_linked_sessions_list, format_cb_window_manual_height, format_cb_window_manual_width,
    format_cb_window_marked_flag, format_cb_window_modal_pane, format_cb_window_name, format_cb_window_panes,
    format_cb_window_raw_flags, format_cb_window_silence_flag, format_cb_window_stack_index,
    format_cb_window_start_flag, format_cb_window_visible_layout, format_cb_window_width,
    format_cb_window_zoomed_flag,
};
use crate::format_tree::FormatTree;
use crate::value::seconds_value;

/// A static builtin key and its producer, mirroring tmux's `struct format_table_entry`.
/// Rows are copied before callbacks run so no entry borrow crosses callback effects.
#[derive(Clone, Copy)]
pub(crate) struct BuiltinEntry {
    pub key: &'static [u8],
    pub callback: BuiltinCallback,
}

/// What a builtin key produces. The two kinds are read differently — a
/// timestamp can be reformatted by the time modifiers, a string cannot — so the
/// distinction the C `type` column carried is in the callback itself.
/// Mirrors `enum format_table_type` together with its typed producer; neither variant caches results.
#[derive(Clone, Copy)]
pub(crate) enum BuiltinCallback {
    String(BuiltinStringCallback),
    Time(TimeCallback),
}

/// Builtin-table producer invoked afresh on each lookup, unlike a cached caller callback.
/// Receives the current tree and returns `None` when its target has no value.
pub(super) type BuiltinStringCallback = fn(&mut FormatTree<'_>) -> Option<BString>;

/// Produces one format timestamp, or `None` where C returned NULL.
///
/// Only the builtin table has these. The seconds come back by value, so the
/// per-callback static timestamp C needed in order to hand out a pointer is
/// gone.
type TimeCallback = fn(&mut FormatTree<'_>) -> Option<i64>;

impl BuiltinCallback {
    /// Invokes the builtin on each read, spelling timestamps as decimal Unix seconds.
    /// Propagates `None` from the producer; callbacks may query the OS or populate account-name caches.
    pub(crate) fn produce(self, tree: &mut FormatTree<'_>) -> Option<BString> {
        match self {
            Self::String(callback) => callback(tree),
            Self::Time(callback) => callback(tree).map(seconds_value),
        }
    }
}

/// Appends one C `%.*f` value under the application's C numeric locale and
/// default round-to-nearest mode.
pub(crate) fn append_fixed_float(message: &mut ByteWriter, prec: u32, value: f64) {
    if value.is_nan() {
        if value.is_sign_negative() {
            message.bytes(b"-");
        }
        message.bytes(b"nan");
        return;
    }
    if value == f64::INFINITY {
        message.bytes(b"inf");
        return;
    }
    if value == f64::NEG_INFINITY {
        message.bytes(b"-inf");
        return;
    }

    let precision = prec as i32;
    let precision = if precision < 0 { 6 } else { precision as usize };
    write!(message, "{value:.precision$}");
}

/// Keeps [`FORMAT_TABLE`] to one readable row per key.
const fn builtin(key: &'static [u8], callback: BuiltinCallback) -> BuiltinEntry {
    BuiltinEntry {
        key,
        callback,
    }
}

/// Every key tmux answers without the caller adding it.
///
/// Sorted by raw key bytes, the order `strcmp` and `bsearch` gave C, and read
/// only through [`format_table_get`] and [`FormatTree::each`].
pub(crate) static FORMAT_TABLE: [BuiltinEntry; 214] = [
    builtin(b"active_window_index", BuiltinCallback::String(format_cb_active_window_index)),
    builtin(b"alternate_on", BuiltinCallback::String(format_cb_alternate_on)),
    builtin(b"alternate_saved_x", BuiltinCallback::String(format_cb_alternate_saved_x)),
    builtin(b"alternate_saved_y", BuiltinCallback::String(format_cb_alternate_saved_y)),
    builtin(b"bracket_paste_flag", BuiltinCallback::String(format_cb_bracket_paste_flag)),
    builtin(b"buffer_created", BuiltinCallback::Time(format_cb_buffer_created)),
    builtin(b"buffer_full", BuiltinCallback::String(format_cb_buffer_full)),
    builtin(b"buffer_mode_format", BuiltinCallback::String(format_cb_buffer_mode_format)),
    builtin(b"buffer_name", BuiltinCallback::String(format_cb_buffer_name)),
    builtin(b"buffer_sample", BuiltinCallback::String(format_cb_buffer_sample)),
    builtin(b"buffer_size", BuiltinCallback::String(format_cb_buffer_size)),
    builtin(b"client_activity", BuiltinCallback::Time(format_cb_client_activity)),
    builtin(b"client_cell_height", BuiltinCallback::String(format_cb_client_cell_height)),
    builtin(b"client_cell_width", BuiltinCallback::String(format_cb_client_cell_width)),
    builtin(b"client_colours", BuiltinCallback::String(format_cb_client_colours)),
    builtin(b"client_control_mode", BuiltinCallback::String(format_cb_client_control_mode)),
    builtin(b"client_created", BuiltinCallback::Time(format_cb_client_created)),
    builtin(b"client_discarded", BuiltinCallback::String(format_cb_client_discarded)),
    builtin(b"client_flags", BuiltinCallback::String(format_cb_client_flags)),
    builtin(b"client_height", BuiltinCallback::String(format_cb_client_height)),
    builtin(b"client_key_table", BuiltinCallback::String(format_cb_client_key_table)),
    builtin(b"client_last_session", BuiltinCallback::String(format_cb_client_last_session)),
    builtin(b"client_mode_format", BuiltinCallback::String(format_cb_client_mode_format)),
    builtin(b"client_name", BuiltinCallback::String(format_cb_client_name)),
    builtin(b"client_pid", BuiltinCallback::String(format_cb_client_pid)),
    builtin(b"client_prefix", BuiltinCallback::String(format_cb_client_prefix)),
    builtin(b"client_readonly", BuiltinCallback::String(format_cb_client_readonly)),
    builtin(b"client_session", BuiltinCallback::String(format_cb_client_session)),
    builtin(b"client_termfeatures", BuiltinCallback::String(format_cb_client_termfeatures)),
    builtin(b"client_termname", BuiltinCallback::String(format_cb_client_termname)),
    builtin(b"client_termtype", BuiltinCallback::String(format_cb_client_termtype)),
    builtin(b"client_theme", BuiltinCallback::String(format_cb_client_theme)),
    builtin(b"client_tty", BuiltinCallback::String(format_cb_client_tty)),
    builtin(b"client_uid", BuiltinCallback::String(format_cb_client_uid)),
    builtin(b"client_user", BuiltinCallback::String(format_cb_client_user)),
    builtin(b"client_utf8", BuiltinCallback::String(format_cb_client_utf8)),
    builtin(b"client_width", BuiltinCallback::String(format_cb_client_width)),
    builtin(b"client_written", BuiltinCallback::String(format_cb_client_written)),
    builtin(b"config_files", BuiltinCallback::String(format_cb_config_files)),
    builtin(b"cursor_blinking", BuiltinCallback::String(format_cb_cursor_blinking)),
    builtin(b"cursor_character", BuiltinCallback::String(format_cb_cursor_character)),
    builtin(b"cursor_colour", BuiltinCallback::String(format_cb_cursor_colour)),
    builtin(b"cursor_flag", BuiltinCallback::String(format_cb_cursor_flag)),
    builtin(b"cursor_shape", BuiltinCallback::String(format_cb_cursor_shape)),
    builtin(b"cursor_very_visible", BuiltinCallback::String(format_cb_cursor_very_visible)),
    builtin(b"cursor_x", BuiltinCallback::String(format_cb_cursor_x)),
    builtin(b"cursor_y", BuiltinCallback::String(format_cb_cursor_y)),
    builtin(b"history_added", BuiltinCallback::String(format_cb_history_added)),
    builtin(b"history_all_bytes", BuiltinCallback::String(format_cb_history_all_bytes)),
    builtin(b"history_bytes", BuiltinCallback::String(format_cb_history_bytes)),
    builtin(b"history_collected", BuiltinCallback::String(format_cb_history_collected)),
    builtin(b"history_generation", BuiltinCallback::String(format_cb_history_generation)),
    builtin(b"history_limit", BuiltinCallback::String(format_cb_history_limit)),
    builtin(b"history_size", BuiltinCallback::String(format_cb_history_size)),
    builtin(b"host", BuiltinCallback::String(format_cb_host)),
    builtin(b"host_short", BuiltinCallback::String(format_cb_host_short)),
    builtin(b"insert_flag", BuiltinCallback::String(format_cb_insert_flag)),
    builtin(b"keypad_cursor_flag", BuiltinCallback::String(format_cb_keypad_cursor_flag)),
    builtin(b"keypad_flag", BuiltinCallback::String(format_cb_keypad_flag)),
    builtin(b"last_window_index", BuiltinCallback::String(format_cb_last_window_index)),
    builtin(b"mouse_all_flag", BuiltinCallback::String(format_cb_mouse_all_flag)),
    builtin(b"mouse_any_flag", BuiltinCallback::String(format_cb_mouse_any_flag)),
    builtin(b"mouse_button_flag", BuiltinCallback::String(format_cb_mouse_button_flag)),
    builtin(b"mouse_hyperlink", BuiltinCallback::String(format_cb_mouse_hyperlink)),
    builtin(b"mouse_line", BuiltinCallback::String(format_cb_mouse_line)),
    builtin(b"mouse_pane", BuiltinCallback::String(format_cb_mouse_pane)),
    builtin(b"mouse_sgr_flag", BuiltinCallback::String(format_cb_mouse_sgr_flag)),
    builtin(b"mouse_standard_flag", BuiltinCallback::String(format_cb_mouse_standard_flag)),
    builtin(b"mouse_status_line", BuiltinCallback::String(format_cb_mouse_status_line)),
    builtin(b"mouse_status_range", BuiltinCallback::String(format_cb_mouse_status_range)),
    builtin(b"mouse_utf8_flag", BuiltinCallback::String(format_cb_mouse_utf8_flag)),
    builtin(b"mouse_word", BuiltinCallback::String(format_cb_mouse_word)),
    builtin(b"mouse_x", BuiltinCallback::String(format_cb_mouse_x)),
    builtin(b"mouse_y", BuiltinCallback::String(format_cb_mouse_y)),
    builtin(b"next_session_id", BuiltinCallback::String(format_cb_next_session_id)),
    builtin(b"origin_flag", BuiltinCallback::String(format_cb_origin_flag)),
    builtin(b"pane_active", BuiltinCallback::String(format_cb_pane_active)),
    builtin(b"pane_at_bottom", BuiltinCallback::String(format_cb_pane_at_bottom)),
    builtin(b"pane_at_left", BuiltinCallback::String(format_cb_pane_at_left)),
    builtin(b"pane_at_right", BuiltinCallback::String(format_cb_pane_at_right)),
    builtin(b"pane_at_top", BuiltinCallback::String(format_cb_pane_at_top)),
    builtin(b"pane_bg", BuiltinCallback::String(format_cb_pane_bg)),
    builtin(b"pane_bottom", BuiltinCallback::String(format_cb_pane_bottom)),
    builtin(b"pane_command_duration", BuiltinCallback::String(format_cb_pane_command_duration)),
    builtin(b"pane_command_end_time", BuiltinCallback::Time(format_cb_pane_command_end_time)),
    builtin(b"pane_command_running", BuiltinCallback::String(format_cb_pane_command_running)),
    builtin(b"pane_command_start_time", BuiltinCallback::Time(format_cb_pane_command_start_time)),
    builtin(b"pane_command_status", BuiltinCallback::String(format_cb_pane_command_status)),
    builtin(b"pane_current_command", BuiltinCallback::String(format_cb_current_command)),
    builtin(b"pane_current_path", BuiltinCallback::String(format_cb_current_path)),
    builtin(b"pane_dead", BuiltinCallback::String(format_cb_pane_dead)),
    builtin(b"pane_dead_signal", BuiltinCallback::String(format_cb_pane_dead_signal)),
    builtin(b"pane_dead_status", BuiltinCallback::String(format_cb_pane_dead_status)),
    builtin(b"pane_dead_time", BuiltinCallback::Time(format_cb_pane_dead_time)),
    builtin(b"pane_fg", BuiltinCallback::String(format_cb_pane_fg)),
    builtin(b"pane_flags", BuiltinCallback::String(format_cb_pane_flags)),
    builtin(b"pane_floating_flag", BuiltinCallback::String(format_cb_pane_floating_flag)),
    builtin(b"pane_format", BuiltinCallback::String(format_cb_pane_format)),
    builtin(b"pane_height", BuiltinCallback::String(format_cb_pane_height)),
    builtin(b"pane_id", BuiltinCallback::String(format_cb_pane_id)),
    builtin(b"pane_in_mode", BuiltinCallback::String(format_cb_pane_in_mode)),
    builtin(b"pane_index", BuiltinCallback::String(format_cb_pane_index)),
    builtin(b"pane_input_off", BuiltinCallback::String(format_cb_pane_input_off)),
    builtin(b"pane_key_mode", BuiltinCallback::String(format_cb_pane_key_mode)),
    builtin(b"pane_last", BuiltinCallback::String(format_cb_pane_last)),
    builtin(b"pane_last_output_time", BuiltinCallback::Time(format_cb_pane_last_output_time)),
    builtin(b"pane_last_prompt_time", BuiltinCallback::Time(format_cb_pane_last_prompt_time)),
    builtin(b"pane_left", BuiltinCallback::String(format_cb_pane_left)),
    builtin(b"pane_marked", BuiltinCallback::String(format_cb_pane_marked)),
    builtin(b"pane_marked_set", BuiltinCallback::String(format_cb_pane_marked_set)),
    builtin(b"pane_modal_flag", BuiltinCallback::String(format_cb_pane_modal_flag)),
    builtin(b"pane_mode", BuiltinCallback::String(format_cb_pane_mode)),
    builtin(b"pane_output_generation", BuiltinCallback::String(format_cb_pane_output_generation)),
    builtin(b"pane_path", BuiltinCallback::String(format_cb_pane_path)),
    builtin(b"pane_pb_progress", BuiltinCallback::String(format_cb_pane_pb_progress)),
    builtin(b"pane_pb_state", BuiltinCallback::String(format_cb_pane_pb_state)),
    builtin(b"pane_pid", BuiltinCallback::String(format_cb_pane_pid)),
    builtin(b"pane_pipe", BuiltinCallback::String(format_cb_pane_pipe)),
    builtin(b"pane_pipe_pid", BuiltinCallback::String(format_cb_pane_pipe_pid)),
    builtin(b"pane_private_modes", BuiltinCallback::String(format_cb_pane_private_modes)),
    builtin(b"pane_right", BuiltinCallback::String(format_cb_pane_right)),
    builtin(b"pane_search_string", BuiltinCallback::String(format_cb_pane_search_string)),
    builtin(b"pane_start_command", BuiltinCallback::String(format_cb_start_command)),
    builtin(b"pane_start_command_list", BuiltinCallback::String(format_cb_start_command_list)),
    builtin(b"pane_start_path", BuiltinCallback::String(format_cb_start_path)),
    builtin(b"pane_synchronized", BuiltinCallback::String(format_cb_pane_synchronized)),
    builtin(b"pane_tabs", BuiltinCallback::String(format_cb_pane_tabs)),
    builtin(b"pane_title", BuiltinCallback::String(format_cb_pane_title)),
    builtin(b"pane_top", BuiltinCallback::String(format_cb_pane_top)),
    builtin(b"pane_tty", BuiltinCallback::String(format_cb_pane_tty)),
    builtin(b"pane_unseen_changes", BuiltinCallback::String(format_cb_pane_unseen_changes)),
    builtin(b"pane_unzoomed_height", BuiltinCallback::String(format_cb_pane_unzoomed_height)),
    builtin(b"pane_unzoomed_width", BuiltinCallback::String(format_cb_pane_unzoomed_width)),
    builtin(b"pane_width", BuiltinCallback::String(format_cb_pane_width)),
    builtin(b"pane_x", BuiltinCallback::String(format_cb_pane_x)),
    builtin(b"pane_y", BuiltinCallback::String(format_cb_pane_y)),
    builtin(b"pane_z", BuiltinCallback::String(format_cb_pane_z)),
    builtin(b"pane_zoomed_flag", BuiltinCallback::String(format_cb_pane_zoomed_flag)),
    builtin(b"pid", BuiltinCallback::String(format_cb_pid)),
    builtin(b"scroll_region_lower", BuiltinCallback::String(format_cb_scroll_region_lower)),
    builtin(b"scroll_region_upper", BuiltinCallback::String(format_cb_scroll_region_upper)),
    builtin(b"server_sessions", BuiltinCallback::String(format_cb_server_sessions)),
    builtin(b"session_active", BuiltinCallback::String(format_cb_session_active)),
    builtin(b"session_activity", BuiltinCallback::Time(format_cb_session_activity)),
    builtin(b"session_activity_flag", BuiltinCallback::String(format_cb_session_activity_flag)),
    builtin(b"session_alert", BuiltinCallback::String(format_cb_session_alert)),
    builtin(b"session_alerts", BuiltinCallback::String(format_cb_session_alerts)),
    builtin(b"session_attached", BuiltinCallback::String(format_cb_session_attached)),
    builtin(b"session_attached_list", BuiltinCallback::String(format_cb_session_attached_list)),
    builtin(b"session_bell_flag", BuiltinCallback::String(format_cb_session_bell_flag)),
    builtin(b"session_created", BuiltinCallback::Time(format_cb_session_created)),
    builtin(b"session_format", BuiltinCallback::String(format_cb_session_format)),
    builtin(b"session_group", BuiltinCallback::String(format_cb_session_group)),
    builtin(b"session_group_attached", BuiltinCallback::String(format_cb_session_group_attached)),
    builtin(b"session_group_attached_list", BuiltinCallback::String(format_cb_session_group_attached_list)),
    builtin(b"session_group_list", BuiltinCallback::String(format_cb_session_group_list)),
    builtin(b"session_group_many_attached", BuiltinCallback::String(format_cb_session_group_many_attached)),
    builtin(b"session_group_size", BuiltinCallback::String(format_cb_session_group_size)),
    builtin(b"session_grouped", BuiltinCallback::String(format_cb_session_grouped)),
    builtin(b"session_id", BuiltinCallback::String(format_cb_session_id)),
    builtin(b"session_last_attached", BuiltinCallback::Time(format_cb_session_last_attached)),
    builtin(b"session_many_attached", BuiltinCallback::String(format_cb_session_many_attached)),
    builtin(b"session_marked", BuiltinCallback::String(format_cb_session_marked)),
    builtin(b"session_name", BuiltinCallback::String(format_cb_session_name)),
    builtin(b"session_path", BuiltinCallback::String(format_cb_session_path)),
    builtin(b"session_silence_flag", BuiltinCallback::String(format_cb_session_silence_flag)),
    builtin(b"session_stack", BuiltinCallback::String(format_cb_session_stack)),
    builtin(b"session_windows", BuiltinCallback::String(format_cb_session_windows)),
    builtin(b"sixel_support", BuiltinCallback::String(format_cb_sixel_support)),
    builtin(b"socket_path", BuiltinCallback::String(format_cb_socket_path)),
    builtin(b"start_time", BuiltinCallback::Time(format_cb_start_time)),
    builtin(b"synchronized_output_flag", BuiltinCallback::String(format_cb_synchronized_output_flag)),
    builtin(b"tree_mode_format", BuiltinCallback::String(format_cb_tree_mode_format)),
    builtin(b"uid", BuiltinCallback::String(format_cb_uid)),
    builtin(b"user", BuiltinCallback::String(format_cb_user)),
    builtin(b"version", BuiltinCallback::String(format_cb_version)),
    builtin(b"window_active", BuiltinCallback::String(format_cb_window_active)),
    builtin(b"window_active_clients", BuiltinCallback::String(format_cb_window_active_clients)),
    builtin(b"window_active_clients_list", BuiltinCallback::String(format_cb_window_active_clients_list)),
    builtin(b"window_active_sessions", BuiltinCallback::String(format_cb_window_active_sessions)),
    builtin(b"window_active_sessions_list", BuiltinCallback::String(format_cb_window_active_sessions_list)),
    builtin(b"window_activity", BuiltinCallback::Time(format_cb_window_activity)),
    builtin(b"window_activity_flag", BuiltinCallback::String(format_cb_window_activity_flag)),
    builtin(b"window_bell_flag", BuiltinCallback::String(format_cb_window_bell_flag)),
    builtin(b"window_bigger", BuiltinCallback::String(format_cb_window_bigger)),
    builtin(b"window_cell_height", BuiltinCallback::String(format_cb_window_cell_height)),
    builtin(b"window_cell_width", BuiltinCallback::String(format_cb_window_cell_width)),
    builtin(b"window_end_flag", BuiltinCallback::String(format_cb_window_end_flag)),
    builtin(b"window_flags", BuiltinCallback::String(format_cb_window_flags)),
    builtin(b"window_format", BuiltinCallback::String(format_cb_window_format)),
    builtin(b"window_height", BuiltinCallback::String(format_cb_window_height)),
    builtin(b"window_id", BuiltinCallback::String(format_cb_window_id)),
    builtin(b"window_index", BuiltinCallback::String(format_cb_window_index)),
    builtin(b"window_last_flag", BuiltinCallback::String(format_cb_window_last_flag)),
    builtin(b"window_layout", BuiltinCallback::String(format_cb_window_layout)),
    builtin(b"window_linked", BuiltinCallback::String(format_cb_window_linked)),
    builtin(b"window_linked_sessions", BuiltinCallback::String(format_cb_window_linked_sessions)),
    builtin(b"window_linked_sessions_list", BuiltinCallback::String(format_cb_window_linked_sessions_list)),
    builtin(b"window_manual_height", BuiltinCallback::String(format_cb_window_manual_height)),
    builtin(b"window_manual_width", BuiltinCallback::String(format_cb_window_manual_width)),
    builtin(b"window_marked_flag", BuiltinCallback::String(format_cb_window_marked_flag)),
    builtin(b"window_modal_pane", BuiltinCallback::String(format_cb_window_modal_pane)),
    builtin(b"window_name", BuiltinCallback::String(format_cb_window_name)),
    builtin(b"window_offset_x", BuiltinCallback::String(format_cb_window_offset_x)),
    builtin(b"window_offset_y", BuiltinCallback::String(format_cb_window_offset_y)),
    builtin(b"window_panes", BuiltinCallback::String(format_cb_window_panes)),
    builtin(b"window_raw_flags", BuiltinCallback::String(format_cb_window_raw_flags)),
    builtin(b"window_silence_flag", BuiltinCallback::String(format_cb_window_silence_flag)),
    builtin(b"window_stack_index", BuiltinCallback::String(format_cb_window_stack_index)),
    builtin(b"window_start_flag", BuiltinCallback::String(format_cb_window_start_flag)),
    builtin(b"window_visible_layout", BuiltinCallback::String(format_cb_window_visible_layout)),
    builtin(b"window_width", BuiltinCallback::String(format_cb_window_width)),
    builtin(b"window_zoomed_flag", BuiltinCallback::String(format_cb_window_zoomed_flag)),
    builtin(b"wrap_flag", BuiltinCallback::String(format_cb_wrap_flag)),
];
/// The builtin row for `key`, compared by raw bytes the way `strcmp` and
/// `bsearch` compared them.
/// Port of `format_table_get()`; returns `None` for keys absent from the sorted builtin table.
pub(crate) fn format_table_get(key: &[u8]) -> Option<BuiltinEntry> {
    FORMAT_TABLE
        .binary_search_by(|entry| {
            entry
                .key
                .cmp(key)
        })
        .ok()
        .map(|at| FORMAT_TABLE[at])
}

/// Test hook other contexts' tests use instead of naming the module-private `format_cb_*` producers.
#[cfg(test)]
pub mod test_hooks {
    use super::{BuiltinCallback, format_table_get};
    use crate::format_entry::StringCallback;

    /// The string producer the builtin table holds for `key`. Each row names its producer after its key
    /// (`cursor_x` holds `format_cb_cursor_x`), so a test calls the same function it would call by name.
    ///
    /// # Panics
    /// Panics if `key` is not a string builtin.
    pub fn string_builtin(key: &[u8]) -> StringCallback {
        let Some(entry) = format_table_get(key) else {
            panic!("no builtin {:?}", bstr::BStr::new(key));
        };
        let BuiltinCallback::String(callback) = entry.callback else {
            panic!("builtin {:?} is a timestamp", bstr::BStr::new(key));
        };
        callback
    }
}

#[cfg(test)]
mod tests {
    mod absent_targets {
        use bstr::ByteSlice;

        use super::super::FORMAT_TABLE;
        use crate::test_fixtures::FormatFixture;

        /// Given no target objects or mouse event, when target builtins run, then no value is produced.
        #[test]
        fn target_builtins_remain_absent_without_objects() {
            // Given
            let fixture = FormatFixture::new();
            let mut tree = fixture.tree();
            let keys: &[&[u8]] = &[
                b"window_bigger",
                b"window_offset_x",
                b"window_offset_y",
                b"client_prefix",
                b"client_uid",
                b"client_user",
                b"pane_current_command",
                b"pane_current_path",
                b"pane_fg",
                b"pane_bg",
                b"pane_flags",
                b"pane_at_top",
                b"pane_at_bottom",
                b"pane_command_duration",
                b"pane_index",
                b"pane_marked",
                b"pane_marked_set",
                b"pane_unzoomed_height",
                b"pane_unzoomed_width",
                b"pane_z",
                b"session_marked",
                b"window_layout",
                b"window_visible_layout",
                b"window_flags",
                b"window_linked",
                b"window_linked_sessions",
                b"window_marked_flag",
                b"window_raw_flags",
                b"mouse_word",
                b"mouse_hyperlink",
                b"mouse_line",
                b"mouse_pane",
                b"mouse_status_range",
                b"mouse_x",
                b"mouse_y",
                b"pane_private_modes",
                b"pane_key_mode",
                b"pane_path",
                b"pane_tabs",
                b"pane_title",
                b"pane_pb_state",
                b"pane_pb_progress",
                b"cursor_character",
                b"cursor_shape",
                b"cursor_colour",
                b"history_all_bytes",
            ];
            for &key in keys {
                // When
                let entry = FORMAT_TABLE
                    .iter()
                    .find(|entry| entry.key == key)
                    .expect("known builtin");
                let value = entry
                    .callback
                    .produce(&mut tree);
                // Then
                assert_eq!(value, None, "builtin {:?}", key.as_bstr());
            }
        }
    }

    mod log {
        //! Message shapes and allocation failure of [`super::super::format_log`].
        //!
        //! The helper replaced a C varargs `xvasprintf`, so the checks are whether the
        //! builder emits the same bytes, whether a disabled log skips the builder, and
        //! whether a refused reservation ends the process the way `fatal` did.

        use core::cell::Cell;

        use soma_kernel::error::bytes::{ByteWriter, build_bytes};
        use soma_platform::bytes::built_bytes;
        use soma_platform::log::logger::log_get_level;
        use soma_text::c_string::c_string_bytes;

        use super::super::append_fixed_float;
        use crate::expander::{ExpandFlags, Expander};
        use crate::format_tree::{FormatFlags, FormatTree};
        use crate::jobs::cache_identity::FormatTag;
        use crate::test_fixtures::FormatFixture;

        fn built(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
            let message = build_bytes(build);
            c_string_bytes(&message).to_vec()
        }

        fn with_expand_state(flags: FormatFlags, body: impl FnOnce(&mut Expander<'_, '_>)) {
            let fixture = FormatFixture::new();
            let mut tree = FormatTree::new_no_jobs(fixture.borrow(), None, None, FormatTag::None, flags);
            body(&mut Expander::new(&mut tree, ExpandFlags::empty()));
        }

        /// `format_log1` evaluated its arguments and then returned without formatting
        /// them. The closure must not run either, including side effects.
        #[test]
        fn logging_disabled_does_not_run_the_builder() {
            assert_eq!(log_get_level(), 0, "another test left logging enabled");
            let called = Cell::new(false);
            with_expand_state(FormatFlags::empty(), |expander| {
                expander.log(b"format_log", |_| called.set(true));
            });
            assert!(!called.get(), "a disabled log still ran the message builder");
        }

        #[test]
        fn verbose_flag_runs_the_builder_without_a_cmdq_item() {
            let called = Cell::new(false);
            with_expand_state(FormatFlags::VERBOSE, |expander| {
                expander.log(b"format_log", |message| {
                    called.set(true);
                    message.bytes(b"hi");
                });
            });
            assert!(called.get(), "verbose logging must still assemble the message");
        }

        #[test]
        fn raw_bytes_and_first_nul_match_c() {
            let value = b"caf\xe9 \xff";
            let native = built(|writer| {
                writer.bytes(b"format '");
                writer.bytes(value);
                writer.bytes(b"' found: ");
                writer.bytes(value);
            });
            assert_eq!(native, b"format 'caf\xe9 \xff' found: caf\xe9 \xff");

            let terminated = built_bytes(|writer| {
                writer.bytes(b"head");
                writer.narrow_char(0);
                writer.bytes(b"tail");
            });
            assert_eq!(terminated.as_slice(), b"head");
        }

        #[test]
        fn literal_percent_numeric_and_precision_match_c() {
            let id = 7u32;
            let idx = -1i32;
            let limit = -3;
            let n: usize = 4;
            let ch = i32::from(b'H');
            let text = "host";
            let spaces = "          ";

            let percent = built(|writer| write!(writer, "pane loop: %{id}"));
            assert_eq!(percent, b"pane loop: %7");

            let unsigned = built(|writer| {
                write!(writer, "window loop: {} @{}", idx as u32, id);
            });
            assert_eq!(unsigned, b"window loop: 4294967295 @7");

            let signed = built(|writer| {
                write!(writer, "applied length limit {limit}: ");
                writer.bytes(text.as_bytes());
            });
            assert_eq!(signed, b"applied length limit -3: host");

            let size = built(|writer| write!(writer, "found #*{n}["));
            assert_eq!(size, b"found #*4[");

            let narrow = built(|writer| {
                writer.bytes(b"found #");
                writer.narrow_char(ch);
                writer.bytes(b": ");
                writer.bytes(text.as_bytes());
            });
            assert_eq!(narrow, b"found #H: host");

            let cases: &[(i32, &[u8])] = &[
                (0, b"#host"),
                (3, b"#   host"),
                (10, b"#          host"),
                (20, b"#          host"),
                (-1, b"#          host"),
            ];
            for &(precision, expected) in cases {
                let native = built(|writer| {
                    writer.bytes(b"#");
                    writer.bytes_precision(spaces.as_bytes(), precision);
                    writer.bytes(text.as_bytes());
                });
                assert_eq!(native, expected, "precision {precision}");
            }

            let key = "inner{key}";
            let precision_arg = built(|writer| {
                writer.bytes(b"found #{}: ");
                writer.bytes_precision(key.as_bytes(), n as i32);
            });
            assert_eq!(precision_arg, b"found #{}: inne");
        }

        /// Given IEEE edge classes and 512 generated finite values, when formatted, then frozen snprintf bytes agree.
        #[test]
        fn fixed_float_appender_matches_frozen_c_snprintf() {
            let edges: &[(f64, &[u8])] = &[
                (0.0, b"0.0"), (-0.0, b"-0.0"), (0.5, b"0.5"), (-0.5, b"-0.5"),
                (1.5, b"1.5"), (-1.5, b"-1.5"), (2.5, b"2.5"), (-2.5, b"-2.5"),
                (1.25, b"1.2"), (-1.25, b"-1.2"),
                (f64::from_bits(1), b"0.0"), (f64::from_bits(1 | (1 << 63)), b"-0.0"),
                (f64::from_bits(0x000f_ffff_ffff_ffff), b"0.0"),
                (f64::MIN_POSITIVE, b"0.0"), (f64::EPSILON, b"0.0"),
                (f64::MAX, b"179769313486231570814527423731704356798070567525844996598917476803157260780028538760589558632766878171540458953514382464234321326889464182768467546703537516986049910576551282076245490090389328944075868508455133942304583236903222948165808559332123348274797826204144723168738177180919299881250404026184124858368.0"),
                (f64::MIN, b"-179769313486231570814527423731704356798070567525844996598917476803157260780028538760589558632766878171540458953514382464234321326889464182768467546703537516986049910576551282076245490090389328944075868508455133942304583236903222948165808559332123348274797826204144723168738177180919299881250404026184124858368.0"),
                (f64::INFINITY, b"inf"), (f64::NEG_INFINITY, b"-inf"),
                (f64::from_bits(0x7ff8_0000_0000_0000), b"nan"),
                (f64::from_bits(0xfff8_0000_0000_0000), b"-nan"),
                (f64::from_bits(0x7ff0_0000_0000_0001), b"nan"),
                (f64::from_bits(0xfff0_0000_0000_0001), b"-nan"),
            ];

            for &(value, expected) in edges {
                let native = built(|writer| append_fixed_float(writer, 1, value));
                assert_eq!(native, expected, "value bits {:#018x}", value.to_bits());
            }
            let mut values: Vec<f64> = edges
                .iter()
                .map(|&(value, _)| value)
                .collect();

            let mut bits = 0x4d59_5df4_d0f3_3173u64;
            let mut random_finite = 0;
            while random_finite < 512 {
                // Wraps like C: this is an LCG, multiplied modulo 2^64.
                bits = bits
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let value = f64::from_bits(bits);
                if value.is_finite() {
                    values.push(value);
                    random_finite += 1;
                }
            }

            let mut digest = 0xcbf2_9ce4_8422_2325u64;
            for precision in [-100, -1, 0, 1, 2, 6, 100] {
                for &value in &values {
                    let native = built(|writer| {
                        append_fixed_float(writer, precision as u32, value);
                    });
                    for byte in (native.len() as u64)
                        .to_le_bytes()
                        .iter()
                        .chain(&native)
                    {
                        digest = (digest ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
                    }
                }
            }
            assert_eq!(values.len() * 7, 3_745);
            // FNV-1a over each little-endian u64 byte length followed by the C printf bytes.
            assert_eq!(digest, 0x216e_a55c_2755_44f9);
        }

        /// Given rounding ties and default precisions, when formatted, then the retired printf bytes remain.
        #[test]
        fn float_rounding_edges_match_frozen_c_snprintf() {
            let cases: &[(i32, f64, &[u8])] = &[
                (-100, 1.25, b"1.250000"), (-1, -1.25, b"-1.250000"),
                (0, 0.5, b"0"), (0, -0.5, b"-0"), (0, 1.5, b"2"), (0, -1.5, b"-2"),
                (0, 2.5, b"2"), (0, -2.5, b"-2"), (2, 1.25, b"1.25"), (6, -0.0, b"-0.000000"),
                (100, 0.5, b"0.5000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"),
            ];
            for &(precision, value, expected) in cases {
                let native = built(|writer| append_fixed_float(writer, precision as u32, value));
                assert_eq!(native, expected, "precision {precision}, value bits {:#018x}", value.to_bits());
            }
        }

        /// Given a verbose expansion, when logging a long message, then its builder runs to completion.
        #[test]
        fn verbose_logging_builds_the_complete_long_message() {
            // Given
            let text = vec![b'x'; 6181];
            let completed = Cell::new(false);
            // When
            with_expand_state(FormatFlags::VERBOSE, |expander| {
                expander.log(b"format_log", |message| {
                    message.bytes(&text);
                    completed.set(true);
                });
            });
            // Then
            assert!(completed.get(), "verbose logging skipped the builder");
        }
    }
}
