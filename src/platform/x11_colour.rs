//! Logged entry point for terminal X11 colour specifications.

use crate::kernel::colour::{Colour, InvalidColour, X11Parse, parse_x11};
use crate::platform::log::LogBytes;

/// Parses a terminal colour report or OSC colour request with tmux's diagnostic.
pub trait X11ColourExt: Sized {
    /// Tries numeric specifications before X11 names and logs success or failure
    /// at the scan's original completion point. Invalid input returns `InvalidColour`.
    fn parse_x11(spec: &[u8]) -> std::result::Result<Self, InvalidColour>;
}

impl X11ColourExt for Colour {
    fn parse_x11(spec: &[u8]) -> std::result::Result<Self, InvalidColour> {
        let X11Parse {
            logged,
            colour,
        } = parse_x11(spec);
        // C logged its failure value -1, which prints as "none".
        crate::log_debug!("colour_parseX11: {} = {}", LogBytes::new(logged), colour.unwrap_or(Colour::Unset));
        colour.ok_or(InvalidColour)
    }
}

#[cfg(test)]
mod tests {
    use super::{Colour, InvalidColour, X11ColourExt};
    use crate::platform::log::{log_add_level, log_close, log_open};
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    #[test]
    fn logged_x11_results_preserve_input_bytes_and_failures() {
        const CHILD_ENV: &str = "SOMA_X11_LOG_CHILD";
        if std::env::var_os(CHILD_ENV).is_some() {
            log_add_level();
            log_open(b"x11");
            assert_eq!(Colour::parse_x11(b"  DarkRed  "), Ok(Colour::Rgb(0x8b, 0, 0)));
            assert_eq!(Colour::parse_x11(b"  nosuchcolour  "), Err(InvalidColour));
            assert_eq!(Colour::parse_x11(b"  1,2,3junk"), Ok(Colour::Rgb(1, 2, 3)));
            assert_eq!(Colour::parse_x11(b"   "), Err(InvalidColour));
            assert_eq!(Colour::parse_x11(b"  bad\xff  "), Err(InvalidColour));
            log_close();
            return;
        }

        // The process-global logger is exercised in a fresh process, never in
        // parallel with another test's logger or current working directory.
        let run_root = Path::new(env!("SOMA_REPO_ROOT"))
            .join("_ref/tmp")
            .join(format!("x11-colour-log-{}", std::process::id()));
        fs::create_dir_all(&run_root).unwrap();
        let output = Command::new("/usr/bin/timeout")
            .args(["--signal=TERM", "--kill-after=1s", "5s"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::x11_colour::tests::logged_x11_results_preserve_input_bytes_and_failures",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_ENV, "1")
            .env("LC_ALL", "C")
            .current_dir(&run_root)
            .output()
            .unwrap();
        assert!(
            output
                .status
                .success(),
            "{output:?}"
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"), "{output:?}");
        let logs: Vec<_> = fs::read_dir(&run_root)
            .unwrap()
            .collect();
        assert_eq!(logs.len(), 1);
        let log = fs::read(
            logs.into_iter()
                .next()
                .unwrap()
                .unwrap()
                .path(),
        )
        .unwrap();
        let messages: Vec<_> = log
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| {
                let timestamp_end = line
                    .iter()
                    .position(|&byte| byte == b' ')
                    .unwrap();
                &line[timestamp_end + 1..]
            })
            .collect();
        assert_eq!(
            messages,
            [
                b"colour_parseX11: DarkRed   = #8b0000".as_slice(),
                b"colour_parseX11: nosuchcolour   = none",
                b"colour_parseX11:   1,2,3junk = #010203",
                b"colour_parseX11:  = none",
                b"colour_parseX11: bad\\377   = none",
            ]
        );
        fs::remove_dir_all(run_root).unwrap();
    }
}
