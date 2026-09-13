#[cfg(all(unix, not(target_os = "macos")))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // Match the frozen Linux C baseline at both link time and runtime.
    for directory in [
        "/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib",
        "/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13/lib",
    ] {
        println!("cargo:rustc-link-search=native={directory}");
        println!("cargo:rustc-link-arg-bin=tmux=-Wl,-rpath,{directory}");
    }
    for library in ["ncursesw", "event_core", "m", "resolv"] {
        println!("cargo:rustc-link-lib={library}");
    }
}

#[cfg(target_os = "macos")]
fn main() {
    // add macos dependencies below
    // println!("cargo:rustc-flags=-l edit");
}
