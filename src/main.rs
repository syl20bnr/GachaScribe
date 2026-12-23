#![cfg_attr(windows, windows_subsystem = "windows")]

/// Ueye builds many small values for each view.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let Err(error) = gachascribe::run(&arguments) else {
        return;
    };
    eprintln!("{error:#}");
    if !gachascribe::is_tool(&arguments) {
        show(&format!("{error:#}"));
    }
    std::process::exit(1);
}
/// Shows `error` in a system dialog: there is no window to show it in.
#[cfg(windows)]
fn show(error: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (text, title) = (wide(error), wide(gachascribe::APP_NAME));
    // SAFETY: both strings end in a zero and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
#[cfg(not(windows))]
fn show(error: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(gachascribe::APP_NAME)
        .set_description(error)
        .show();
}
