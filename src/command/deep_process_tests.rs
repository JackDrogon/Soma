// Shared only by the raw-tree and built-list regression modules.
fn run(test: &'static str, case: fn()) {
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
    let executable = std::env::current_exe().expect("unit-test executable");
    let output = std::process::Command::new("/usr/bin/timeout")
        .args(["--signal=TERM", "--kill-after=1s", "30s", "/usr/bin/prlimit", "--core=0:0", "--cpu=30:30", "--"])
        .arg(executable)
        .args(["--exact", filter, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, test)
        .env("LC_ALL", "C")
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp"))
        .output()
        .expect("launch bounded deep-stack child");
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
        String::from_utf8_lossy(&output.stdout).contains("test result: ok. 1 passed;"),
        "exact child filter must run one test"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("TRACE worker after"),
        "child must execute the worker branch"
    );
}
