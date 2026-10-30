use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

/// Finds the workspace lockfile above this package so fixtures resolve from the repository root.
pub fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| {
            dir.join("Cargo.lock")
                .is_file()
        })
        .expect("no Cargo.lock above the package manifest")
}

/// Runs the named test of the current test binary alone, in a fresh sandbox, and fails unless it passed.
///
/// For tests that change process-wide state (signal masks, the umask, the process group) or need the kernel's
/// view of a lone process: in-process they would leak that state into the tests running beside them. The child
/// sees `environment` set to `1` (the test runs its body only then), an empty private `/tmp`, and a read-only
/// root. A selector that runs no test is a failure, not a pass.
pub fn run_isolated_child(environment: &str, test: &str) {
    ChildTest::new(test)
        .sandboxed()
        .env(environment, "1")
        .run();
}

/// Executes a regression in a child process with a bounded worker stack.
///
/// `test` is the test's `module_path!()` plus its name; the child runs `case` on a 2 MiB thread, so a recursion that
/// the iterative tree walks were written to avoid would overflow there instead of passing on the runner's large stack.
pub fn run_deep_stack(test: &'static str, case: fn()) {
    const CHILD_ENV: &str = "SOMA_DEEP_STACK_CASE";
    if std::env::var_os(CHILD_ENV).as_deref() == Some(std::ffi::OsStr::new(test)) {
        std::thread::Builder::new()
            .name("deep-stack-worker".to_owned())
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                eprintln!("TRACE worker before case={test} stack=2097152");
                case();
                eprintln!("TRACE worker after case={test}");
            })
            .expect("spawn bounded-stack worker")
            .join()
            .expect("bounded-stack worker completes");
        return;
    }

    // libtest names omit the crate prefix that module_path! includes.
    let (_, filter) = test
        .split_once("::")
        .expect("test module path includes its crate");
    let child = ChildTest::new(filter)
        .no_core_dumps()
        .cpu_seconds(30)
        .timeout(Duration::from_secs(30));
    let child = child
        .env(CHILD_ENV, test)
        .env("LC_ALL", "C")
        .current_dir(repo_root().join("_ref/tmp"));
    let output = child.output();
    eprintln!(
        "TRACE child case={test} status={}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output
            .status
            .success(),
        "deep-stack child must succeed: {test}: {}",
        output.status
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("TRACE worker after"),
        "child must execute the worker branch"
    );
}

/// One test of the current test binary, re-run alone in a child process.
///
/// Tests use it when they need a process of their own: process-wide state (the logger, the locale, `TZ`, signal
/// masks, the umask), the kernel's view of a lone process, or a crash that must not take the runner down. The child
/// gets `--exact <test> --nocapture --test-threads=1`, so it runs the test body that the caller gates on an
/// environment variable. Every run is bounded by a time limit and must select exactly one test: a misspelt name
/// would otherwise run nothing and pass.
///
/// By default the child inherits the environment and working directory and runs directly; [`ChildTest::sandboxed`]
/// moves it into a private bwrap sandbox instead.
#[must_use]
pub struct ChildTest {
    test: String,
    sandboxed: bool,
    writable: Vec<PathBuf>,
    environment: Vec<(OsString, OsString)>,
    clear_environment: bool,
    directory: Option<PathBuf>,
    arg0: Option<OsString>,
    core_dumps: bool,
    cpu_seconds: Option<u32>,
    limit: Duration,
}

impl ChildTest {
    /// Selects `test` by its libtest name (the module path without the crate name).
    pub fn new(test: &str) -> Self {
        Self {
            test: test.to_owned(),
            sandboxed: false,
            writable: Vec::new(),
            environment: Vec::new(),
            clear_environment: false,
            directory: None,
            arg0: None,
            core_dumps: true,
            cpu_seconds: None,
            limit: Duration::from_secs(10),
        }
    }

    /// Runs the child in a fresh bwrap sandbox: read-only root, private `/tmp`, `/proc` and `/dev`, new session, no
    /// network, and only `PATH`, `PWD` and the variables set with [`ChildTest::env`]. It starts in the repository root
    /// unless [`ChildTest::current_dir`] names another directory (which stays read-only inside).
    pub fn sandboxed(mut self) -> Self {
        self.sandboxed = true;
        self
    }

    /// Lets the sandboxed child write `directory` (at the same path), for runs that leave artifacts to inspect.
    pub fn writable(mut self, directory: impl AsRef<Path>) -> Self {
        self.writable
            .push(
                directory
                    .as_ref()
                    .to_owned(),
            );
        self
    }

    /// Sets one environment variable of the child; the value may be any bytes.
    pub fn env(mut self, name: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.environment
            .push((
                name.as_ref()
                    .to_owned(),
                value
                    .as_ref()
                    .to_owned(),
            ));
        self
    }

    /// Starts the child with no inherited environment, only the variables set with [`ChildTest::env`].
    pub fn env_clear(mut self) -> Self {
        self.clear_environment = true;
        self
    }

    /// Starts the child in `directory`.
    pub fn current_dir(mut self, directory: impl AsRef<Path>) -> Self {
        self.directory = Some(
            directory
                .as_ref()
                .to_owned(),
        );
        self
    }

    /// Gives the test binary this `argv[0]`. Only a directly spawned child can take it, so it does not combine with
    /// [`ChildTest::sandboxed`], [`ChildTest::no_core_dumps`] or [`ChildTest::cpu_seconds`].
    pub fn arg0(mut self, arg0: impl AsRef<OsStr>) -> Self {
        self.arg0 = Some(
            arg0.as_ref()
                .to_owned(),
        );
        self
    }

    /// Forbids core dumps, for children that are expected to crash.
    pub fn no_core_dumps(mut self) -> Self {
        self.core_dumps = false;
        self
    }

    /// Limits the child's CPU time, for children that could spin.
    pub fn cpu_seconds(mut self, seconds: u32) -> Self {
        self.cpu_seconds = Some(seconds);
        self
    }

    /// Replaces the default 10 second wall-clock limit.
    pub fn timeout(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    /// Runs the child and returns its output once it has selected exactly one test, whatever its exit status: some
    /// callers expect a particular failure or read the files the child wrote.
    ///
    /// # Panics
    ///
    /// When the child cannot start, outlives the time limit, or does not run exactly one test.
    pub fn output(self) -> Output {
        let test = self
            .test
            .clone();
        let limit = self.limit;
        let mut command = self.command();
        // Like coreutils `timeout`, the child leads its own process group so a hung run is killed with everything
        // it started.
        command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("failed to launch test child {test}: {error}"));
        let output = wait_bounded(child, limit, &test);
        assert_one_test_ran(&test, &output.stdout, &output.stderr);
        output
    }

    /// Runs the child and fails unless it ran exactly one test and that test passed.
    pub fn run(self) {
        let test = self
            .test
            .clone();
        let output = self.output();
        assert!(
            output
                .status
                .success(),
            "test child {test} failed: {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// Builds the launcher chain: resource limits, then the sandbox, then the test binary itself.
    fn command(self) -> Command {
        let executable = std::env::current_exe().expect("missing test executable");
        let wrapped = self.sandboxed
            || !self.core_dumps
            || self
                .cpu_seconds
                .is_some();
        assert!(
            self.arg0
                .is_none()
                || !wrapped,
            "argv[0] reaches only a directly spawned test child, not one behind prlimit or bwrap"
        );
        assert!(
            self.sandboxed
                || self
                    .writable
                    .is_empty(),
            "writable directories only matter inside the sandbox"
        );

        // Step 1: the outermost program, with resource limits when asked for.
        let mut command = if self.core_dumps
            && self
                .cpu_seconds
                .is_none()
        {
            Command::new(if self.sandboxed {
                OsStr::new("/usr/bin/bwrap")
            } else {
                executable.as_os_str()
            })
        } else {
            let mut prlimit = Command::new("/usr/bin/prlimit");
            if !self.core_dumps {
                prlimit.arg("--core=0");
            }
            if let Some(seconds) = self.cpu_seconds {
                prlimit.arg(format!("--cpu={seconds}"));
            }
            prlimit.arg("--");
            prlimit.arg(if self.sandboxed {
                OsStr::new("/usr/bin/bwrap")
            } else {
                executable.as_os_str()
            });
            prlimit
        };

        // Step 2: the environment and directory, as sandbox arguments or on the command itself.
        if self.sandboxed {
            command.args([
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
            ]);
            for directory in &self.writable {
                command
                    .arg("--bind")
                    .arg(directory)
                    .arg(directory);
            }
            for (name, value) in &self.environment {
                command
                    .arg("--setenv")
                    .arg(name)
                    .arg(value);
            }
            command
                .arg("--chdir")
                .arg(
                    self.directory
                        .as_deref()
                        .unwrap_or(repo_root()),
                )
                .arg(&executable);
        } else {
            if self.clear_environment {
                command.env_clear();
            }
            command.envs(
                self.environment
                    .iter()
                    .map(|(name, value)| (name, value)),
            );
            if let Some(directory) = &self.directory {
                command.current_dir(directory);
            }
            if let Some(arg0) = &self.arg0 {
                command.arg0(arg0);
            }
        }

        // Step 3: the test selector.
        command.args(["--exact", &self.test, "--nocapture", "--test-threads=1"]);
        command
    }
}

/// Fails unless a re-run test binary's standard output shows it selected exactly one test.
///
/// libtest prints `running 1 test` only when the `--exact` filter matched; a misspelt name runs nothing and exits
/// successfully. Launchers that cannot use [`ChildTest`] (their launch is what they test) call this on what they
/// captured; a terminal transcript serves as `stdout`.
pub fn assert_one_test_ran(test: &str, stdout: &[u8], stderr: &[u8]) {
    let stdout = String::from_utf8_lossy(stdout);
    assert!(
        stdout.contains("running 1 test"),
        "test child {test} did not run exactly one test\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(stderr)
    );
}

/// Collects the child's output, killing its process group once `limit` has passed.
fn wait_bounded(mut child: Child, limit: Duration, test: &str) -> Output {
    let stdout = drain(
        child
            .stdout
            .take()
            .expect("piped stdout"),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .expect("piped stderr"),
    );
    let deadline = Instant::now() + limit;
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .expect("failed to poll test child")
        {
            break status;
        }
        if !timed_out && Instant::now() >= deadline {
            timed_out = true;
            let group = Pid::from_raw(i32::try_from(child.id()).expect("child pid fits pid_t"));
            // The group may already be gone between the poll and the signal; the next poll reaps the leader.
            let _ = killpg(group, Signal::SIGKILL);
        }
        thread::sleep(Duration::from_millis(5));
    };
    let output = Output {
        status,
        stdout: stdout
            .join()
            .expect("stdout reader panicked"),
        stderr: stderr
            .join()
            .expect("stderr reader panicked"),
    };
    assert!(
        !timed_out,
        "test child {test} outlived its {limit:?} limit and was killed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Reads a child pipe to its end on a thread of its own, so a full pipe never stalls the child.
fn drain(mut pipe: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes)
            .expect("failed to read test child output");
        bytes
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use rustix::process::{Resource, getrlimit};

    use super::{ChildTest, repo_root};

    /// Each test below is its own child: it runs its parent half unless this variable names it.
    const ROLE: &str = "SOMA_CHILD_TEST_ROLE";

    fn is_child(test: &str) -> bool {
        std::env::var_os(ROLE).is_some_and(|role| role == test)
    }

    /// Given byte-valued variables, a directory and a program name, when the child runs, then it sees all three.
    #[test]
    fn a_direct_child_sees_its_environment_directory_and_name() {
        const TEST: &str = "child_test::tests::a_direct_child_sees_its_environment_directory_and_name";
        if is_child(TEST) {
            assert_eq!(std::env::var_os("SOMA_CHILD_TEST_RAW").unwrap(), OsStr::from_bytes(b"value-\xff"));
            assert_eq!(std::env::current_dir().unwrap(), repo_root().join("crates"));
            assert_eq!(
                std::env::args_os()
                    .next()
                    .unwrap(),
                "soma-child-name"
            );
            assert!(std::env::var_os("PATH").is_none(), "a cleared environment keeps nothing");
            return;
        }
        ChildTest::new(TEST)
            .env_clear()
            .env(ROLE, TEST)
            .env("SOMA_CHILD_TEST_RAW", OsStr::from_bytes(b"value-\xff"))
            .current_dir(repo_root().join("crates"))
            .arg0("soma-child-name")
            .run();
    }

    /// Given a sandboxed child, when it runs, then it starts in the repository with only `PATH`, `PWD` and its
    /// variables.
    #[test]
    fn a_sandboxed_child_gets_only_path_and_its_variables() {
        const TEST: &str = "child_test::tests::a_sandboxed_child_gets_only_path_and_its_variables";
        if is_child(TEST) {
            let mut names: Vec<_> = std::env::vars_os()
                .map(|(name, _)| name)
                .collect();
            names.sort();
            // bwrap's `--chdir` exports `PWD`.
            assert_eq!(names, ["PATH", "PWD", ROLE, "SOMA_CHILD_TEST_WRITABLE"]);
            assert_eq!(std::env::current_dir().unwrap(), repo_root());
            assert_eq!(
                std::fs::read_dir("/tmp")
                    .unwrap()
                    .count(),
                0,
                "private /tmp starts empty"
            );
            assert!(std::fs::write(repo_root().join("probe"), b"").is_err(), "the root is read-only");
            let writable = std::env::var_os("SOMA_CHILD_TEST_WRITABLE").unwrap();
            std::fs::write(std::path::Path::new(&writable).join("written"), b"child").unwrap();
            return;
        }
        let writable = repo_root().join(format!("_ref/tmp/child-test-writable-{}", std::process::id()));
        std::fs::create_dir_all(&writable).unwrap();
        ChildTest::new(TEST)
            .sandboxed()
            .writable(&writable)
            .env(ROLE, TEST)
            .env("SOMA_CHILD_TEST_WRITABLE", &writable)
            .run();
        assert_eq!(std::fs::read(writable.join("written")).unwrap(), b"child");
        std::fs::remove_dir_all(&writable).unwrap();
    }

    /// Given limits on core dumps and CPU time, when the child runs, then both limits are in force.
    #[test]
    fn a_limited_child_runs_under_its_resource_limits() {
        const TEST: &str = "child_test::tests::a_limited_child_runs_under_its_resource_limits";
        if is_child(TEST) {
            assert_eq!(getrlimit(Resource::Core).current, Some(0));
            assert_eq!(getrlimit(Resource::Cpu).current, Some(7));
            return;
        }
        ChildTest::new(TEST)
            .env(ROLE, TEST)
            .no_core_dumps()
            .cpu_seconds(7)
            .run();
    }

    /// Given a child that fails on purpose, when the caller asks for its output, then it gets the failure back.
    #[test]
    fn output_returns_a_failing_child_to_the_caller() {
        const TEST: &str = "child_test::tests::output_returns_a_failing_child_to_the_caller";
        if is_child(TEST) {
            panic!("expected child failure");
        }
        let output = ChildTest::new(TEST)
            .env(ROLE, TEST)
            .output();
        assert!(
            !output
                .status
                .success()
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("expected child failure"));
    }

    /// Given a misspelt test name, when the child runs nothing, then the run fails instead of passing.
    #[test]
    #[should_panic(expected = "did not run exactly one test")]
    fn a_selector_that_runs_no_test_fails() {
        ChildTest::new("child_test::tests::no_such_test").run();
    }

    /// Given a child that hangs with a grandchild holding its output open, when the limit passes, then the whole
    /// group is killed and the run fails promptly.
    #[test]
    fn a_child_past_its_limit_is_killed_with_its_group() {
        const TEST: &str = "child_test::tests::a_child_past_its_limit_is_killed_with_its_group";
        if is_child(TEST) {
            // The shell leaves a background `sleep` that inherits stdout, so the parent's reader ends only if the
            // group dies.
            let started = std::process::Command::new("/bin/sh")
                .args(["-c", "/bin/sleep 30 &"])
                .stdin(Stdio::null())
                .status()
                .unwrap();
            assert!(started.success());
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        let started = Instant::now();
        let outcome = std::panic::catch_unwind(|| {
            ChildTest::new(TEST)
                .env(ROLE, TEST)
                .timeout(Duration::from_millis(500))
                .run();
        });
        let message = outcome.expect_err("a hung child must fail the run");
        let message = message
            .downcast_ref::<String>()
            .expect("panic message is formatted");
        assert!(message.contains("outlived its 500ms limit"), "{message}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the group was not killed: {:?}",
            started.elapsed()
        );
    }
}
