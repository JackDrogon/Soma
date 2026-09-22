use std::path::Path;
use std::process::Command;

use crate::app::core::CoreState;
use crate::app::tmux::global_options;
use crate::config::options::{options_create, options_default, options_free, options_search};
use crate::terminal::screen::{screen, screen_free, screen_init};

use super::{input_ctx, input_free, input_ground, input_init, input_parse_screen, input_pending};

const CHILD_ENV: &str = "SOMA_WP8_PENDING_PARSER_CHILD";
const PRESERVE_TEST: &str =
    "terminal::input::pending_tests::pending_bytes_preserve_split_escape_osc_and_truncated_utf8";
const BORROW_TEST: &str =
    "terminal::input::pending_tests::capture_pending_borrows_the_parser_owned_prefix";

struct ParserFixture {
    context: *mut input_ctx,
    screen: screen,
    _core: Box<CoreState>,
}

impl ParserFixture {
    unsafe fn new() -> Self {
        assert!(unsafe { global_options.is_null() });
        unsafe {
            global_options = options_create(core::ptr::null_mut());
            let entry = options_search(c"extended-keys".as_ptr());
            assert!(!entry.is_null());
            assert!(!options_default(global_options, entry).is_null());
        }

        let mut screen = unsafe { core::mem::zeroed() };
        unsafe { screen_init(&mut screen, 80, 24, 0) };
        let core = Box::new(CoreState::new());
        let context = unsafe { parser(core.handle()) };
        Self {
            context,
            screen,
            _core: core,
        }
    }

    unsafe fn parse(&mut self, bytes: &[u8]) {
        unsafe {
            input_parse_screen(
                self.context,
                &mut self.screen,
                None,
                core::ptr::null_mut(),
                bytes.as_ptr(),
                bytes.len(),
            )
        };
    }
}

impl Drop for ParserFixture {
    fn drop(&mut self) {
        unsafe {
            input_free(self.context);
            screen_free(&mut self.screen);
            options_free(global_options);
            global_options = core::ptr::null_mut();
        }
    }
}

fn run_isolated(test: &str) -> bool {
    if std::env::var_os(CHILD_ENV).is_some() {
        return false;
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let status = Command::new("/usr/bin/timeout")
        .args([
            "--signal=TERM",
            "--kill-after=1s",
            "5s",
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
            CHILD_ENV,
            "1",
            "--chdir",
        ])
        .arg(root)
        .arg(executable)
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .status()
        .expect("failed to launch isolated pending-parser child");
    assert!(
        status.success(),
        "isolated pending-parser child failed: {status}"
    );
    true
}

unsafe fn parser(core: crate::app::core::CoreHandle) -> *mut input_ctx {
    input_init(
        core,
        core::ptr::null_mut(),
        core::ptr::null_mut(),
        core::ptr::null_mut(),
    )
}

unsafe fn pending(context: *mut input_ctx) -> Vec<u8> {
    input_pending(&*context).to_vec()
}

#[test]
fn pending_bytes_preserve_split_escape_osc_and_truncated_utf8() {
    if run_isolated(PRESERVE_TEST) {
        return;
    }
    let runtime = crate::runtime::build_current_thread().unwrap();
    let _entered = runtime.enter();

    {
        let mut fixture = unsafe { ParserFixture::new() };
        let context = fixture.context;
        unsafe { fixture.parse(b"\x1b") };
        assert_eq!(unsafe { pending(context) }, b"\x1b");
        unsafe { fixture.parse(b"[31") };
        assert_eq!(unsafe { pending(context) }, b"\x1b[31");
        unsafe { input_ground(context) };
        assert!(unsafe { pending(context) }.is_empty());
    }

    {
        let mut fixture = unsafe { ParserFixture::new() };
        let context = fixture.context;
        unsafe { fixture.parse(b"\x1b]0;") };
        unsafe { fixture.parse(b"split title") };
        assert_eq!(unsafe { pending(context) }, b"\x1b]0;split title");
        unsafe { input_ground(context) };
        assert!(unsafe { pending(context) }.is_empty());
    }

    let mut fixture = unsafe { ParserFixture::new() };
    let context = fixture.context;
    unsafe { fixture.parse(b"\xf0") };
    unsafe { fixture.parse(b"\x9f") };
    assert!(unsafe { pending(context) }.is_empty());
    assert_ne!(unsafe { (*context).utf8started }, 0);
    unsafe { input_ground(context) };
    assert!(unsafe { pending(context) }.is_empty());
}

#[test]
fn capture_pending_borrows_the_parser_owned_prefix() {
    if run_isolated(BORROW_TEST) {
        return;
    }
    let runtime = crate::runtime::build_current_thread().unwrap();
    let _entered = runtime.enter();
    let mut fixture = unsafe { ParserFixture::new() };
    let context = fixture.context;
    unsafe { fixture.parse(b"\x1b]52;c;truncated") };

    let first = unsafe { input_pending(&*context) };
    assert_eq!(first, b"\x1b]52;c;truncated");
    assert_eq!(first.as_ptr(), unsafe { input_pending(&*context) }.as_ptr());
}
