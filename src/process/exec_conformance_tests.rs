use std::ffi::{CString, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use core::ffi::{c_char, c_int};

use crate::app::driver::{RoleDriver, run_role};
use crate::environment::{environ, environ_create, environ_free};
use crate::platform::libc_bindings::{getpid, setenv};
use crate::process::exec::{SearchErrorAction, classify_execvp_search_error};

use super::{
    ALLOCATOR_FAILURE, ForkAllocatorTrapGuard, exit_code, initialize_job_globals, make_executable,
    release_job_globals, run_raw_job, set_environment_entry,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExecSubjectKind {
    Candidate,
}

trait ExecConformanceSubject {
    const KIND: ExecSubjectKind;

    async unsafe fn run(
        driver: &mut RoleDriver,
        arguments: &[CString],
        environment: *mut environ,
        cwd: *const c_char,
    ) -> (Vec<u8>, c_int);
}

struct CandidateJob;

struct CurrentJobHarness {
    global_environment: *mut environ,
}

impl CurrentJobHarness {
    fn new() -> Self {
        Self {
            global_environment: unsafe { initialize_job_globals() },
        }
    }
}

impl Drop for CurrentJobHarness {
    fn drop(&mut self) {
        unsafe { release_job_globals(self.global_environment) };
    }
}

impl ExecConformanceSubject for CandidateJob {
    const KIND: ExecSubjectKind = ExecSubjectKind::Candidate;

    async unsafe fn run(
        driver: &mut RoleDriver,
        arguments: &[CString],
        environment: *mut environ,
        cwd: *const c_char,
    ) -> (Vec<u8>, c_int) {
        run_raw_job(driver, arguments, environment, cwd).await
    }
}

struct ExecFixture {
    root: PathBuf,
    cwd: PathBuf,
    caller_bin: PathBuf,
    selected_bin: PathBuf,
    denied_bin: PathBuf,
}

impl ExecFixture {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("wp2d-exec-conformance-{}", unsafe { getpid() }));
        let cwd = root.join("cwd");
        let caller_bin = root.join("caller-bin");
        let selected_bin = root.join("selected-bin");
        let denied_bin = root.join("denied-bin");
        std::fs::create_dir(&root).expect("failed to create WP2d fixture root");
        for directory in [&cwd, &caller_bin, &selected_bin, &denied_bin] {
            std::fs::create_dir(directory).expect("failed to create WP2d fixture directory");
        }
        std::fs::create_dir(cwd.join("relative-bin"))
            .expect("failed to create relative PATH fixture directory");
        Self {
            root,
            cwd,
            caller_bin,
            selected_bin,
            denied_bin,
        }
    }

    fn cstring(path: &Path) -> CString {
        CString::new(path.as_os_str().as_bytes()).expect("fixture path contains NUL")
    }

    fn install(&self, directory: &Path, name: &[u8], body: &[u8], mode: u32) -> PathBuf {
        let path = directory.join(OsString::from_vec(name.to_vec()));
        make_executable(&path, body, mode);
        path
    }

    unsafe fn environment(&self, path: Option<&[u8]>, entries: &[(&[u8], &[u8])]) -> *mut environ {
        let environment = environ_create();
        if let Some(path) = path {
            set_environment_entry(environment, b"PATH", Some(path), 0);
        }
        for (name, value) in entries {
            set_environment_entry(environment, name, Some(value), 0);
        }
        environment
    }
}

impl Drop for ExecFixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).expect("failed to remove WP2d fixture root");
    }
}

struct ConformanceEvidence {
    subject: ExecSubjectKind,
    scenarios: usize,
}

// This adapter calls the actual product job path. Any failed assertion rejects
// the pinned API/version and its production preparation path.
pub(super) fn run_candidate_exec_conformance() {
    let _job_harness = CurrentJobHarness::new();
    let evidence = run_role(|| async {
        let mut driver = RoleDriver::start().expect("failed to start candidate job driver");
        let evidence = unsafe { run_exec_conformance::<CandidateJob>(&mut driver).await };
        driver
            .shutdown()
            .await
            .expect("candidate job driver shutdown failed");
        crate::runtime::backend::shutdown();
        evidence
    })
    .expect("failed to create candidate job runtime");
    assert_eq!(evidence.subject, ExecSubjectKind::Candidate);
    assert_eq!(evidence.scenarios, 8);
}

async unsafe fn run_exec_conformance<S: ExecConformanceSubject>(
    driver: &mut RoleDriver,
) -> ConformanceEvidence {
    let fixture = ExecFixture::new();
    let cwd = ExecFixture::cstring(&fixture.cwd);
    let selected_path = fixture.selected_bin.as_os_str().as_bytes();
    let caller_path = ExecFixture::cstring(&fixture.caller_bin);
    assert_eq!(setenv(c"PATH".as_ptr(), caller_path.as_ptr(), 1), 0);
    let _allocator_trap = ForkAllocatorTrapGuard::enable();
    let mut scenarios = 0;

    fixture.install(
        &fixture.caller_bin,
        b"path-choice",
        b"#!/bin/sh\nprintf caller-path",
        0o755,
    );
    fixture.install(
        &fixture.selected_bin,
        b"path-choice",
        b"#!/bin/sh\nprintf selected-path",
        0o755,
    );
    assert_exec::<S>(
        driver,
        &fixture,
        Some(selected_path),
        &cwd,
        &[b"path-choice"],
        b"selected-path",
        0,
        "selected PATH must override caller PATH",
    )
    .await;
    scenarios += 1;

    fixture.install(
        &fixture.cwd,
        b"empty-path-probe",
        b"#!/bin/sh\nprintf empty-path",
        0o755,
    );
    assert_exec::<S>(
        driver,
        &fixture,
        Some(b""),
        &cwd,
        &[b"empty-path-probe"],
        b"empty-path",
        0,
        "empty PATH must search the selected cwd",
    )
    .await;
    scenarios += 1;

    assert_exec::<S>(
        driver,
        &fixture,
        None,
        &cwd,
        &[b"sh", b"-c", b"printf unset-path"],
        b"unset-path",
        0,
        "unset PATH must use the fixed GNU default, not caller PATH",
    )
    .await;
    scenarios += 1;

    fixture.install(
        &fixture.cwd.join("relative-bin"),
        b"relative-probe",
        b"#!/bin/sh\nprintf relative-path",
        0o755,
    );
    assert_exec::<S>(
        driver,
        &fixture,
        Some(b"relative-bin"),
        &cwd,
        &[b"relative-probe"],
        b"relative-path",
        0,
        "relative PATH entries must be evaluated after chdir",
    )
    .await;
    scenarios += 1;

    fixture.install(
        &fixture.denied_bin,
        b"permission-probe",
        b"#!/bin/sh\nprintf denied-path",
        0o644,
    );
    fixture.install(
        &fixture.selected_bin,
        b"permission-probe",
        b"#!/bin/sh\nprintf eacces-continued",
        0o755,
    );
    let search_path = [
        fixture.denied_bin.as_os_str().as_bytes(),
        b":".as_slice(),
        fixture.selected_bin.as_os_str().as_bytes(),
    ]
    .concat();
    assert_exec::<S>(
        driver,
        &fixture,
        Some(&search_path),
        &cwd,
        &[b"permission-probe"],
        b"eacces-continued",
        0,
        "EACCES must continue to later PATH entries",
    )
    .await;
    scenarios += 1;

    assert_exec::<S>(
        driver,
        &fixture,
        Some(fixture.denied_bin.as_os_str().as_bytes()),
        &cwd,
        &[b"permission-probe"],
        b"",
        1,
        "final EACCES must remain an asynchronous child exit",
    )
    .await;
    scenarios += 1;

    let enoexec_path = fixture.install(
        &fixture.selected_bin,
        b"enoexec-probe",
        b"printf 'enoexec:%s' \"$1\"",
        0o755,
    );
    assert_exec::<S>(
        driver,
        &fixture,
        Some(selected_path),
        &cwd,
        &[b"enoexec-probe", b"raw-argv-\xff"],
        b"enoexec:raw-argv-\xff",
        0,
        "ENOEXEC must fall back to /bin/sh without changing raw argv",
    )
    .await;
    assert!(enoexec_path.is_file());
    scenarios += 1;

    let raw_name = b"raw-argv0-\xff";
    let raw_executable = fixture
        .selected_bin
        .join(OsString::from_vec(raw_name.to_vec()));
    std::os::unix::fs::symlink("/bin/sh", &raw_executable)
        .expect("failed to create raw argv0 self-exec fixture");
    let report = fixture.root.join("raw-exec.report");
    let report_bytes = report.as_os_str().as_bytes();
    let environment = fixture.environment(
        Some(selected_path),
        &[
            (b"SOMA_WP2D_EXEC_REPORT", report_bytes),
            (b"RAW_ENV", b"raw-env-\xfe"),
        ],
    );
    let arguments = [
        CString::new(raw_name.as_slice()).unwrap(),
        CString::new("-c").unwrap(),
        CString::new("printf '%s\\000%s\\000' \"$0\" \"$RAW_ENV\" > \"$SOMA_WP2D_EXEC_REPORT\"")
            .unwrap(),
    ];
    let (_output, status) = S::run(driver, &arguments, environment, cwd.as_ptr()).await;
    environ_free(environment);
    assert_eq!(exit_code(status), Some(0), "raw argv0 self-exec failed");
    assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
    assert_eq!(
        std::fs::read(report).expect("raw argv0 self-exec did not write its report"),
        [raw_name.as_slice(), b"\0", b"raw-env-\xfe", b"\0"].concat()
    );
    scenarios += 1;

    if S::KIND == ExecSubjectKind::Candidate {
        assert_frozen_execvp_edges::<S>(driver, &fixture, &cwd).await;
    }

    ConformanceEvidence {
        subject: S::KIND,
        scenarios,
    }
}

async unsafe fn assert_frozen_execvp_edges<S: ExecConformanceSubject>(
    driver: &mut RoleDriver,
    fixture: &ExecFixture,
    cwd: &CString,
) {
    assert_eq!(
        classify_execvp_search_error(nix::errno::Errno::EACCES as c_int),
        SearchErrorAction::ContinueAfterAccessDenied
    );
    for errno in [
        nix::errno::Errno::ENOENT as c_int,
        nix::errno::Errno::ESTALE as c_int,
        nix::errno::Errno::ENOTDIR as c_int,
        nix::errno::Errno::ENODEV as c_int,
        nix::errno::Errno::ETIMEDOUT as c_int,
    ] {
        assert_eq!(
            classify_execvp_search_error(errno),
            SearchErrorAction::Continue
        );
    }
    assert_eq!(
        classify_execvp_search_error(nix::errno::Errno::EIO as c_int),
        SearchErrorAction::Return
    );

    let not_directory = fixture.root.join("not-directory");
    std::fs::write(&not_directory, b"not a directory").unwrap();
    let enotdir_then_selected = [
        not_directory.as_os_str().as_bytes(),
        b":".as_slice(),
        fixture.selected_bin.as_os_str().as_bytes(),
    ]
    .concat();
    assert_exec::<S>(
        driver,
        fixture,
        Some(&enotdir_then_selected),
        cwd,
        &[b"path-choice"],
        b"selected-path",
        0,
        "ENOTDIR must continue to a later PATH entry",
    )
    .await;

    let overlong_then_selected = [
        vec![b'x'; 4096],
        b":".to_vec(),
        fixture.selected_bin.as_os_str().as_bytes().to_vec(),
    ]
    .concat();
    assert_exec::<S>(
        driver,
        fixture,
        Some(&overlong_then_selected),
        cwd,
        &[b"path-choice"],
        b"selected-path",
        0,
        "an overlong PATH entry must be skipped before a usable entry",
    )
    .await;
    assert_exec::<S>(
        driver,
        fixture,
        Some(b"/bin"),
        cwd,
        &[b""],
        b"",
        1,
        "an empty filename must fail asynchronously",
    )
    .await;
    let long_name = vec![b'n'; 256];
    assert_exec::<S>(
        driver,
        fixture,
        Some(b"/bin"),
        cwd,
        &[&long_name],
        b"",
        1,
        "a filename over NAME_MAX must fail asynchronously",
    )
    .await;
}

async unsafe fn assert_exec<S: ExecConformanceSubject>(
    driver: &mut RoleDriver,
    fixture: &ExecFixture,
    path: Option<&[u8]>,
    cwd: &CString,
    arguments: &[&[u8]],
    expected_output: &[u8],
    expected_exit: c_int,
    contract: &str,
) {
    let environment = fixture.environment(path, &[(b"RAW_ENV", b"raw-env-\xfe")]);
    let arguments = arguments
        .iter()
        .map(|argument| CString::new(*argument).expect("fixture argv contains NUL"))
        .collect::<Vec<_>>();
    let (output, status) = S::run(driver, &arguments, environment, cwd.as_ptr()).await;
    environ_free(environment);
    assert_eq!(exit_code(status), Some(expected_exit), "{contract}");
    assert_ne!(
        exit_code(status),
        Some(ALLOCATOR_FAILURE),
        "{contract}: child allocated, deallocated, or ran allocator-backed Drop"
    );
    assert_eq!(output, expected_output, "{contract}");
}
