#[cfg(all(unix, not(target_os = "macos")))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // Match the frozen Linux C baseline at both link time and runtime.
    let ncurses = "/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib";
    println!("cargo:rustc-link-search=native={ncurses}");
    println!("cargo:rustc-link-arg-bin=tmux=-Wl,-rpath,{ncurses}");
    for library in ["ncursesw", "m", "resolv"] {
        println!("cargo:rustc-link-lib={library}");
    }
    if std::env::var_os("CARGO_FEATURE_TOKIO_BACKEND").is_none() {
        let libevent = "/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13/lib";
        println!("cargo:rustc-link-search=native={libevent}");
        println!("cargo:rustc-link-arg-bin=tmux=-Wl,-rpath,{libevent}");
        println!("cargo:rustc-link-lib=event_core");
    }
}

#[cfg(target_os = "macos")]
fn main() {
    // add macos dependencies below
    // println!("cargo:rustc-flags=-l edit");
}
