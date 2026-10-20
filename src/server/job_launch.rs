use super::ServerBorrow;
use crate::config::options::OptionOwner;
use crate::mux::child_environment;
use crate::process::{JobFlags, JobLaunchFacts, JobSpec};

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
