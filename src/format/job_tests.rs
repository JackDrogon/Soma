use super::{
    FormatJobState, OwnedFormatBytes, format_job, format_job_closed_for_key, format_shutdown_jobs,
    retire_format_job,
};
use crate::app::core::CoreState;
use crate::app::driver::{RoleDriver, run_role};
use crate::environment::{environ_create, environ_free};
use crate::mux::model::{FormatJobKey, FormatJobScope};
use crate::platform::libc_bindings::{__errno_location, ECHILD, WNOHANG, waitpid};
use crate::process::job::{JOB_NOWAIT, JobHandle, job, job_run};
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout};

const ACTIVE_SHUTDOWN_CHILD_ENV: &str = "SOMA_WP8_FORMAT_SHUTDOWN_CHILD";
const ACTIVE_SHUTDOWN_CHILD_TEST: &str =
    "format::job_tests::active_format_shutdown_fences_job_and_releases_owner_child";

fn insert_job(core: crate::app::core::CoreHandle, state: FormatJobState) -> FormatJobKey {
    let job = Box::new(format_job::for_test(core, state));
    let key = unsafe {
        match core.with_registry(|registry| {
            registry.try_insert_format_job(FormatJobScope::Role, 7, b"printf old".to_vec(), job)
        }) {
            Ok(key) => key,
            Err(_) => panic!("format job fixture insertion failed"),
        }
    };
    unsafe {
        core.with_registry(|registry| {
            registry
                .format_job_mut(key)
                .expect("inserted format job disappeared")
                .key = Some(key);
        });
    }
    key
}

fn fake_job_handle() -> JobHandle {
    JobHandle::new(std::ptr::dangling_mut::<job>())
}

fn run_isolated_child(environment: &str, test: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let executable = std::env::current_exe().expect("missing unit-test executable");
    let status = Command::new("/usr/bin/timeout")
        .args([
            "--signal=TERM",
            "--kill-after=2s",
            "10s",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
            "/",
            "/",
            "--tmpfs",
            "/tmp",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--clearenv",
            "--setenv",
            "PATH",
            "/bin:/usr/bin",
            "--setenv",
            environment,
            "1",
            "--chdir",
        ])
        .arg(root)
        .arg(executable)
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .status()
        .expect("failed to launch isolated format shutdown child");
    assert!(
        status.success(),
        "isolated format shutdown child failed: {status}"
    );
}

#[test]
fn forced_restart_waits_for_closed_and_requeues_latest_expansion() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let key = insert_job(core, FormatJobState::ClosingForRestart(fake_job_handle()));

    unsafe {
        core.with_registry(|registry| {
            registry
                .format_job_mut(key)
                .expect("format job disappeared before close")
                .expanded = OwnedFormatBytes::from_payload(b"printf newest");
        });
        assert!(!core.has_pending_format_start());

        format_job_closed_for_key(core, key);

        assert!(core.has_pending_format_start());
        core.with_registry(|registry| {
            let job = registry.format_job(key).expect("restart owner disappeared");
            assert!(matches!(job.state, FormatJobState::Queued(_)));
            assert_eq!(job.expanded.payload(), b"printf newest");
        });
    }
}

#[test]
fn retirement_detaches_index_before_stale_ticket_and_releases_owner_once() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let key = insert_job(core, FormatJobState::Idle);
    let request = unsafe {
        core.try_enqueue_format_start(key)
            .expect("format start fixture enqueue failed")
    };
    unsafe {
        core.with_registry(|registry| {
            registry
                .format_job_mut(key)
                .expect("format job disappeared before queue")
                .state = FormatJobState::Queued(request);
        });

        retire_format_job(core, key);

        core.with_registry(|registry| {
            assert!(
                registry
                    .format_job_key(FormatJobScope::Role, 7, b"printf old")
                    .is_none()
            );
            assert!(registry.format_job(key).is_none());
        });
        assert!(
            core.has_pending_format_start(),
            "stale tickets stay queued for cutoff accounting"
        );

        format_job_closed_for_key(core, key);
        core.with_registry(|registry| assert!(registry.format_job(key).is_none()));
    }
}

#[test]
fn active_retirement_keeps_owner_until_closed_then_releases_once() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let key = insert_job(core, FormatJobState::Retiring(Some(fake_job_handle())));

    unsafe {
        core.with_registry(|registry| registry.detach_format_job_index(key));
        core.with_registry(|registry| {
            assert!(
                registry
                    .format_job_key(FormatJobScope::Role, 7, b"printf old")
                    .is_none()
            );
            assert!(registry.format_job(key).is_some());
        });

        format_job_closed_for_key(core, key);
        core.with_registry(|registry| assert!(registry.format_job(key).is_none()));

        format_job_closed_for_key(core, key);
        core.with_registry(|registry| assert!(registry.format_job(key).is_none()));
    }
}

#[test]
fn shutdown_closed_callback_never_restarts_and_releases_owner() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let key = insert_job(core, FormatJobState::ClosingForRestart(fake_job_handle()));

    unsafe {
        core.begin_shutdown();
        format_job_closed_for_key(core, key);
        assert!(!core.has_pending_format_start());
        core.with_registry(|registry| {
            assert!(registry.format_job(key).is_none());
            assert_eq!(registry.format_job_keys_all().count(), 0);
        });
    }
}

#[test]
fn shutdown_removes_already_unindexed_retiring_owner() {
    let owner = Box::new(CoreState::new());
    let core = owner.handle();
    let key = insert_job(core, FormatJobState::Retiring(None));

    unsafe {
        core.with_registry(|registry| registry.detach_format_job_index(key));
        format_shutdown_jobs(core);
        core.with_registry(|registry| assert_eq!(registry.format_job_keys_all().count(), 0));
    }
}

#[test]
fn active_format_shutdown_fences_job_and_releases_owner() {
    run_isolated_child(ACTIVE_SHUTDOWN_CHILD_ENV, ACTIVE_SHUTDOWN_CHILD_TEST);
}

#[test]
fn active_format_shutdown_fences_job_and_releases_owner_child() {
    if std::env::var_os(ACTIVE_SHUTDOWN_CHILD_ENV).is_none() {
        return;
    }

    unsafe {
        let environment = environ_create();
        crate::app::tmux::global_environ = environment;
        crate::app::tmux::socket_path = c"/tmp/soma-format-job-test".as_ptr();
        crate::config::cfg::cfg_finished = 0;
        run_role(|| async {
            let mut driver = RoleDriver::start().expect("failed to start format shutdown driver");
            let core = driver.io_context().core_handle();
            let key = insert_job(core, FormatJobState::Idle);
            let owner = core.with_registry(|registry| {
                registry
                    .format_job_mut(key)
                    .expect("format owner disappeared") as *mut format_job
            });
            let process = job_run(
                &mut driver.io_context(),
                c"sleep 30".as_ptr(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(super::format_job_update),
                Some(super::format_job_complete),
                Some(super::format_job_closed),
                owner.cast(),
                JOB_NOWAIT,
                -1,
                -1,
            );
            assert!(!process.is_null(), "active format job did not start");
            let pid = (*process).pid;
            core.with_registry(|registry| {
                registry
                    .format_job_mut(key)
                    .expect("format owner disappeared before shutdown")
                    .state = FormatJobState::Running(JobHandle::new(process));
            });

            timeout(Duration::from_secs(3), driver.close_pending_owners())
                .await
                .expect("format owner shutdown exceeded test deadline")
                .expect("format owner shutdown failed");
            core.with_registry(|registry| {
                assert_eq!(registry.format_job_keys_all().count(), 0);
            });

            let reap_deadline = Instant::now() + Duration::from_secs(2);
            let mut status = 0;
            loop {
                let reaped = waitpid(pid, &raw mut status, WNOHANG);
                if reaped == pid || (reaped == -1 && *__errno_location() == ECHILD) {
                    break;
                }
                assert_eq!(reaped, 0, "format child reap failed");
                assert!(
                    Instant::now() < reap_deadline,
                    "format child did not exit after close"
                );
                sleep(Duration::from_millis(10)).await;
            }

            driver
                .shutdown()
                .await
                .expect("format shutdown driver failed");
            crate::runtime::backend::shutdown();
        })
        .expect("failed to create format shutdown runtime");
        crate::app::tmux::global_environ = std::ptr::null_mut();
        environ_free(environment);
    }
}
