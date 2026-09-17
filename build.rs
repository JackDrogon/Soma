#[cfg(all(unix, not(target_os = "macos")))]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)");
    println!("cargo:rerun-if-changed=build.rs");

    // Only the C-runtime libraries still used by the translated core remain.
    for library in ["m", "resolv"] {
        println!("cargo:rustc-link-lib={library}");
    }
}

#[cfg(target_os = "macos")]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)");
    // add macos dependencies below
    // println!("cargo:rustc-flags=-l edit");
}
