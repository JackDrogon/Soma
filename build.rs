#[cfg(all(unix, not(target_os = "macos")))]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)");
    println!("cargo:rerun-if-changed=build.rs");

    // Match the frozen Linux C baseline at both link time and runtime.
    let ncurses = "/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6/lib";
    println!("cargo:rustc-link-search=native={ncurses}");
    println!("cargo:rustc-link-arg-bin=tmux=-Wl,-rpath,{ncurses}");
    for library in ["ncursesw", "m", "resolv"] {
        println!("cargo:rustc-link-lib={library}");
    }
}

#[cfg(target_os = "macos")]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)");
    // add macos dependencies below
    // println!("cargo:rustc-flags=-l edit");
}
