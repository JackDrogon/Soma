/// Ordered raw-byte environment variables with hidden and explicitly cleared entries.
pub mod environment;
/// Borrowed views of environment names, values and child-export visibility.
pub mod environment_entry_view;

use environment::EnvironmentEntry;
