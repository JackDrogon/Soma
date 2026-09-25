#[cfg(all(unix, not(target_os = "macos")))]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)");
    println!("cargo:rerun-if-changed=build.rs");
}

#[cfg(target_os = "macos")]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(soma_internal_resource_probe)");
    // add macos dependencies below
    // println!("cargo:rustc-flags=-l edit");
}
