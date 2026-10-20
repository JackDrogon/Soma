use crate::config::options::OptionEntry;
use crate::kernel::environment::Environment;
use crate::platform::fnmatch;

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
    use super::{UPDATE_ENVIRONMENT, update_environment};
    use crate::kernel::environment::Environment;
    use bstr::BString;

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
        use crate::app::role::server::tests::message::global_options_guard;
        use crate::config::options::{OPTIONS_TABLE, OptionOwner};

        let _guard = global_options_guard();
        let core = crate::app::core::test_support::test_core();
        let globals = core
            .mux_borrow()
            .globals();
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
            for (index, pattern) in [c"0", c"1", c"2"]
                .iter()
                .zip([c"DISPLAY", c"SSH_*", c"MISSING"])
            {
                assert!(
                    update
                        .array_set(index.to_bytes(), pattern.to_bytes(), false)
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

        core.options(OptionOwner::GlobalSession)
            .with_entry(UPDATE_ENVIRONMENT, |entry| {
                update_environment(&mut session, entry, &client);
            });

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
