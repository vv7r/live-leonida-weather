// The plugin is loaded by hosts that look its entry points up by name, so nobody links
// against it: tell the MSVC linker not to write an import library or an export file.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is_msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if is_msvc {
        println!("cargo:rustc-cdylib-link-arg=/NOIMPLIB");
        println!("cargo:rustc-cdylib-link-arg=/NOEXP");
    }
}
