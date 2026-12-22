//! Freefall for Windows, the app: a tray icon with the command popover and
//! the companion beside the pointer, like the macOS menu-bar app.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    std::process::exit(freefall_windows::win::gui::run());
    #[cfg(not(windows))]
    {
        eprintln!("freefall-app runs on Windows only; the layouts are tested with `make test-windows`.");
        std::process::exit(2);
    }
}
