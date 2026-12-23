//! Gives the executable its icons and the stack its interface is built on.
fn main() {
    for icon in ["", "-tray", "-tray-recording"] {
        println!("cargo:rerun-if-changed=assets/brand/gachascribe{icon}.ico");
    }
    assert_eq!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("windows"),
        "GachaScribe is a Windows application"
    );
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
