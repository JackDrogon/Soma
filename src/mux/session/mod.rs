mod session;
mod session_group;
mod session_groups;
mod session_records;
mod sessions;

pub use session::{Session, SessionTime};
pub use session_group::SessionGroup;
pub use session_groups::SessionGroups;
pub use session_records::SessionRecords;
pub use sessions::SessionInit;
pub use sessions::{Sessions, WindowSelection, session_adjacent};

#[cfg(test)]
pub(crate) mod fixtures {
    pub(crate) use crate::mux::test_support::register_session;
}

#[cfg(test)]
pub(super) mod tests {
    pub(crate) use crate::mux::test_support::{RegisteredSession, insert_session};
}
