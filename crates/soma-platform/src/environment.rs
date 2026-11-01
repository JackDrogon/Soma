use soma_kernel::environment::environment::Environment;

use crate::log::log_bytes::LogBytes;

/// Debug-logs every named variable that has a value as `<prefix>NAME=value`,
/// hidden ones included; the log escapes the raw bytes.
pub fn log_environment(environment: &Environment, prefix: &str) {
    for variable in environment.entries() {
        let Some(value) = variable.value() else {
            continue;
        };
        let name = variable.name();
        if name.is_empty() {
            continue;
        }
        crate::log_debug!("{prefix}{}={}", LogBytes::new(name), LogBytes::new(&value),);
    }
}
