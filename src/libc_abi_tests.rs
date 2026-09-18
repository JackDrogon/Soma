#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

use crate::src::platform::libc_bindings::{
    __sighandler_t, bitstr_t, cc_t, cmsghdr, gid_t, glob_t, group, in6_addr, in_addr,
    intptr_t, iovec, msghdr, passwd, pollfd, regex_t, regmatch_t, sigaction, siginfo_t,
    sigset_t, size_t, sockaddr, sockaddr_in, sockaddr_in6, sockaddr_storage, sockaddr_un,
    socklen_t, speed_t, stat, tcflag_t, timespec, timeval, tm, ucred, uid_t, utsname,
    winsize, FILE, S_IFCHR, S_IFREG,
};
use std::fmt::Write as _;
use std::fs;
use std::mem::{align_of, offset_of, size_of};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);
const KILL_GRACE: Duration = Duration::from_millis(500);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

static NEXT_RUN_ID: AtomicU64 = AtomicU64::new(0);

struct ProbeDir {
    path: PathBuf,
}

impl ProbeDir {
    fn create() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
        fs::create_dir_all(&root).expect("failed to create _ref/tmp for the libc ABI probe");

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is before the Unix epoch")
            .as_nanos();
        let run_id = NEXT_RUN_ID.fetch_add(1, Ordering::Relaxed);
        let path = root.join(format!(
            "soma-libc-abi-{}-{timestamp}-{run_id}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("failed to create the owned libc ABI probe directory");

        Self { path }
    }
}

impl Drop for ProbeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_bounded(mut command: Command, description: &str) -> Output {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .unwrap_or_else(|error| panic!("failed to start {description}: {error}"));
    let deadline = Instant::now() + COMMAND_TIMEOUT;

    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                return child
                    .wait_with_output()
                    .unwrap_or_else(|error| panic!("failed to collect {description} output: {error}"));
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL_INTERVAL),
            Ok(None) => break,
            Err(error) => panic!("failed while waiting for {description}: {error}"),
        }
    }

    let _ = child.kill();
    let kill_deadline = Instant::now() + KILL_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let output = child.wait_with_output().unwrap_or_else(|error| {
                    panic!("failed to collect timed-out {description} output: {error}")
                });
                panic!(
                    "{description} exceeded {COMMAND_TIMEOUT:?}\nstdout:\n{}\nstderr:\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Ok(None) if Instant::now() < kill_deadline => thread::sleep(POLL_INTERVAL),
            Ok(None) => panic!("{description} did not exit within {KILL_GRACE:?} after kill"),
            Err(error) => panic!("failed to reap timed-out {description}: {error}"),
        }
    }
}

fn assert_success(output: &Output, description: &str) {
    assert!(
        output.status.success(),
        "{description} failed with {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

macro_rules! abi_line {
    ($output:ident, $name:literal, $type:ty $(, $field:ident)* $(,)?) => {{
        write!(
            &mut $output,
            "{} {} {}",
            $name,
            size_of::<$type>(),
            align_of::<$type>()
        )
        .unwrap();
        $(write!(&mut $output, " {}", offset_of!($type, $field)).unwrap();)*
        $output.push('\n');
    }};
}

fn rust_abi() -> String {
    let mut output = String::new();

    abi_line!(output, "timeval", timeval, tv_sec, tv_usec);
    abi_line!(output, "timespec", timespec, tv_sec, tv_nsec);
    abi_line!(
        output, "tm", tm, tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday,
        tm_isdst, tm_gmtoff, tm_zone,
    );
    abi_line!(
        output,
        "termios",
            crate::src::platform::libc_bindings::termios,
        c_iflag,
        c_oflag,
        c_cflag,
        c_lflag,
        c_line,
        c_cc,
        c2rust_unnamed,
        c2rust_unnamed_0,
    );
    abi_line!(output, "winsize", winsize, ws_row, ws_col, ws_xpixel, ws_ypixel);
    abi_line!(
        output,
        "stat",
        stat,
        st_dev,
        st_ino,
        st_nlink,
        st_mode,
        st_uid,
        st_gid,
        st_rdev,
        st_size,
        st_blksize,
        st_blocks,
        st_atim,
        st_mtim,
        st_ctim,
    );
    abi_line!(
        output, "passwd", passwd, pw_name, pw_passwd, pw_uid, pw_gid, pw_gecos, pw_dir, pw_shell,
    );
    abi_line!(output, "group", group, gr_name, gr_passwd, gr_gid, gr_mem);
    abi_line!(
        output, "utsname", utsname, sysname, nodename, release, version, machine, domainname,
    );
    abi_line!(output, "iovec", iovec, iov_base, iov_len);
    abi_line!(
        output,
        "msghdr",
        msghdr,
        msg_name,
        msg_namelen,
        msg_iov,
        msg_iovlen,
        msg_control,
        msg_controllen,
        msg_flags,
    );
    abi_line!(output, "cmsghdr", cmsghdr, cmsg_len, cmsg_level, cmsg_type);
    abi_line!(output, "pollfd", pollfd, fd, events, revents);
    abi_line!(output, "ucred", ucred, pid, uid, gid);
    abi_line!(output, "sockaddr", sockaddr, sa_family, sa_data);
    abi_line!(
        output,
        "sockaddr_storage",
        sockaddr_storage,
        ss_family,
        __ss_padding,
        __ss_align,
    );
    abi_line!(output, "sockaddr_un", sockaddr_un, sun_family, sun_path);
    abi_line!(output, "in_addr", in_addr, s_addr);
    abi_line!(output, "in6_addr", in6_addr, __in6_u);
    abi_line!(
        output,
        "sockaddr_in",
        sockaddr_in,
        sin_family,
        sin_port,
        sin_addr,
        sin_zero,
    );
    abi_line!(
        output,
        "sockaddr_in6",
        sockaddr_in6,
        sin6_family,
        sin6_port,
        sin6_flowinfo,
        sin6_addr,
        sin6_scope_id,
    );
    abi_line!(output, "sigset_t", sigset_t);
    abi_line!(output, "sigaction", sigaction, sa_mask, sa_flags, sa_restorer);
    abi_line!(output, "siginfo_t", siginfo_t, si_signo, si_errno, si_code);
    abi_line!(
        output,
        "FILE",
        FILE,
        _flags,
        _IO_read_ptr,
        _IO_write_ptr,
        _chain,
        _fileno,
        _old_offset,
        _lock,
        _offset,
        _mode,
    );
    abi_line!(
        output, "regex_t", regex_t, buffer, allocated, used, syntax, fastmap, translate, re_nsub,
    );
    abi_line!(output, "regmatch_t", regmatch_t, rm_so, rm_eo);
    abi_line!(
        output,
        "glob_t",
        glob_t,
        gl_pathc,
        gl_pathv,
        gl_offs,
        gl_flags,
        gl_closedir,
        gl_readdir,
        gl_opendir,
        gl_lstat,
        gl_stat,
    );
    abi_line!(output, "cc_t", cc_t);
    abi_line!(output, "speed_t", speed_t);
    abi_line!(output, "tcflag_t", tcflag_t);
    abi_line!(output, "size_t", size_t);
    abi_line!(output, "socklen_t", socklen_t);
    abi_line!(output, "uid_t", uid_t);
    abi_line!(output, "gid_t", gid_t);
    abi_line!(output, "bitstr_t", bitstr_t);
    abi_line!(output, "option", crate::src::platform::libc_bindings::option, name, has_arg, flag, val);
    writeln!(
        &mut output,
        "option_arguments {} {} {}",
        crate::src::platform::libc_bindings::no_argument,
        crate::src::platform::libc_bindings::required_argument,
        crate::src::platform::libc_bindings::optional_argument,
    )
    .unwrap();
    writeln!(
        &mut output,
        "poll_write_flags {} {}",
        crate::src::platform::libc_bindings::POLLOUT,
        crate::src::platform::libc_bindings::POLLNVAL,
    )
    .unwrap();
    writeln!(
        &mut output,
        "intptr_t {} {} {}",
        size_of::<intptr_t>(),
        align_of::<intptr_t>(),
        (intptr_t::MIN < 0) as u8,
    )
    .unwrap();
    let ignore_handler = unsafe {
        std::mem::transmute::<intptr_t, __sighandler_t>(1 as intptr_t)
    };
    let ignore_representation = unsafe {
        std::mem::transmute::<__sighandler_t, intptr_t>(ignore_handler)
    };
    writeln!(&mut output, "SIG_IGN {ignore_representation}").unwrap();
    writeln!(
        &mut output,
        "runtime_descriptor_extensions {S_IFCHR} {S_IFREG}",
    )
    .unwrap();

    output
}

#[test]
fn generated_libc_layouts_match_system_glibc_headers() {
    let probe_dir = ProbeDir::create();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libc_abi.c");
    let binary = probe_dir.path.join("libc-abi-probe");

    let mut compile = Command::new("cc");
    compile
        .arg("-std=c11")
        .arg("-Wall")
        .arg("-Wextra")
        .arg("-Werror")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("TMPDIR", &probe_dir.path);
    let compile_output = run_bounded(compile, "system C compiler");
    assert_success(&compile_output, "system C compiler");

    let mut probe = Command::new(&binary);
    probe
        .current_dir(&probe_dir.path)
        .env("LC_ALL", "C")
        .env("LANG", "C");
    let probe_output = run_bounded(probe, "C ABI probe");
    assert_success(&probe_output, "C ABI probe");
    assert_eq!(probe_output.stderr, b"", "C ABI probe wrote to stderr");

    let c_abi = String::from_utf8(probe_output.stdout).expect("C ABI probe output was not UTF-8");
    assert_eq!(c_abi, rust_abi());
}
