use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use crate::app::driver::RoleDriver;
use crate::runtime::NativeEndpoint;

type EndpointEdit<'a> = &'a mut (dyn FnMut(&mut NativeEndpoint) + 'a);

/// Read fixture bytes through a real peer and the ordinary endpoint service, without routing owner callbacks.
pub(crate) async fn receive_input(
    driver: &mut RoleDriver,
    mut with_endpoint: impl FnMut(EndpointEdit<'_>),
    peer: &mut UnixStream,
    bytes: &[u8],
) {
    let mut expected_length = bytes.len();
    with_endpoint(&mut |endpoint| {
        expected_length += endpoint
            .ingress()
            .len()
    });
    peer.write_all(bytes)
        .expect("fixture input");
    with_endpoint(&mut |endpoint| {
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
    });
    for _ in 0..16 {
        let mut received = 0;
        with_endpoint(&mut |endpoint| {
            received = endpoint
                .ingress()
                .len()
        });
        if received == expected_length {
            return;
        }
        tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress())
            .await
            .expect("fixture endpoint made no progress")
            .expect("fixture endpoint progress");
        driver.dispatch_endpoint_turn(|_, source| {
            with_endpoint(&mut |endpoint| {
                if endpoint.is_source(source) {
                    let _ = endpoint.service();
                }
            });
        });
    }
    with_endpoint(&mut |endpoint| {
        assert_eq!(
            endpoint
                .ingress()
                .len(),
            expected_length,
            "fixture input was not read"
        );
    });
}

/// Completes one production terminal-input protocol step with command dispatch between prepare and drain.
pub(crate) fn terminal_input_next(
    core: &super::core::CoreState,
    client: crate::kernel::model_key::ClientKey,
) -> bool {
    let Some(step) = core
        .server_borrow()
        .with_terminal_input(client, |input| input.prepare())
    else {
        return false;
    };
    let (event, drain) = step.into_parts();
    if let Some(event) = event {
        let event = crate::client::from_terminal(event);
        let _ = crate::command::interaction::key_dispatch::server_client_handle_key(
            core.command_borrow(),
            client,
            event,
            None,
        );
    }
    core.server_borrow()
        .with_terminal_input(client, |input| input.finish(drain));
    true
}

/// An inactive switch continuation for fixtures that need an owner but no input policy.
pub(crate) fn inert_prompt_continuation() -> crate::ui::prompt::PromptContinuation {
    crate::ui::prompt::PromptContinuation::Switch(crate::ui::mode::id::ModeId::new(
        crate::kernel::model_key::PaneKey::from_parts(1, 1).expect("nonzero fixture generation"),
        crate::deadline::ModeInstance::new(1).expect("nonzero fixture instance"),
    ))
}

/// Continuation for bare-drop witnesses: dropping the input capture runs `on_release`, and the
/// `on_free` callback panics because only an explicit `Prompt::free` may run it.
pub(crate) fn prompt_release_witness(
    on_release: impl FnOnce() + 'static,
) -> crate::ui::prompt::PromptContinuation {
    let witness = ReleaseWitness(Some(Box::new(on_release)));
    crate::ui::prompt::PromptContinuation::Probe(crate::ui::prompt::continuation::probe::PromptProbe::new(
        Box::new(move |_, _, _, _| {
            let _ = &witness;
            crate::ui::prompt::PromptResult::PROMPT_CONTINUE
        }),
        Some(Box::new(|| panic!("bare prompt drop must not run on_free"))),
    ))
}

/// Runs its observation once, when the owning prompt capture is dropped.
struct ReleaseWitness(Option<Box<dyn FnOnce()>>);

impl Drop for ReleaseWitness {
    fn drop(&mut self) {
        if let Some(on_release) = self
            .0
            .take()
        {
            on_release();
        }
    }
}

/// Connects a client over `fd` the way the server adopts its starting client's socket, with the server's complete
/// presentation setup, so a test in any context can drive a real peer while only the driver holds the transport.
pub(crate) fn connect_client(
    core: &super::core::CoreState,
    driver: &mut super::driver::RoleDriver,
    fd: std::os::fd::OwnedFd,
) -> crate::kernel::model_key::ClientKey {
    super::role::server::adopt_client_socket(core, driver, fd)
}

/// A driver I/O owner constructed around an isolated production role root.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn io_state(owner: crate::app::CoreOwner) -> super::driver::IoState {
    super::driver::IoState::new(owner)
}

/// A private artifact directory; relative paths also fit the Unix socket pathname limit in pin trees.
pub(crate) fn new_run_root(case: &str) -> PathBuf {
    let root = crate::test_support::repo_root()
        .join("_ref/tmp")
        .join(format!("{case}-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("failed to create test artifact directory");
    root
}

/// Runs one test with its own process-global logger and locale, bounded by a child timeout.
pub(crate) fn run_child(root: &Path, child_env: &str, child_test: &str) -> Output {
    let mut child = Command::new("/usr/bin/timeout");
    child
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(std::env::current_exe().expect("missing current unit-test executable"))
        .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
        .env(child_env, "1")
        .env("LC_ALL", "C")
        .current_dir(root);
    child
        .output()
        .expect("failed to launch test child")
}

/// Reads the child logger's output, if it opened a log.
pub(crate) fn child_log(root: &Path, prefix: &str) -> String {
    let entries = std::fs::read_dir(root).expect("failed to inspect test artifact directory");
    let log = entries
        .map(|entry| {
            entry
                .expect("failed to inspect test artifact")
                .path()
        })
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix))
        });
    log.map(|path| std::fs::read_to_string(path).expect("failed to read child log"))
        .unwrap_or_default()
}

/// Checks the fatal text and the same seconds.microseconds prefix as other logger records.
pub(crate) fn assert_timestamped_fatal(log: &str, expected: &str) {
    let line = log
        .lines()
        .find(|line| line.ends_with(expected))
        .unwrap_or_else(|| panic!("no {expected:?} line in child log:\n{log}"));
    let (timestamp, text) = line
        .split_once(' ')
        .unwrap_or_else(|| panic!("fatal line has no timestamp: {line:?}"));
    let (seconds, microseconds) = timestamp
        .split_once('.')
        .unwrap_or_else(|| panic!("fatal timestamp is not seconds.microseconds: {line:?}"));
    assert!(
        !seconds.is_empty()
            && seconds
                .bytes()
                .all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no seconds: {line:?}"
    );
    assert!(
        microseconds.len() == 6
            && microseconds
                .bytes()
                .all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no six-digit microseconds: {line:?}"
    );
    assert_eq!(text, expected, "unexpected fatal text");
}
