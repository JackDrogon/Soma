/// Editor launch and completion handling for pane, buffer and customize actions.
pub mod editor;
/// `respawn-pane` and `respawn-window` requests held until the old process has closed.
pub mod respawn_request;
/// Window and pane creation with command-supplied placement and process settings.
pub mod spawn_context;
