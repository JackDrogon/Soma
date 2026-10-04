use std::ffi::CStr;

use crate::platform::bytes::c_string_bytes;
use crate::platform::compat::getprogname::getprogname;

/// Keep the upstream two 16-byte buffers and last-space truncation rule.
pub(crate) fn set_process_title(title: &[u8]) {
    let program = getprogname();
    let program = c_string_bytes(&program);
    let title = c_string_bytes(title);
    let title = &title[..title
        .len()
        .min(15)];
    let mut name = [0; 16];
    for (index, byte) in program
        .iter()
        .chain(b": ")
        .chain(title)
        .take(15)
        .enumerate()
    {
        name[index] = *byte;
    }
    if program.len() + 2 + title.len() >= name.len()
        && let Some(space) = name
            .iter()
            .rposition(|&byte| byte == b' ')
    {
        name[space] = 0;
    }
    let name = CStr::from_bytes_until_nul(&name).expect("process name buffer is NUL-terminated");
    let _ = rustix::thread::set_name(name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    mod thread_name {
        use super::*;

        /// Given raw titles and short or long program names, when applied, then the buffers and last-space cut stay exact.
        #[test]
        fn truncation_and_raw_bytes_match_the_process_name() {
            // Given
            let cases: [(&[u8], &[u8], &[u8]); 6] = [
                (b"tmux", b"pane", b"tmux: pane"),
                (b"tmux", b"", b"tmux: "),
                (b"tmux", b"abcdefghijklmno", b"tmux:"),
                (b"tmux", b"first second third", b"tmux: first"),
                (b"tmux", b"title-\xfe", b"tmux: title-\xfe"),
                (b"longprogramname", b"pane", b"longprogramname"),
            ];
            for (program, title, expected) in cases {
                // When
                let output = Command::new(std::env::current_exe().unwrap())
                    .arg0(OsStr::from_bytes(program))
                    .args([
                        "--exact",
                        "platform::compat::setproctitle::tests::thread_name::scenario_child",
                        "--nocapture",
                    ])
                    .env("SOMA_PROCESS_TITLE", OsStr::from_bytes(title))
                    .env("SOMA_PROCESS_NAME", OsStr::from_bytes(expected))
                    .output()
                    .unwrap();
                // Then
                assert!(
                    output
                        .status
                        .success(),
                    "program={program:?}, title={title:?}: {output:?}"
                );
                assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"), "{output:?}");
            }
        }

        /// A fresh child observes its own kernel thread name without changing another test's thread.
        #[test]
        fn scenario_child() {
            let Some(title) = std::env::var_os("SOMA_PROCESS_TITLE") else {
                return;
            };
            let expected = std::env::var_os("SOMA_PROCESS_NAME").unwrap();
            set_process_title(title.as_bytes());
            assert_eq!(
                rustix::thread::name()
                    .unwrap()
                    .as_bytes(),
                expected.as_bytes()
            );
            set_process_title(b"head\0tail");
            if getprogname().as_slice() == b"tmux" {
                assert_eq!(
                    rustix::thread::name()
                        .unwrap()
                        .as_bytes(),
                    b"tmux: head"
                );
            }
        }
    }
}
