/// Retained server messages and serial numbers exposed by `show-messages`.
pub mod message_log;
/// Borrowed inputs for installing a client's status-line prompt.
pub mod prompt_spec;
/// Client status screens, temporary messages and status deadline dispatch.
pub mod status_line;
/// Live status and prompt rendering, input routing and timer orchestration.
pub mod view;
