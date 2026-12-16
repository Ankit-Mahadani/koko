//! Koko Windows Setup Wizard (`KokoSetup.exe`): Terms & License Agreement, custom install directory, shortcuts, startup & Installed Apps registration.

#![windows_subsystem = "windows"]

use std::cell::RefCell;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use windows::core::{w, HSTRING, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, GetStockObject, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_GUI_FONT, DEFAULT_PITCH, DEFAULT_QUALITY, FF_SWISS, HBRUSH, HFONT, OUT_DEFAULT_PRECIS,
    WHITE_BRUSH,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE,
    REG_SZ,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{
    IShellLinkW, SHBrowseForFolderW, SHGetPathFromIDListW, ShellLink, BIF_NEWDIALOGSTYLE,
    BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, LoadCursorW, LoadIconW, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetWindowTextW, ShowWindow,
    TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    ES_AUTOHSCROLL, ES_MULTILINE, ES_READONLY, GWLP_USERDATA, IDC_ARROW, MB_ICONERROR,
    MB_ICONINFORMATION, MB_OK, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW, WINDOW_STYLE,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL, GetWindowLongPtrW,
    SetWindowLongPtrW,
};

#[cfg(feature = "embed-setup")]
static EMBEDDED_KOKO_EXE: &[u8] = include_bytes!("../../target/release/koko.exe");
#[cfg(not(feature = "embed-setup"))]
static EMBEDDED_KOKO_EXE: &[u8] = &[];

const IDC_TERMS_BOX: i32 = 101;
const IDC_AGREE_CHECK: i32 = 102;
const IDC_DIR_LABEL: i32 = 103;
const IDC_DIR_EDIT: i32 = 104;
const IDC_BROWSE_BTN: i32 = 105;
const IDC_OPT_STARTUP: i32 = 106;
const IDC_OPT_DESKTOP: i32 = 107;
const IDC_OPT_STARTMENU: i32 = 108;
const IDC_FINISH_TEXT: i32 = 109;
const IDC_OPT_LAUNCH: i32 = 110;
const IDC_BTN_BACK: i32 = 201;
const IDC_BTN_NEXT: i32 = 202;
const IDC_BTN_CANCEL: i32 = 203;
const BST_CHECKED_VAL: usize = 1;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const TERMS_TEXT: &str = "\
KOKO END-USER LICENSE, TERMS & PRIVACY AGREEMENT\r\n\
Publisher: Ankit Mahadani  |  Version: 0.1.0\r\n\
------------------------------------------------------------\r\n\r\n\
1. MIT LICENSE\r\n\
Copyright (c) 2026 Ankit Mahadani\r\n\r\n\
Permission is hereby granted, free of charge, to any person obtaining a copy \
of this software and associated documentation files (the \"Software\"), to deal \
in the Software without restriction, including without limitation the rights \
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell \
copies of the Software.\r\n\r\n\
THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR \
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, \
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.\r\n\r\n\
2. PRIVACY & LOCAL STORAGE\r\n\
- Zero telemetry or analytics are collected.\r\n\
- All settings, screen time, To-Dos, Calendar notes, File Shelf pins, and \
preferences are saved locally on your PC (%LOCALAPPDATA%\\Koko\\state.txt).\r\n\
- Optional live services (wttr.in weather, LRCLIB lyrics, natural TTS audio, \
and GitHub Releases update checks) connect over HTTPS only when active.\r\n\r\n\
3. MANDATORY UPDATES\r\n\
When a newer release is published on GitHub, Koko prompts you to download and \
install the SHA-256 verified update before continuing.\r\n";

#[derive(Clone, Copy, PartialEq, Eq)]
enum WizardPage {
    Terms = 0,
    Directory = 1,
    Finish = 2,
}

struct SetupState {
    page: WizardPage,
    installed_exe: Option<PathBuf>,
    font_title: HFONT,
    font_body: HFONT,
    lbl_title: HWND,
    lbl_sub: HWND,
    terms_box: HWND,
    agree_chk: HWND,
    dir_lbl: HWND,
    dir_edit: HWND,
    browse_btn: HWND,
    opt_startup: HWND,
    opt_desktop: HWND,
    opt_startmenu: HWND,
    finish_lbl: HWND,
    opt_launch: HWND,
    btn_back: HWND,
    btn_next: HWND,
    btn_cancel: HWND,
}

fn default_install_dir() -> String {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local)
            .join("Programs")
            .join("Koko")
            .to_string_lossy()
            .to_string();
    }
    r"C:\Koko".to_string()
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let hmodule = match unsafe { GetModuleHandleW(None) } {
        Ok(m) => m,
        Err(_) => return,
    };
    let hinstance = hmodule.into();
    let app_icon = unsafe { LoadIconW(Some(hinstance), PCWSTR(1usize as *const u16)).ok() };
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW).ok() };
    let bg_brush = unsafe { GetStockObject(WHITE_BRUSH) };

    let class_name = w!("KokoSetupWizardWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(setup_wnd_proc),
        hInstance: hinstance,
        hIcon: app_icon.unwrap_or_default(),
        hCursor: cursor.unwrap_or_default(),
        hbrBackground: HBRUSH(bg_brush.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let win_w = 560;
    let win_h = 440;
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let x = ((screen_w - win_w) / 2).max(40);
    let y = ((screen_h - win_h) / 2).max(40);

    let style = WS_OVERLAPPED_SETUP();
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            w!("Koko Setup  •  Ankit Mahadani"),
            style,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            Some(hinstance),
            None,
        )
    }) else {
        unsafe { CoUninitialize() };
        return;
    };

    let state = Rc::new(RefCell::new(build_controls(hwnd, hinstance)));
    let raw_ptr = Rc::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }

    {
        let st = unsafe { &*raw_ptr }.borrow();
        refresh_page(&st);
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        CoUninitialize();
    }
}

#[allow(non_snake_case)]
fn WS_OVERLAPPED_SETUP() -> WINDOW_STYLE {
    WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
}

fn create_ui_font(height: i32, bold: bool) -> HFONT {
    unsafe {
        let f = CreateFontW(
            height,
            0,
            0,
            0,
            if bold { 600 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            FF_SWISS.0 as u32 | DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        if f.is_invalid() {
            HFONT(GetStockObject(DEFAULT_GUI_FONT).0)
        } else {
            f
        }
    }
}

fn make_ctrl(
    parent: HWND,
    hinst: windows::Win32::Foundation::HINSTANCE,
    cls: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    ex_style: windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
) -> HWND {
    let wide = HSTRING::from(text);
    let ctrl = unsafe {
        CreateWindowExW(
            ex_style,
            cls,
            &wide,
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            Some(parent),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(id as isize as *mut _)),
            Some(hinst),
            None,
        )
    }
    .unwrap_or_default();
    unsafe {
        let _ = SendMessageW(ctrl, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
    }
    ctrl
}

fn build_controls(hwnd: HWND, hinst: windows::Win32::Foundation::HINSTANCE) -> SetupState {
    let font_title = create_ui_font(-20, true);
    let font_body = create_ui_font(-14, false);
    let btn_y = 358;

    let lbl_title = make_ctrl(
        hwnd,
        hinst,
        w!("STATIC"),
        "Welcome to Koko Setup",
        WINDOW_STYLE(0),
        Default::default(),
        22,
        16,
        500,
        28,
        0,
        font_title,
    );
    let lbl_sub = make_ctrl(
        hwnd,
        hinst,
        w!("STATIC"),
        "Please review and accept the Terms & License Agreement to continue.",
        WINDOW_STYLE(0),
        Default::default(),
        22,
        46,
        500,
        22,
        0,
        font_body,
    );

    // Page 0: Terms & Agreement
    let terms_box = make_ctrl(
        hwnd,
        hinst,
        w!("EDIT"),
        TERMS_TEXT,
        WINDOW_STYLE((ES_MULTILINE | ES_READONLY) as u32) | WS_VSCROLL | WS_BORDER | WS_TABSTOP,
        Default::default(),
        22,
        78,
        500,
        226,
        IDC_TERMS_BOX,
        font_body,
    );
    let agree_chk = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "I have read and accept the Terms and License Agreement",
        WINDOW_STYLE(BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
        Default::default(),
        22,
        314,
        480,
        24,
        IDC_AGREE_CHECK,
        font_body,
    );

    // Page 1: Destination Directory & Install Options
    let dir_lbl = make_ctrl(
        hwnd,
        hinst,
        w!("STATIC"),
        "Install Koko into folder:",
        WINDOW_STYLE(0),
        Default::default(),
        22,
        84,
        400,
        22,
        IDC_DIR_LABEL,
        font_body,
    );
    let dir_edit = make_ctrl(
        hwnd,
        hinst,
        w!("EDIT"),
        &default_install_dir(),
        WINDOW_STYLE(ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP,
        Default::default(),
        22,
        110,
        402,
        28,
        IDC_DIR_EDIT,
        font_body,
    );
    let browse_btn = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "Browse...",
        WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP,
        Default::default(),
        432,
        109,
        90,
        30,
        IDC_BROWSE_BTN,
        font_body,
    );
    let opt_startup = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "Launch Koko automatically when Windows starts",
        WINDOW_STYLE(BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
        Default::default(),
        22,
        162,
        460,
        24,
        IDC_OPT_STARTUP,
        font_body,
    );
    let opt_desktop = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "Create Desktop shortcut",
        WINDOW_STYLE(BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
        Default::default(),
        22,
        194,
        460,
        24,
        IDC_OPT_DESKTOP,
        font_body,
    );
    let opt_startmenu = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "Create Start Menu shortcut",
        WINDOW_STYLE(BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
        Default::default(),
        22,
        226,
        460,
        24,
        IDC_OPT_STARTMENU,
        font_body,
    );

    // Page 2: Complete
    let finish_lbl = make_ctrl(
        hwnd,
        hinst,
        w!("STATIC"),
        "Koko has been installed cleanly on your PC.",
        WINDOW_STYLE(0),
        Default::default(),
        22,
        94,
        500,
        120,
        IDC_FINISH_TEXT,
        font_body,
    );
    let opt_launch = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "Launch Koko now",
        WINDOW_STYLE(BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
        Default::default(),
        22,
        224,
        300,
        24,
        IDC_OPT_LAUNCH,
        font_body,
    );

    // Default checked checkboxes
    for chk in [opt_startup, opt_desktop, opt_startmenu, opt_launch] {
        unsafe {
            let _ = SendMessageW(chk, BM_SETCHECK, Some(WPARAM(BST_CHECKED_VAL)), Some(LPARAM(0)));
        }
    }

    // Bottom Navigation Buttons
    let btn_back = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "< Back",
        WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP,
        Default::default(),
        236,
        btn_y,
        88,
        30,
        IDC_BTN_BACK,
        font_body,
    );
    let btn_next = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "Next >",
        WINDOW_STYLE(BS_DEFPUSHBUTTON as u32) | WS_TABSTOP,
        Default::default(),
        334,
        btn_y,
        92,
        30,
        IDC_BTN_NEXT,
        font_body,
    );
    let btn_cancel = make_ctrl(
        hwnd,
        hinst,
        w!("BUTTON"),
        "Cancel",
        WINDOW_STYLE(BS_PUSHBUTTON as u32) | WS_TABSTOP,
        Default::default(),
        436,
        btn_y,
        86,
        30,
        IDC_BTN_CANCEL,
        font_body,
    );

    SetupState {
        page: WizardPage::Terms,
        installed_exe: None,
        font_title,
        font_body,
        lbl_title,
        lbl_sub,
        terms_box,
        agree_chk,
        dir_lbl,
        dir_edit,
        browse_btn,
        opt_startup,
        opt_desktop,
        opt_startmenu,
        finish_lbl,
        opt_launch,
        btn_back,
        btn_next,
        btn_cancel,
    }
}

fn set_vis(h: HWND, visible: bool) {
    unsafe {
        let _ = ShowWindow(h, if visible { SW_SHOW } else { SW_HIDE });
    }
}

fn is_checked(h: HWND) -> bool {
    unsafe { SendMessageW(h, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize == BST_CHECKED_VAL }
}

fn set_text(h: HWND, text: &str) {
    let w = HSTRING::from(text);
    unsafe {
        let _ = SetWindowTextW(h, &w);
    }
}

fn get_text(h: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(h);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let written = GetWindowTextW(h, &mut buf);
        String::from_utf16_lossy(&buf[..written as usize])
    }
}

fn refresh_page(st: &SetupState) {
    let p = st.page;
    set_vis(st.terms_box, p == WizardPage::Terms);
    set_vis(st.agree_chk, p == WizardPage::Terms);

    set_vis(st.dir_lbl, p == WizardPage::Directory);
    set_vis(st.dir_edit, p == WizardPage::Directory);
    set_vis(st.browse_btn, p == WizardPage::Directory);
    set_vis(st.opt_startup, p == WizardPage::Directory);
    set_vis(st.opt_desktop, p == WizardPage::Directory);
    set_vis(st.opt_startmenu, p == WizardPage::Directory);

    set_vis(st.finish_lbl, p == WizardPage::Finish);
    set_vis(st.opt_launch, p == WizardPage::Finish);

    unsafe {
        match p {
            WizardPage::Terms => {
                set_text(st.lbl_title, "License, Terms and Privacy Agreement");
                set_text(st.lbl_sub, "Publisher: Ankit Mahadani  •  Please agree to proceed.");
                set_vis(st.btn_back, false);
                set_vis(st.btn_cancel, true);
                set_text(st.btn_next, "Next >");
                let _ = EnableWindow(st.btn_next, is_checked(st.agree_chk));
            }
            WizardPage::Directory => {
                set_text(st.lbl_title, "Choose Install Directory and Options");
                set_text(st.lbl_sub, "Select where to install Koko on this PC.");
                set_vis(st.btn_back, true);
                set_vis(st.btn_cancel, true);
                set_text(st.btn_next, "Install");
                let _ = EnableWindow(st.btn_next, true);
            }
            WizardPage::Finish => {
                set_text(st.lbl_title, "Koko Setup Complete");
                set_text(st.lbl_sub, "Ready to run Koko Dynamic Island.");
                set_vis(st.btn_back, false);
                set_vis(st.btn_cancel, false);
                set_text(st.btn_next, "Finish");
                let _ = EnableWindow(st.btn_next, true);
            }
        }
    }
}

fn browse_folder(owner: HWND, current: &str) -> Option<String> {
    let mut display_buf = [0u16; 260];
    let title = HSTRING::from("Select Koko installation folder:");
    let _ = current;
    let bi = BROWSEINFOW {
        hwndOwner: owner,
        pszDisplayName: PWSTR(display_buf.as_mut_ptr()),
        lpszTitle: PCWSTR(title.as_ptr()),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        ..Default::default()
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut path_buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut path_buf).as_bool();
        CoTaskMemFree(Some(pidl.cast()));
        if !ok {
            return None;
        }
        let len = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
        Some(String::from_utf16_lossy(&path_buf[..len]))
    }
}

fn run_install(st: &mut SetupState) -> Result<PathBuf, String> {
    let dir_raw = get_text(st.dir_edit).trim().to_string();
    if dir_raw.is_empty() {
        return Err("Please enter a valid installation directory.".to_string());
    }
    let install_dir = PathBuf::from(&dir_raw);
    fs::create_dir_all(&install_dir)
        .map_err(|e| format!("Failed to create directory '{}': {e}", install_dir.display()))?;

    // Stop active Koko instance so target executable is unlocked.
    if let Ok(hwnd) = unsafe { FindWindowW(w!("KokoIslandWindow"), PCWSTR::null()) } {
        if !hwnd.is_invalid() {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            std::thread::sleep(std::time::Duration::from_millis(450));
        }
    }
    let _ = Command::new("taskkill")
        .args(["/IM", "koko.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(std::time::Duration::from_millis(200));

    let dest_exe = install_dir.join("koko.exe");
    if !EMBEDDED_KOKO_EXE.is_empty() {
        fs::write(&dest_exe, EMBEDDED_KOKO_EXE)
            .map_err(|e| format!("Failed to install koko.exe: {e}"))?;
    } else {
        let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let sidecar = cur_exe.with_file_name("koko.exe");
        if !sidecar.exists() {
            return Err(format!(
                "koko.exe payload not bundled and not found next to installer ({}).",
                sidecar.display()
            ));
        }
        fs::copy(&sidecar, &dest_exe)
            .map_err(|e| format!("Failed to copy koko.exe: {e}"))?;
    }

    let startup = is_checked(st.opt_startup);
    update_startup_registry(&dest_exe, startup);
    register_uninstaller(&install_dir, &dest_exe);
    sync_startup_in_state(startup);

    if is_checked(st.opt_desktop) {
        if let Some(up) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            let _ = create_shortcut(&dest_exe, &up.join("Desktop").join("Koko.lnk"));
        }
    }
    if is_checked(st.opt_startmenu) {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            let sm = appdata
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            let _ = fs::create_dir_all(&sm);
            let _ = create_shortcut(&dest_exe, &sm.join("Koko.lnk"));
        }
    }

    Ok(dest_exe)
}

fn update_startup_registry(exe_path: &Path, enabled: bool) {
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .0 != 0
        {
            return;
        }
        if enabled {
            write_reg_sz(hkey, w!("Koko"), &format!("\"{}\"", exe_path.display()));
        } else {
            let _ = windows::Win32::System::Registry::RegDeleteValueW(hkey, w!("Koko"));
        }
        let _ = windows::Win32::System::Registry::RegCloseKey(hkey);
    }
}

fn register_uninstaller(install_dir: &Path, exe_path: &Path) {
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Koko"),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .0 != 0
        {
            return;
        }
        write_reg_sz(hkey, w!("DisplayName"), "Koko");
        write_reg_sz(hkey, w!("Publisher"), "Ankit Mahadani");
        write_reg_sz(hkey, w!("DisplayVersion"), "0.1.0");
        write_reg_sz(hkey, w!("DisplayIcon"), &exe_path.to_string_lossy());
        write_reg_sz(hkey, w!("InstallLocation"), &install_dir.to_string_lossy());
        write_reg_sz(
            hkey,
            w!("UninstallString"),
            &format!("\"{}\" --uninstall", exe_path.display()),
        );
        let _ = windows::Win32::System::Registry::RegCloseKey(hkey);
    }
}

unsafe fn write_reg_sz(hkey: HKEY, name: PCWSTR, val: &str) {
    let mut wide: Vec<u16> = val.encode_utf16().collect();
    wide.push(0);
    let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
    let _ = RegSetValueExW(hkey, name, Some(0), REG_SZ, Some(bytes));
}

fn sync_startup_in_state(startup: bool) {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let state_path = PathBuf::from(local).join("Koko").join("state.txt");
    if let Ok(raw) = fs::read_to_string(&state_path) {
        let mut lines: Vec<String> = raw
            .lines()
            .filter(|l| !l.starts_with("STARTUP\t"))
            .map(|l| l.to_string())
            .collect();
        lines.push(format!("STARTUP\t{}", if startup { "1" } else { "0" }));
        let _ = fs::write(state_path, lines.join("\n") + "\n");
    }
}

fn create_shortcut(target: &Path, lnk_path: &Path) -> windows::core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        let target_w = HSTRING::from(target.to_string_lossy().as_ref());
        link.SetPath(&target_w)?;
        if let Some(parent) = target.parent() {
            let dir_w = HSTRING::from(parent.to_string_lossy().as_ref());
            link.SetWorkingDirectory(&dir_w)?;
        }
        link.SetIconLocation(&target_w, 0)?;
        link.SetDescription(w!("Koko Dynamic Island"))?;
        let pf: IPersistFile = link.cast()?;
        let lnk_w = HSTRING::from(lnk_path.to_string_lossy().as_ref());
        pf.Save(&lnk_w, true)?;
    }
    Ok(())
}

unsafe extern "system" fn setup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<SetupState>;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state_rc = unsafe { &*ptr };

    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                IDC_AGREE_CHECK => {
                    let st = state_rc.borrow();
                    if st.page == WizardPage::Terms {
                        let _ = unsafe { EnableWindow(st.btn_next, is_checked(st.agree_chk)) };
                    }
                }
                IDC_BROWSE_BTN => {
                    let cur = { get_text(state_rc.borrow().dir_edit) };
                    if let Some(chosen) = browse_folder(hwnd, &cur) {
                        let final_path = if Path::new(&chosen)
                            .file_name()
                            .is_some_and(|n| n.eq_ignore_ascii_case("Koko"))
                        {
                            chosen
                        } else {
                            Path::new(&chosen).join("Koko").to_string_lossy().to_string()
                        };
                        set_text(state_rc.borrow().dir_edit, &final_path);
                    }
                }
                IDC_BTN_BACK => {
                    let mut st = state_rc.borrow_mut();
                    if st.page == WizardPage::Directory {
                        st.page = WizardPage::Terms;
                        refresh_page(&st);
                    }
                }
                IDC_BTN_NEXT => {
                    let page = state_rc.borrow().page;
                    match page {
                        WizardPage::Terms => {
                            let mut st = state_rc.borrow_mut();
                            if is_checked(st.agree_chk) {
                                st.page = WizardPage::Directory;
                                refresh_page(&st);
                            }
                        }
                        WizardPage::Directory => {
                            let res = {
                                let mut st = state_rc.borrow_mut();
                                run_install(&mut st)
                            };
                            match res {
                                Ok(exe) => {
                                    let mut st = state_rc.borrow_mut();
                                    let msg = format!(
                                        "Koko has been installed to:\r\n{}\r\n\r\nPublisher: Ankit Mahadani\r\nShortcuts & Installed Apps entry created.",
                                        exe.display()
                                    );
                                    set_text(st.finish_lbl, &msg);
                                    st.installed_exe = Some(exe);
                                    st.page = WizardPage::Finish;
                                    refresh_page(&st);
                                }
                                Err(err) => {
                                    let w_err = HSTRING::from(err);
                                    unsafe {
                                        MessageBoxW(
                                            Some(hwnd),
                                            &w_err,
                                            w!("Koko Setup Error"),
                                            MB_OK | MB_ICONERROR,
                                        );
                                    }
                                }
                            }
                        }
                        WizardPage::Finish => {
                            let launch_path = {
                                let st = state_rc.borrow();
                                if is_checked(st.opt_launch) {
                                    st.installed_exe.clone()
                                } else {
                                    None
                                }
                            };
                            if let Some(exe) = launch_path {
                                let _ = Command::new(exe).spawn();
                            }
                            let _ = unsafe { DestroyWindow(hwnd) };
                        }
                    }
                }
                IDC_BTN_CANCEL => {
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            {
                let st = state_rc.borrow();
                unsafe {
                    let _ = DeleteObject(st.font_title.into());
                    let _ = DeleteObject(st.font_body.into());
                }
            }
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Rc::from_raw(ptr));
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[allow(dead_code)]
fn _rect_dummy(_r: RECT, _m: u32) -> i32 {
    let _ = MB_ICONINFORMATION;
    0
}
