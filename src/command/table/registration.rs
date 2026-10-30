use crate::command::queue::CmdCtx;
use crate::kernel::error::Result;
use crate::kernel::queue_item::QueueFlow;
use crate::language::{Command, CommandId};

/// A handler binding kept outside the pure command metadata.
pub type CmdExec = fn(&Command, &mut CmdCtx<'_, '_>) -> CmdResult;

/// What a command handler gives back to the queue. Reporting a failure (tmux `cmdq_error`) is the handler's own
/// step; `Err` only fails the command (tmux `CMD_RETURN_ERROR`).
pub(crate) type CmdResult = Result<QueueFlow>;

// Execution binds identities only; spelling, grammar and listing order belong to the language catalogue.
macro_rules! command_dispatch {
    ($($id:ident => $exec:path;)*) => {
        /// Invokes the handler bound to this identity after queue target resolution.
        pub(crate) fn dispatch(id: CommandId, command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            // Synthetic fixture specs exist only in test builds; every production spec is in the catalogue.
            if let Some(exec) = probe::handler(command.entry()) {
                return exec(command, ctx);
            }
            match id { $(CommandId::$id => $exec(command, ctx),)* }
        }
    };
}

command_dispatch! {
    AttachSession => crate::command::session::attach::CMD_ATTACH_SESSION_EXEC;
    BindKey => crate::command::key::bind::CMD_BIND_KEY_EXEC;
    BreakPane => crate::command::pane::break_out::CMD_BREAK_PANE_EXEC;
    CapturePane => crate::command::pane::capture::CMD_CAPTURE_PANE_EXEC;
    ChooseBuffer => crate::command::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    ChooseClient => crate::command::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    ChooseTree => crate::command::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    ClearHistory => crate::command::pane::capture::CMD_CAPTURE_PANE_EXEC;
    ClearPromptHistory => crate::command::prompt::history::CMD_SHOW_PROMPT_HISTORY_EXEC;
    ClockMode => crate::command::mode::copy::CMD_COPY_MODE_EXEC;
    CommandPrompt => crate::command::prompt::command::CMD_COMMAND_PROMPT_EXEC;
    ConfirmBefore => crate::command::prompt::confirm::CMD_CONFIRM_BEFORE_EXEC;
    CopyMode => crate::command::mode::copy::CMD_COPY_MODE_EXEC;
    CustomizeMode => crate::command::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    DeleteBuffer => crate::command::buffer::set::CMD_SET_BUFFER_EXEC;
    DetachClient => crate::command::client::detach::CMD_DETACH_CLIENT_EXEC;
    DisplayMenu => crate::command::display::menu::CMD_DISPLAY_MENU_EXEC;
    DisplayMessage => crate::command::display::message::CMD_DISPLAY_MESSAGE_EXEC;
    DisplayPopup => crate::command::display::menu::CMD_DISPLAY_POPUP_EXEC;
    DisplayPanes => crate::command::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    FindWindow => crate::command::window::find::CMD_FIND_WINDOW_EXEC;
    HasSession => crate::command::session::new::CMD_NEW_SESSION_EXEC;
    IfShell => crate::command::flow::if_shell::CMD_IF_SHELL_EXEC;
    JoinPane => crate::command::pane::join::CMD_JOIN_PANE_EXEC;
    KillPane => crate::command::pane::kill::CMD_KILL_PANE_EXEC;
    KillServer => crate::command::server::kill::CMD_KILL_SERVER_EXEC;
    KillSession => crate::command::session::kill::CMD_KILL_SESSION_EXEC;
    KillWindow => crate::command::window::kill::CMD_KILL_WINDOW_EXEC;
    LastPane => crate::command::pane::select::CMD_SELECT_PANE_EXEC;
    LastWindow => crate::command::window::select::CMD_SELECT_WINDOW_EXEC;
    LinkWindow => crate::command::window::r#move::CMD_MOVE_WINDOW_EXEC;
    ListBuffers => crate::command::buffer::list::CMD_LIST_BUFFERS_EXEC;
    ListClients => crate::command::client::list::CMD_LIST_CLIENTS_EXEC;
    ListCommands => crate::command::server::list_commands::CMD_LIST_COMMANDS_EXEC;
    ListKeys => crate::command::key::list::CMD_LIST_KEYS_EXEC;
    ListPanes => crate::command::pane::list::CMD_LIST_PANES_EXEC;
    ListSessions => crate::command::session::list::CMD_LIST_SESSIONS_EXEC;
    ListWindows => crate::command::window::list::CMD_LIST_WINDOWS_EXEC;
    LoadBuffer => crate::command::buffer::load::CMD_LOAD_BUFFER_EXEC;
    LockClient => crate::command::client::lock::CMD_LOCK_SERVER_EXEC;
    LockServer => crate::command::client::lock::CMD_LOCK_SERVER_EXEC;
    LockSession => crate::command::client::lock::CMD_LOCK_SERVER_EXEC;
    MovePane => crate::command::pane::join::CMD_JOIN_PANE_EXEC;
    MoveWindow => crate::command::window::r#move::CMD_MOVE_WINDOW_EXEC;
    NewPane => crate::command::pane::split::CMD_SPLIT_WINDOW_EXEC;
    NewSession => crate::command::session::new::CMD_NEW_SESSION_EXEC;
    NewWindow => crate::command::window::new::CMD_NEW_WINDOW_EXEC;
    NextLayout => crate::command::window::layout::CMD_SELECT_LAYOUT_EXEC;
    NextWindow => crate::command::window::select::CMD_SELECT_WINDOW_EXEC;
    PasteBuffer => crate::command::buffer::paste::CMD_PASTE_BUFFER_EXEC;
    PipePane => crate::command::pane::pipe::CMD_PIPE_PANE_EXEC;
    PreviousLayout => crate::command::window::layout::CMD_SELECT_LAYOUT_EXEC;
    PreviousWindow => crate::command::window::select::CMD_SELECT_WINDOW_EXEC;
    RefreshClient => crate::command::client::refresh::CMD_REFRESH_CLIENT_EXEC;
    RenameSession => crate::command::session::rename::CMD_RENAME_SESSION_EXEC;
    RenameWindow => crate::command::window::rename::CMD_RENAME_WINDOW_EXEC;
    ResizePane => crate::command::pane::resize::CMD_RESIZE_PANE_EXEC;
    ResizeWindow => crate::command::window::resize::CMD_RESIZE_WINDOW_EXEC;
    RespawnPane => crate::command::pane::respawn::CMD_RESPAWN_PANE_EXEC;
    RespawnWindow => crate::command::window::respawn::CMD_RESPAWN_WINDOW_EXEC;
    RotateWindow => crate::command::window::rotate::CMD_ROTATE_WINDOW_EXEC;
    RunShell => crate::command::flow::run_shell::CMD_RUN_SHELL_EXEC;
    SaveBuffer => crate::command::buffer::save::CMD_SAVE_BUFFER_EXEC;
    SelectLayout => crate::command::window::layout::CMD_SELECT_LAYOUT_EXEC;
    SelectPane => crate::command::pane::select::CMD_SELECT_PANE_EXEC;
    SelectWindow => crate::command::window::select::CMD_SELECT_WINDOW_EXEC;
    SendKeys => crate::command::pane::send_keys::CMD_SEND_KEYS_EXEC;
    SendPrefix => crate::command::pane::send_keys::CMD_SEND_KEYS_EXEC;
    ServerAccess => crate::command::server::access::CMD_SERVER_ACCESS_EXEC;
    SetBuffer => crate::command::buffer::set::CMD_SET_BUFFER_EXEC;
    SetEnvironment => crate::command::environment::set::CMD_SET_ENVIRONMENT_EXEC;
    SetHook => crate::command::option::set::CMD_SET_OPTION_EXEC;
    SetOption => crate::command::option::set::CMD_SET_OPTION_EXEC;
    SetWindowOption => crate::command::option::set::CMD_SET_OPTION_EXEC;
    ShowBuffer => crate::command::buffer::save::CMD_SAVE_BUFFER_EXEC;
    ShowEnvironment => crate::command::environment::show::CMD_SHOW_ENVIRONMENT_EXEC;
    ShowHooks => crate::command::option::show::CMD_SHOW_OPTIONS_EXEC;
    ShowMessages => crate::command::server::messages::CMD_SHOW_MESSAGES_EXEC;
    ShowOptions => crate::command::option::show::CMD_SHOW_OPTIONS_EXEC;
    ShowPromptHistory => crate::command::prompt::history::CMD_SHOW_PROMPT_HISTORY_EXEC;
    ShowWindowOptions => crate::command::option::show::CMD_SHOW_OPTIONS_EXEC;
    SourceFile => crate::command::flow::source_file::CMD_SOURCE_FILE_EXEC;
    SplitWindow => crate::command::pane::split::CMD_SPLIT_WINDOW_EXEC;
    StartServer => crate::command::server::kill::CMD_KILL_SERVER_EXEC;
    SuspendClient => crate::command::client::detach::CMD_DETACH_CLIENT_EXEC;
    SwapPane => crate::command::pane::swap::CMD_SWAP_PANE_EXEC;
    SwapWindow => crate::command::window::swap::CMD_SWAP_WINDOW_EXEC;
    SwitchClient => crate::command::client::switch::CMD_SWITCH_CLIENT_EXEC;
    SwitchMode => crate::command::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    UnbindKey => crate::command::key::unbind::CMD_UNBIND_KEY_EXEC;
    UnlinkWindow => crate::command::window::kill::CMD_KILL_WINDOW_EXEC;
    WaitFor => crate::command::flow::wait_for::CMD_WAIT_FOR_EXEC;
}

/// Production specs all come from the catalogue, so no synthetic binding exists.
#[cfg(not(any(test, feature = "test-support")))]
mod probe {
    use super::CmdExec;
    use crate::language::CommandSpec;

    /// Always `None`: production cannot bind a handler outside the identity table.
    pub(super) fn handler(_: &'static CommandSpec) -> Option<CmdExec> {
        None
    }
}

/// Test fixtures bind their synthetic specs by address in `command::test_support`.
#[cfg(any(test, feature = "test-support"))]
mod probe {
    pub(super) use crate::command::test_support::synthetic::synthetic_handler as handler;
}
