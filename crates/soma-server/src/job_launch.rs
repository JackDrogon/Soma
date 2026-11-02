use bstr::BString;
use soma_cell::geometry::Size;
use soma_config::options::option_owner::OptionOwner;
use soma_environ::environment::Environment;
use soma_id::model_key::SessionKey;
use soma_job::job::JobFlags;
use soma_mux::environment::child_environment;
use soma_platform::shell::checkshell;

use super::server_borrow::ServerBorrow;

/// A request to run a shell command as a job: tmux `job_run()` inputs other than callbacks.
/// The server resolves environment, shell and home from it before fork.
pub struct JobSpec<'a> {
    /// Raw command bytes for the shell's `-c` argument, truncated at the first NUL.
    pub command: &'a [u8],
    /// Overrides applied after the base child environment has been collected.
    pub environment: Option<&'a Environment>,
    /// Session supplying child environment and `default-shell`; `None` uses global settings.
    pub session: Option<SessionKey>,
    /// Requested working directory; the child falls back to home, then `/`.
    pub cwd: Option<&'a [u8]>,
    /// Shell selection, transport and shutdown-wait policies.
    pub flags: JobFlags,
    /// Terminal columns and rows for a `PTY` job; ignored otherwise.
    pub size: Size,
}

impl<'a> JobSpec<'a> {
    /// `command` with no extra environment, session or cwd, no flags and no terminal size.
    pub fn new(command: &'a [u8]) -> Self {
        Self {
            command,
            environment: None,
            session: None,
            cwd: None,
            flags: JobFlags::empty(),
            size: Size::default(),
        }
    }
}

/// What the server resolved for one job before fork.
pub(crate) struct JobFacts {
    /// The child's environment before PWD and SHELL are applied.
    pub(crate) environment: Environment,
    /// The shell that runs the command: a valid `default-shell` for `DEFAULTSHELL` jobs, otherwise `/bin/sh`.
    pub(crate) shell: BString,
    /// The home directory, sampled only when the job has a cwd to fall back from.
    pub(crate) home: Option<BString>,
}

/// Reads child environment, shell and optional home after process admission.
/// Keep this preparation in the launch turn: home retains the root's existing lazy lookup.
pub(crate) fn snapshot(server: ServerBorrow<'_>, spec: &JobSpec<'_>) -> JobFacts {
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
    // Upstream `job_run()`: an invalid `default-shell` falls back to `/bin/sh`, as does a job not asking for it.
    let shell = if spec
        .flags
        .contains(JobFlags::DEFAULTSHELL)
    {
        let owner = match spec.session {
            Some(session) => OptionOwner::Session(session),
            None => OptionOwner::GlobalSession,
        };
        let configured = formats
            .options(owner)
            .string(b"default-shell");
        if checkshell(&configured) {
            configured
        } else {
            BString::from(BIN_SH)
        }
    } else {
        BString::from(BIN_SH)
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
    JobFacts {
        environment,
        shell,
        home,
    }
}

/// tmux `_PATH_BSHELL`.
const BIN_SH: &[u8] = b"/bin/sh";

#[cfg(test)]
mod tests {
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
                    ..JobSpec::new(b"exit 0")
                };
                let facts = snapshot(fixture.borrow(), &spec);
                assert_eq!(facts.shell, BIN_SH);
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

    /// Sets the global and one session's `default-shell`, returning the session.
    fn shell_defaults(fixture: &S::ServerFixture, global: &[u8], session: &[u8]) -> SessionKey {
        use soma_config::options;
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
            .set_string(b"default-shell", global, false);
        let key = S::session(fixture.borrow(), b"job-launch");
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .unwrap()
                .options_mut()
                .set_string(b"default-shell", session, false);
        });
        key
    }

    /// Given session/global shell defaults and cwd, snapshot selects the owner and reads home only for cwd.
    #[test]
    fn snapshot_selects_shell_owner_and_reads_home_only_for_cwd() {
        run_local(|| async {
            let fixture = S::ServerFixture::new();
            let session = shell_defaults(&fixture, b"/bin/bash", b"/usr/bin/env");
            let mut spec = JobSpec {
                flags: JobFlags::DEFAULTSHELL,
                ..JobSpec::new(b"exit 0")
            };
            let global = snapshot(fixture.borrow(), &spec);
            assert_eq!(global.shell, "/bin/bash");
            assert!(
                global
                    .home
                    .is_none()
            );
            spec.session = Some(session);
            spec.cwd = Some(b"/");
            let local = snapshot(fixture.borrow(), &spec);
            assert_eq!(local.shell, "/usr/bin/env");
            assert_eq!(
                local.home,
                fixture
                    .borrow()
                    .clients()
                    .home()
                    .get()
            );
        })
        .expect("job runtime");
    }

    /// Given an unusable `default-shell`, snapshot falls back to `/bin/sh`; non-default-shell jobs ignore it.
    #[test]
    fn invalid_default_shell_falls_back_to_bin_sh() {
        run_local(|| async {
            let fixture = S::ServerFixture::new();
            let session = shell_defaults(&fixture, b"global-\xfe", b"/definitely-missing-job-run-shell");
            for (flags, session) in [
                (JobFlags::DEFAULTSHELL, None),
                (JobFlags::DEFAULTSHELL, Some(session)),
                (JobFlags::empty(), Some(session)),
            ] {
                let spec = JobSpec {
                    flags,
                    session,
                    ..JobSpec::new(b"exit 0")
                };
                assert_eq!(snapshot(fixture.borrow(), &spec).shell, BIN_SH, "session={session:?}");
            }
        })
        .expect("job runtime");
    }
}
