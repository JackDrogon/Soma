use soma_kernel::environment::environment::Environment;
use soma_platform::fnmatch;

use crate::options::option_entry::OptionEntry;

/// Option name for the variable-name patterns copied from a client into a session environment.
pub const UPDATE_ENVIRONMENT: &[u8] = b"update-environment";

/// Updates selected variables from a client, clearing patterns that have no match.
/// A missing option leaves the target unchanged.
pub fn update_environment(target: &mut Environment, entry: Option<&OptionEntry>, source: &Environment) {
    let Some(entry) = entry else {
        return;
    };
    for item in entry.array_items() {
        let pattern = item.string();
        let mut found = false;
        for variable in source.entries() {
            let name = variable.name();
            if fnmatch::matches(&pattern, name, false) {
                let value = variable.value();
                match value {
                    Some(value) => target.set(name, value, false),
                    // Fixed C formatted a cleared source with `%s`; Linux prints this.
                    None => target.set(name, b"(null)", false),
                }
                found = true;
            }
        }
        if !found {
            target.clear(&pattern);
        }
    }
}

#[cfg(test)]
mod tests {
    use bstr::BString;
    use soma_kernel::environment::environment::Environment;

    use super::{UPDATE_ENVIRONMENT, update_environment};

    fn value(bytes: &[u8]) -> Option<BString> {
        Some(BString::from(bytes))
    }

    fn listed(env: &Environment) -> Vec<(Vec<u8>, Option<BString>, bool)> {
        env.entries()
            .map(|entry| {
                (
                    entry
                        .name()
                        .to_vec(),
                    entry.value(),
                    entry.is_hidden(),
                )
            })
            .collect()
    }

    #[test]
    fn update_copies_matching_client_variables_and_clears_unmatched_patterns() {
        use crate::config_globals::ConfigGlobals;
        use crate::options::table::OPTIONS_TABLE;

        let globals = ConfigGlobals::new();
        let table = OPTIONS_TABLE
            .iter()
            .find(|entry| entry.name == "update-environment")
            .expect("update-environment is in the options table");
        {
            let mut options = globals
                .global_session_options()
                .borrow_mut();
            let update = options.set_default(table, None);
            update.array_clear();
            for (index, pattern) in ["0", "1", "2"]
                .iter()
                .zip(["DISPLAY", "SSH_*", "MISSING"])
            {
                assert!(
                    update
                        .array_set(index.as_bytes(), pattern.as_bytes(), false)
                        .is_ok()
                );
            }
        }

        let mut client = Environment::default();
        client.set(b"DISPLAY", b":0", false);
        client.set(b"SSH_AUTH_SOCK", b"/raw/\xfe", true);
        client.clear(b"SSH_AGENT_PID");
        client.set(b"OTHER", b"ignored", false);
        let mut session = Environment::default();
        session.set(b"DISPLAY", b"old", true);
        session.set(b"MISSING", b"stale", true);

        {
            let options = globals
                .global_session_options()
                .borrow();
            let entry = options.get_only(UPDATE_ENVIRONMENT);
            update_environment(&mut session, entry, &client);
        }

        assert_eq!(
            listed(&session),
            [
                (b"DISPLAY".to_vec(), value(b":0"), false),
                (b"MISSING".to_vec(), None, true),
                // Fixed C formatted a cleared source with `%s`; Linux prints "(null)".
                (b"SSH_AGENT_PID".to_vec(), value(b"(null)"), false),
                (b"SSH_AUTH_SOCK".to_vec(), value(b"/raw/\xfe"), false),
            ]
        );
    }
}
