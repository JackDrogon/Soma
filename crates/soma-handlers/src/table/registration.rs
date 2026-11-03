use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdAsync, CmdResult};
use soma_language::command::Command;
use soma_language::command_id::CommandId;

use crate::buffer::{load, save};
use crate::flow::run_shell::run_shell;
use crate::flow::{if_shell, source_file, wait_for};
use crate::pane::pipe::pipe;
use crate::pane::{respawn as pane_respawn, split};
use crate::prompt::{command, confirm};
use crate::window::respawn as window_respawn;

/// Selects handlers whose waits are owned by the command task's scope.
pub(crate) fn async_command(id: CommandId) -> Option<CmdAsync> {
    use crate::display::{menu, message};

    match id {
        CommandId::CommandPrompt => Some(command::COMMAND_PROMPT),
        CommandId::ConfirmBefore => Some(confirm::CONFIRM_BEFORE),
        CommandId::DisplayMessage => Some(message::DISPLAY_MESSAGE),
        CommandId::DisplayPopup => Some(menu::DISPLAY_POPUP),
        CommandId::IfShell => Some(if_shell::IF_SHELL),
        CommandId::LoadBuffer => Some(load::LOAD_BUFFER),
        CommandId::NewPane | CommandId::SplitWindow => Some(split::SPLIT_WINDOW),
        CommandId::PipePane => Some(pipe::PIPE_PANE),
        CommandId::RespawnPane => Some(pane_respawn::RESPAWN_PANE),
        CommandId::RespawnWindow => Some(window_respawn::RESPAWN_WINDOW),
        CommandId::RunShell => Some(run_shell::RUN_SHELL),
        CommandId::SaveBuffer | CommandId::ShowBuffer => Some(save::SAVE_BUFFER),
        CommandId::SourceFile => Some(source_file::SOURCE_FILE),
        CommandId::WaitFor => Some(wait_for::WAIT_FOR),
        _ => None,
    }
}

// Execution binds identities only; spelling, grammar and listing order belong to the language catalogue.
macro_rules! command_dispatch {
    ($($id:ident => $exec:path;)*) => {
        /// Invokes the handler bound to this identity after queue target resolution.
        #[allow(
            clippy::absolute_paths,
            reason = "each row names its handler by full path so the table reads as the handler file map"
        )]
        pub(crate) fn dispatch(id: CommandId, command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
            // Synthetic fixture specs exist only in test builds; every production spec is in the catalogue.
            if let Some(exec) = probe::handler(command.entry()) {
                return exec(command, ctx);
            }
            match id {
                $(CommandId::$id => $exec(command, ctx),)*
                CommandId::CommandPrompt => unreachable!("command-prompt is dispatched through its async binding"),
                CommandId::ConfirmBefore => unreachable!("confirm-before is dispatched through its async binding"),
                CommandId::DisplayMessage => unreachable!("display-message is dispatched through its async binding"),
                CommandId::DisplayPopup => unreachable!("display-popup is dispatched through its async binding"),
                CommandId::IfShell => unreachable!("if-shell is dispatched through its async binding"),
                CommandId::LoadBuffer => unreachable!("load-buffer is dispatched through its async binding"),
                CommandId::NewPane | CommandId::SplitWindow => unreachable!("split-window and new-pane are dispatched through their async binding"),
                CommandId::PipePane => unreachable!("pipe-pane is dispatched through its async binding"),
                CommandId::RespawnPane => unreachable!("respawn-pane is dispatched through its async binding"),
                CommandId::RespawnWindow => unreachable!("respawn-window is dispatched through its async binding"),
                CommandId::RunShell => unreachable!("run-shell is dispatched through its async binding"),
                CommandId::SaveBuffer | CommandId::ShowBuffer => unreachable!("save-buffer and show-buffer are dispatched through their async binding"),
                CommandId::SourceFile => unreachable!("source-file is dispatched through its async binding"),
                CommandId::WaitFor => unreachable!("wait-for is dispatched through its async binding"),
            }
        }
    };
}

command_dispatch! {
    AttachSession => crate::session::attach::CMD_ATTACH_SESSION_EXEC;
    BindKey => crate::key::bind::CMD_BIND_KEY_EXEC;
    BreakPane => crate::pane::break_out::CMD_BREAK_PANE_EXEC;
    CapturePane => crate::pane::capture::CMD_CAPTURE_PANE_EXEC;
    ChooseBuffer => crate::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    ChooseClient => crate::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    ChooseTree => crate::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    ClearHistory => crate::pane::capture::CMD_CAPTURE_PANE_EXEC;
    ClearPromptHistory => crate::prompt::history::CMD_SHOW_PROMPT_HISTORY_EXEC;
    ClockMode => crate::mode::copy::CMD_COPY_MODE_EXEC;
    CopyMode => crate::mode::copy::CMD_COPY_MODE_EXEC;
    CustomizeMode => crate::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    DeleteBuffer => crate::buffer::set::CMD_SET_BUFFER_EXEC;
    DetachClient => crate::client::detach::CMD_DETACH_CLIENT_EXEC;
    DisplayMenu => crate::display::menu::CMD_DISPLAY_MENU_EXEC;
    DisplayPanes => crate::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    FindWindow => crate::window::find::CMD_FIND_WINDOW_EXEC;
    HasSession => crate::session::new::CMD_NEW_SESSION_EXEC;
    JoinPane => crate::pane::join::CMD_JOIN_PANE_EXEC;
    KillPane => crate::pane::kill::CMD_KILL_PANE_EXEC;
    KillServer => crate::server::kill::CMD_KILL_SERVER_EXEC;
    KillSession => crate::session::kill::CMD_KILL_SESSION_EXEC;
    KillWindow => crate::window::kill::CMD_KILL_WINDOW_EXEC;
    LastPane => crate::pane::select::CMD_SELECT_PANE_EXEC;
    LastWindow => crate::window::select::CMD_SELECT_WINDOW_EXEC;
    LinkWindow => crate::window::r#move::CMD_MOVE_WINDOW_EXEC;
    ListBuffers => crate::buffer::list::CMD_LIST_BUFFERS_EXEC;
    ListClients => crate::client::list::CMD_LIST_CLIENTS_EXEC;
    ListCommands => crate::server::list_commands::CMD_LIST_COMMANDS_EXEC;
    ListKeys => crate::key::list::CMD_LIST_KEYS_EXEC;
    ListPanes => crate::pane::list::CMD_LIST_PANES_EXEC;
    ListSessions => crate::session::list::CMD_LIST_SESSIONS_EXEC;
    ListWindows => crate::window::list::CMD_LIST_WINDOWS_EXEC;
    LockClient => crate::client::lock::CMD_LOCK_SERVER_EXEC;
    LockServer => crate::client::lock::CMD_LOCK_SERVER_EXEC;
    LockSession => crate::client::lock::CMD_LOCK_SERVER_EXEC;
    MovePane => crate::pane::join::CMD_JOIN_PANE_EXEC;
    MoveWindow => crate::window::r#move::CMD_MOVE_WINDOW_EXEC;
    NewSession => crate::session::new::CMD_NEW_SESSION_EXEC;
    NewWindow => crate::window::new::CMD_NEW_WINDOW_EXEC;
    NextLayout => crate::window::layout::CMD_SELECT_LAYOUT_EXEC;
    NextWindow => crate::window::select::CMD_SELECT_WINDOW_EXEC;
    PasteBuffer => crate::buffer::paste::CMD_PASTE_BUFFER_EXEC;
    PreviousLayout => crate::window::layout::CMD_SELECT_LAYOUT_EXEC;
    PreviousWindow => crate::window::select::CMD_SELECT_WINDOW_EXEC;
    RefreshClient => crate::client::refresh::CMD_REFRESH_CLIENT_EXEC;
    RenameSession => crate::session::rename::CMD_RENAME_SESSION_EXEC;
    RenameWindow => crate::window::rename::CMD_RENAME_WINDOW_EXEC;
    ResizePane => crate::pane::resize::CMD_RESIZE_PANE_EXEC;
    ResizeWindow => crate::window::resize::CMD_RESIZE_WINDOW_EXEC;
    RotateWindow => crate::window::rotate::CMD_ROTATE_WINDOW_EXEC;
    SelectLayout => crate::window::layout::CMD_SELECT_LAYOUT_EXEC;
    SelectPane => crate::pane::select::CMD_SELECT_PANE_EXEC;
    SelectWindow => crate::window::select::CMD_SELECT_WINDOW_EXEC;
    SendKeys => crate::pane::send_keys::CMD_SEND_KEYS_EXEC;
    SendPrefix => crate::pane::send_keys::CMD_SEND_KEYS_EXEC;
    ServerAccess => crate::server::access::CMD_SERVER_ACCESS_EXEC;
    SetBuffer => crate::buffer::set::CMD_SET_BUFFER_EXEC;
    SetEnvironment => crate::environment::set::CMD_SET_ENVIRONMENT_EXEC;
    SetHook => crate::option::set::CMD_SET_OPTION_EXEC;
    SetOption => crate::option::set::CMD_SET_OPTION_EXEC;
    SetWindowOption => crate::option::set::CMD_SET_OPTION_EXEC;
    ShowEnvironment => crate::environment::show::CMD_SHOW_ENVIRONMENT_EXEC;
    ShowHooks => crate::option::show::CMD_SHOW_OPTIONS_EXEC;
    ShowMessages => crate::server::messages::CMD_SHOW_MESSAGES_EXEC;
    ShowOptions => crate::option::show::CMD_SHOW_OPTIONS_EXEC;
    ShowPromptHistory => crate::prompt::history::CMD_SHOW_PROMPT_HISTORY_EXEC;
    ShowWindowOptions => crate::option::show::CMD_SHOW_OPTIONS_EXEC;
    StartServer => crate::server::kill::CMD_KILL_SERVER_EXEC;
    SuspendClient => crate::client::detach::CMD_DETACH_CLIENT_EXEC;
    SwapPane => crate::pane::swap::CMD_SWAP_PANE_EXEC;
    SwapWindow => crate::window::swap::CMD_SWAP_WINDOW_EXEC;
    SwitchClient => crate::client::switch::CMD_SWITCH_CLIENT_EXEC;
    SwitchMode => crate::mode::choose_tree::CMD_CHOOSE_TREE_EXEC;
    UnbindKey => crate::key::unbind::CMD_UNBIND_KEY_EXEC;
    UnlinkWindow => crate::window::kill::CMD_KILL_WINDOW_EXEC;
}

/// Production specs all come from the catalogue, so no synthetic binding exists.
#[cfg(not(test))]
mod probe {
    use soma_command::queue::executor::CmdExec;
    use soma_language::command_spec::CommandSpec;

    /// Always `None`: production cannot bind a handler outside the identity table.
    pub(super) fn handler(_: &'static CommandSpec) -> Option<CmdExec> {
        None
    }
}

/// Tests inject their executor; catalogue dispatch never substitutes a synthetic spec.
#[cfg(test)]
mod probe {
    use soma_command::queue::executor::CmdExec;
    use soma_language::command_spec::CommandSpec;

    pub(super) fn handler(_: &'static CommandSpec) -> Option<CmdExec> {
        None
    }
}
