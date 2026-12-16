//! Koko entry point: single-instance mutex, Per-Monitor V2 DPI, and Dynamic Island loop.

#![windows_subsystem = "windows"]

mod app;
mod pet;
mod platform;
mod providers;
mod render;
mod settings;
mod ui;

fn main() {
    let log_enabled = std::env::args().any(|arg| arg == "--log");

    platform::enable_per_monitor_dpi();
    platform::apply_polite_priority();

    let Ok(Some(_instance_guard)) = platform::SingleInstanceGuard::acquire() else {
        return;
    };

    let Ok(_hwnd) = platform::create_island_window(log_enabled) else {
        return;
    };

    let _exit_code = platform::run_message_loop();
}
