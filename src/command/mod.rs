/// Low 32 bits of a C assignment to `int`.
#[inline]
pub(crate) fn assign_i32(value: i64) -> i32 {
    value as i32
}

mod arg_string;
pub mod arguments;
pub mod cmd;
pub mod cmd_attach_session;
pub mod cmd_bind_key;
pub mod cmd_break_pane;
pub mod cmd_capture_pane;
pub mod cmd_choose_tree;
pub mod cmd_command_prompt;
pub mod cmd_confirm_before;
pub mod cmd_copy_mode;
pub mod cmd_detach_client;
pub mod cmd_display_menu;
pub mod cmd_display_message;
pub mod cmd_find;
pub mod cmd_find_window;
pub mod cmd_if_shell;
pub mod cmd_join_pane;
pub mod cmd_kill_pane;
pub mod cmd_kill_server;
pub mod cmd_kill_session;
pub mod cmd_kill_window;
pub mod cmd_list_buffers;
pub mod cmd_list_clients;
pub mod cmd_list_commands;
pub mod cmd_list_keys;
pub mod cmd_list_panes;
pub mod cmd_list_sessions;
pub mod cmd_list_windows;
pub mod cmd_load_buffer;
pub mod cmd_lock_server;
pub mod cmd_move_window;
pub mod cmd_new_session;
pub mod cmd_new_window;
pub mod cmd_paste_buffer;
pub mod cmd_pipe_pane;
pub mod cmd_queue;
pub mod cmd_refresh_client;
pub mod cmd_rename_session;
pub mod cmd_rename_window;
pub mod cmd_resize_pane;
pub mod cmd_resize_window;
pub mod cmd_respawn_pane;
pub mod cmd_respawn_window;
pub mod cmd_rotate_window;
pub mod cmd_run_shell;
pub mod cmd_save_buffer;
pub mod cmd_select_layout;
pub mod cmd_select_pane;
pub mod cmd_select_window;
pub mod cmd_send_keys;
pub mod cmd_server_access;
pub mod cmd_set_buffer;
pub mod cmd_set_environment;
pub mod cmd_set_option;
pub mod cmd_show_environment;
pub mod cmd_show_messages;
pub mod cmd_show_options;
pub mod cmd_show_prompt_history;
pub mod cmd_source_file;
pub mod cmd_split_window;
pub mod cmd_swap_pane;
pub mod cmd_swap_window;
pub mod cmd_switch_client;
pub mod cmd_unbind_key;
pub mod cmd_wait_for;
pub(crate) mod command_queues;
pub mod option_target;
pub(crate) mod parser;
pub(crate) mod target_finder;
pub(crate) mod wait_channels;

#[cfg(test)]
pub(crate) mod test_support {
    use crate::app::core::CoreState;
    use crate::config::options::{OPTIONS_TABLE, OptionScope};
    use crate::geometry::Size;
    use crate::mux::model::WindowKey;

    /// A registered window with the inherited defaults needed by production pane construction.
    pub(crate) fn window(core: &CoreState, size: Size) -> WindowKey {
        initialize_options(core);
        core.windows()
            .create_window(size.width, size.height, 0, 0)
    }

    /// Non-command defaults can be installed directly, without parsing while an option store is borrowed.
    pub(crate) fn initialize_options(core: &CoreState) {
        for definition in OPTIONS_TABLE {
            if definition
                .kind
                .is_command()
            {
                continue;
            }
            let options = if definition
                .scope
                .contains(OptionScope::SERVER)
            {
                core.global_options()
            } else if definition
                .scope
                .contains(OptionScope::SESSION)
            {
                core.global_session_options()
            } else {
                core.global_window_options()
            };
            options
                .borrow_mut()
                .set_default(core, definition);
        }
    }
}
