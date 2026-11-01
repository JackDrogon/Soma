/// Identity of a command spec in catalogue order, independent of its spelling or handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandId {
    /// Attaches a client to an existing session.
    AttachSession,
    /// Associates a key with commands in a key table.
    BindKey,
    /// Moves a pane into its own window or makes it floating.
    BreakPane,
    /// Copies pane contents into a buffer or command output.
    CapturePane,
    /// Opens the interactive paste-buffer chooser.
    ChooseBuffer,
    /// Opens the interactive connected-client chooser.
    ChooseClient,
    /// Opens the interactive session and window tree.
    ChooseTree,
    /// Discards a pane's scrollback history.
    ClearHistory,
    /// Discards saved interactive prompt entries.
    ClearPromptHistory,
    /// Displays a large clock in the target pane.
    ClockMode,
    /// Prompts for input used to construct commands.
    CommandPrompt,
    /// Requests confirmation before executing commands.
    ConfirmBefore,
    /// Enters the pane mode for navigating and copying screen contents.
    CopyMode,
    /// Opens the interactive editor for options and key bindings.
    CustomizeMode,
    /// Removes a stored paste buffer.
    DeleteBuffer,
    /// Disconnects clients from their attached sessions.
    DetachClient,
    /// Displays an interactive menu of command choices.
    DisplayMenu,
    /// Displays a message or prints expanded format values.
    DisplayMessage,
    /// Creates a floating pane through the compatibility popup command.
    DisplayPopup,
    /// Overlays pane numbers for interactive pane selection.
    DisplayPanes,
    /// Searches for windows by their names or contents.
    FindWindow,
    /// Checks for a matching session without creating one.
    HasSession,
    /// Selects commands according to a shell result or format condition.
    IfShell,
    /// Inserts an existing pane into another window.
    JoinPane,
    /// Destroys selected panes and their running programs.
    KillPane,
    /// Shuts down the server and its sessions.
    KillServer,
    /// Destroys selected sessions.
    KillSession,
    /// Destroys selected windows rather than merely unlinking them.
    KillWindow,
    /// Activates the previously active pane in a window.
    LastPane,
    /// Activates the previously active window in a session.
    LastWindow,
    /// Adds a session link to an existing window.
    LinkWindow,
    /// Lists stored paste buffers and their metadata.
    ListBuffers,
    /// Lists connected clients and their state.
    ListClients,
    /// Lists registered commands or their argument syntax.
    ListCommands,
    /// Lists commands bound to keys in key tables.
    ListKeys,
    /// Lists panes and their state within the selected scope.
    ListPanes,
    /// Lists sessions and their state.
    ListSessions,
    /// Lists windows and their state within the selected scope.
    ListWindows,
    /// Reads file contents into a paste buffer.
    LoadBuffer,
    /// Locks the target client's terminal.
    LockClient,
    /// Locks every client's terminal.
    LockServer,
    /// Locks the terminals of clients attached to the target session.
    LockSession,
    /// Moves an existing pane or changes a floating pane's position.
    MovePane,
    /// Relocates a window link between sessions or indexes.
    MoveWindow,
    /// Creates a floating pane rather than splitting a tiled pane.
    NewPane,
    /// Creates a session, optionally attaching the client.
    NewSession,
    /// Creates a window in the target session.
    NewWindow,
    /// Advances to the next preset pane arrangement.
    NextLayout,
    /// Activates the next window in session order.
    NextWindow,
    /// Sends stored buffer contents to a pane.
    PasteBuffer,
    /// Connects pane input or output to a shell command.
    PipePane,
    /// Moves to the previous preset pane arrangement.
    PreviousLayout,
    /// Activates the previous window in session order.
    PreviousWindow,
    /// Requests client refresh, resize or related display updates.
    RefreshClient,
    /// Changes a session's user-visible name.
    RenameSession,
    /// Changes a window's user-visible name.
    RenameWindow,
    /// Changes pane geometry or toggles pane zoom.
    ResizePane,
    /// Changes the target window's dimensions.
    ResizeWindow,
    /// Restarts the command running in a pane.
    RespawnPane,
    /// Restarts the panes belonging to a window.
    RespawnWindow,
    /// Cycles panes through the positions in their window.
    RotateWindow,
    /// Runs a shell command from the command queue.
    RunShell,
    /// Writes paste-buffer contents to a file.
    SaveBuffer,
    /// Applies a preset or serialized custom pane arrangement.
    SelectLayout,
    /// Changes the active or marked pane and related pane attributes.
    SelectPane,
    /// Activates a specified window in its session.
    SelectWindow,
    /// Sends key input to a pane or client, or dispatches a pane-mode command.
    SendKeys,
    /// Sends the configured prefix key to a pane's application.
    SendPrefix,
    /// Inspects or changes users' access to the server.
    ServerAccess,
    /// Creates or changes a stored paste buffer.
    SetBuffer,
    /// Sets or removes a server or session environment variable.
    SetEnvironment,
    /// Installs or removes commands associated with a hook.
    SetHook,
    /// Changes an option in server, session or pane scope.
    SetOption,
    /// Changes an option using window scope by default.
    SetWindowOption,
    /// Prints paste-buffer contents to command output.
    ShowBuffer,
    /// Prints server or session environment variables.
    ShowEnvironment,
    /// Lists installed hooks and their commands.
    ShowHooks,
    /// Prints recorded messages or server and client diagnostics.
    ShowMessages,
    /// Prints options in server, session or pane scope.
    ShowOptions,
    /// Prints saved interactive prompt entries.
    ShowPromptHistory,
    /// Prints options using window scope by default.
    ShowWindowOptions,
    /// Reads and executes commands from configuration files.
    SourceFile,
    /// Creates a pane by splitting the target pane's layout cell.
    SplitWindow,
    /// Ensures a server is running without creating a session.
    StartServer,
    /// Suspends an attached client while its session keeps running.
    SuspendClient,
    /// Exchanges two panes' positions.
    SwapPane,
    /// Exchanges two windows' session links.
    SwapWindow,
    /// Changes the session or target displayed by an attached client.
    SwitchClient,
    /// Changes the active pane mode.
    SwitchMode,
    /// Removes commands associated with keys in a key table.
    UnbindKey,
    /// Removes a session's window link without necessarily destroying the window.
    UnlinkWindow,
    /// Waits for, signals or locks named channels, or waits for matching events.
    WaitFor,
}
