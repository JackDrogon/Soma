//! ELF linkage checks that the product contains no native ncurses dependencies or terminfo capability symbols.

#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

use std::process::Command;

#[test]
fn product_has_no_native_terminfo_dependency() {
    for (tool, arguments) in [
        ("readelf", &["--dynamic"][..]),
        ("nm", &["--dynamic", "--undefined-only"][..]),
        ("nm", &["--defined-only"][..]),
    ] {
        let output = Command::new("/usr/bin/timeout")
            .args(["--kill-after=1s", "5s", tool])
            .args(arguments)
            .arg(env!("CARGO_BIN_EXE_tmux"))
            .output()
            .unwrap_or_else(|error| panic!("failed to run {tool}: {error}"));
        assert!(
            output
                .status
                .success(),
            "{tool} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let listing = String::from_utf8(output.stdout).expect("non-UTF-8 ELF tool output");
        for library in ["libncurses", "libtinfo", "Cellar/ncurses"] {
            assert!(!listing.contains(library), "native dependency {library}: {listing}");
        }
        if tool == "nm" {
            for line in listing.lines() {
                let symbol = line
                    .split_whitespace()
                    .last()
                    .unwrap_or_default();
                let symbol = symbol
                    .split('@')
                    .next()
                    .unwrap_or_default();
                assert!(
                    !matches!(
                        symbol,
                        "setupterm"
                            | "tigetflag"
                            | "tigetnum"
                            | "tigetstr"
                            | "tiparm_s"
                            | "cur_term"
                            | "del_curterm"
                    ),
                    "native terminfo symbol remains: {symbol}"
                );
            }
        }
    }
}
