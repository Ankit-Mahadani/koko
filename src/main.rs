//! Koko entry point: single-instance mutex, Per-Monitor V2 DPI, `--uninstall`, and Dynamic Island loop.

#![windows_subsystem = "windows"]

mod app;
mod chess;
mod games;
mod pet;
mod platform;
mod providers;
mod render;
mod search_popup;
mod settings;
mod settings_window;
mod ui;

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_WRITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MessageBoxW, PostMessageW, IDYES, MB_ICONQUESTION, MB_YESNO, WM_CLOSE,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--uninstall") {
        let silent = args.iter().any(|a| {
            a.eq_ignore_ascii_case("/s")
                || a.eq_ignore_ascii_case("--silent")
                || a.eq_ignore_ascii_case("/silent")
        });
        run_uninstall(silent);
        return;
    }

    let log_enabled = args.iter().any(|arg| arg == "--log");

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

fn run_uninstall(silent: bool) {
    if !silent {
        let ans = unsafe {
            MessageBoxW(
                None,
                w!("Uninstall Koko from your PC?\n\nThis removes Koko shortcuts, startup registration, and the application binary."),
                w!("Uninstall Koko"),
                MB_YESNO | MB_ICONQUESTION,
            )
        };
        if ans != IDYES {
            return;
        }
    }

    // Close running Koko window cleanly if open.
    if let Ok(hwnd) = unsafe { FindWindowW(w!("KokoIslandWindow"), PCWSTR::null()) } {
        if !hwnd.is_invalid() {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, Default::default(), Default::default()) };
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
    }

    // Remove startup Run entry and Installed Apps Uninstall key.
    unsafe {
        let mut run_key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_WRITE,
            &mut run_key,
        )
        .0 == 0
        {
            let _ = RegDeleteValueW(run_key, w!("Koko"));
            let _ = RegCloseKey(run_key);
        }
        let _ = RegDeleteTreeW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Koko"),
        );
        let _ = RegDeleteTreeW(
            HKEY_LOCAL_MACHINE,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Koko"),
        );
    }

    // Remove Desktop and Start Menu shortcuts if present.
    if let Some(user_profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        let _ = std::fs::remove_file(user_profile.join("Desktop").join("Koko.lnk"));
    }
    if let Some(app_data) = std::env::var_os("APPDATA").map(PathBuf::from) {
        let _ = std::fs::remove_file(
            app_data
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Koko.lnk"),
        );
    }
    if let Some(prog_data) = std::env::var_os("ProgramData").map(PathBuf::from) {
        let _ = std::fs::remove_file(
            prog_data
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Koko.lnk"),
        );
    }

    // Self-delete installed binary after process exit.
    if let Ok(cur) = std::env::current_exe() {
        let exe_str = cur.to_string_lossy().replace('"', "");
        let dir_str = cur
            .parent()
            .map(|p| p.to_string_lossy().replace('"', ""))
            .unwrap_or_default();
        let script = format!(
            "ping -n 2 127.0.0.1 >nul & del /f /q \"{exe_str}\" >nul 2>&1 & rmdir \"{dir_str}\" >nul 2>&1"
        );
        let _ = Command::new("cmd.exe")
            .args(["/C", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}
