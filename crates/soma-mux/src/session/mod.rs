/// Session identity, owned settings and ordered window links from tmux `session.c`.
pub mod session;
/// Named groups whose member sessions share window-link arrangements.
pub mod session_group;
/// Group membership and synchronization data steps over live models.
pub mod session_groups;
/// Registry-borrowed session liveness and relationship queries.
pub mod session_records;
/// Session creation, retention, selection and option-propagation data steps.
pub mod sessions;
