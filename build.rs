//! Gives the Windows executable its icons and the stack its interface is built
//! on. The other systems take their icons from the package, and give the main
//! thread as large a stack.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    for icon in ["", "-tray", "-tray-recording"] {
        println!("cargo:rerun-if-changed=assets/brand/gachascribe{icon}.ico");
    }
    embed_resource::compile_for(
        "assets/brand/gachascribe.rc",
        ["gachascribe"],
        embed_resource::NONE,
    )
    .manifest_required()
    .expect("the icon resources compile");
    // Views are built and laid out by recursion, on the main thread.
    println!("cargo:rustc-link-arg-bins=/STACK:8388608");
}
