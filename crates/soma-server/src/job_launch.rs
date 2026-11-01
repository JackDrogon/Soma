use soma_config::options::option_owner::OptionOwner;
use soma_mux::environment::child_environment;
use soma_process::job::JobFlags;
use soma_process::job_launch::{JobLaunchFacts, JobSpec};

use super::server_borrow::ServerBorrow;

/// Reads child environment, optional shell and optional home after process admission.
/// Keep this preparation in the launch turn: home retains the root's existing lazy lookup.
pub(crate) fn snapshot(server: ServerBorrow<'_>, spec: &JobSpec<'_>) -> JobLaunchFacts {
    let clients = server.clients();
    let mux = server.mux();
    let formats = server.formats();
    let include_term = clients
        .config()
        .is_finished();
    let mut environment =
        child_environment(mux.globals(), mux.mux(), spec.session, include_term, formats.socket_path());
    if let Some(overrides) = spec.environment {
        environment.copy_from(overrides);
    }
    let configured_shell = if !spec
        .flags
        .contains(JobFlags::DEFAULTSHELL)
    {
        None
    } else {
        let owner = match spec.session {
            Some(session) => OptionOwner::Session(session),
            None => OptionOwner::GlobalSession,
        };
        Some(
            formats
                .options(owner)
                .string(b"default-shell"),
        )
    };
    let home = if spec
        .cwd
        .is_some()
    {
        clients
            .home()
            .get()
    } else {
        None
    };
    JobLaunchFacts::new(environment, configured_shell, home)
}

#[cfg(test)]
mod tests {
    use bstr::BString;
    use soma_kernel::environment::environment::Environment;
    use soma_process::job_launch::JobCommand;
    use soma_test_harness::local_runtime::run_local;

    use super::*;
    use crate::test_fixtures as S;

    /// Given no optional reads, snapshot skips shell/home and applies overrides after child identity.
    #[test]
    fn snapshot_skips_optional_facts_and_applies_overrides_last() {
        run_local(|| async {
            let fixture = S::ServerFixture::new();
            {
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                globals
                    .global_environment()
                    .borrow_mut()
                    .set(b"TERM", b"inherited", false);
                let _options = globals
                    .global_session_options()
                    .borrow_mut();
                let mut overrides = Environment::default();
                overrides.set(b"TMUX", b"override-\xff", false);
                let spec = JobSpec {
                    environment: Some(&overrides),
                    ..JobSpec::new(JobCommand::Shell(b"exit 0"))
                };
                let facts = snapshot(fixture.borrow(), &spec);
                assert!(
                    facts
                        .configured_shell
                        .is_none()
                );
                assert!(
                    facts
                        .home
                        .is_none()
                );
                assert_eq!(
                    facts
                        .environment
                        .find(b"TERM")
                        .unwrap()
                        .value(),
                    Some(BString::from(b"inherited"))
                );
                assert_eq!(
                    facts
                        .environment
                        .find(b"TMUX")
                        .unwrap()
                        .value(),
                    Some(BString::from(b"override-\xff"))
                );
                assert!(
                    facts
                        .environment
                        .find(b"TERM_PROGRAM")
                        .is_none()
                );
            }
        })
        .expect("job runtime");
    }

    /// Given session/global shell defaults and cwd, snapshot selects the owner and keeps unvalidated bytes.
    #[test]
    fn snapshot_selects_shell_owner_and_reads_home_only_for_cwd() {
        use soma_config::options;
        run_local(|| async {
            let fixture = S::ServerFixture::new();
            {
                let mux = fixture
                    .borrow()
                    .mux();
                let globals = mux.globals();
                let definition = options::option_def::OptionDef::find(b"default-shell").unwrap();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_default(definition, None);
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"default-shell", b"global-\xfe", false);
                let session = S::session(fixture.borrow(), b"job-launch");
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .options_mut()
                        .set_string(b"default-shell", b"session-\xff", false);
                });
                let mut spec = JobSpec {
                    flags: JobFlags::DEFAULTSHELL,
                    ..JobSpec::new(JobCommand::Shell(b"exit 0"))
                };
                let global = snapshot(fixture.borrow(), &spec);
                assert_eq!(global.configured_shell, Some(BString::from(b"global-\xfe")));
                assert!(
                    global
                        .home
                        .is_none()
                );
                spec.session = Some(session);
                spec.cwd = Some(b"/");
                let local = snapshot(fixture.borrow(), &spec);
                assert_eq!(local.configured_shell, Some(BString::from(b"session-\xff")));
                assert_eq!(
                    local.home,
                    fixture
                        .borrow()
                        .clients()
                        .home()
                        .get()
                );
            }
        })
        .expect("job runtime");
    }
}
