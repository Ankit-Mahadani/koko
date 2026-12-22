//! Dedicated Windows 11-style Koko Settings & Fast App Search window (native Win32 + Direct2D).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClientRect, GetSystemMetrics, GetWindowLongPtrW, LoadCursorW,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    CREATESTRUCTW, CW_USEDEFAULT, GWLP_USERDATA, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW,
    WM_CHAR, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_NCCREATE, WM_PAINT,
    WM_SIZE, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows_numerics::Vector2;

use crate::providers::agent::{is_model_installed, models_dir};
use crate::providers::privacy::set_startup_enabled;
use crate::settings::{CollapsedStyle, InteractionFreq, KokoStore};

const SETTINGS_CLASS: PCWSTR = w!("KokoSettingsWindow");
const KOKO_SUPPORT_URL: &str = "https://kokopet.vercel.app/support/";
const WIN_W: i32 = 940;
const WIN_H: i32 = 620;

#[derive(Debug, Clone)]
struct AppEntry {
    name: String,
    lower: String,
    path: String,
}

#[derive(Debug, Clone, Copy)]
struct RectF {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl RectF {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

#[derive(Debug, Clone)]
enum Action {
    FocusSearch,
    ClearSearch,
    LaunchApp(String),
    ToggleLock,
    ToggleAmbient,
    ToggleStartup,
    ToggleStatsInPill,
    ToggleWeatherInPill,
    ToggleNotifPopup,
    ToggleClipboard,
    ToggleAlerts,
    ToggleTalk,
    ToggleVoice,
    ToggleSfx,
    CycleStyle,
    CycleSkin,
    CycleTheme,
    CycleFreq,
    CycleFocusMins,
    OpenModelsDir,
    OpenWebsiteLogin,
    OpenBuyCoffee,
    ResetWindowPos,
}

struct HitItem {
    rect: RectF,
    action: Action,
}

struct SettingsState {
    island_hwnd: isize,
    notify_msg: u32,
    auth_notify_msg: u32,
    store: KokoStore,
    apps: Vec<AppEntry>,
    search: String,
    search_focused: bool,
    hits: Vec<HitItem>,
    d2d: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    fmt_title: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_icon: IDWriteTextFormat,
    fmt_btn: IDWriteTextFormat,
}

fn col(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn collect_shortcuts(dir: &Path, depth: u8, out: &mut Vec<AppEntry>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_shortcuts(&path, depth + 1, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"))
            .unwrap_or(false)
        {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                let name = stem.trim().to_string();
                let lower = name.to_ascii_lowercase();
                if !name.is_empty() && !lower.contains("uninstall") {
                    out.push(AppEntry {
                        name,
                        lower,
                        path: path.to_string_lossy().to_string(),
                    });
                }
            }
        }
    }
}

fn index_pc_apps() -> Vec<AppEntry> {
    let mut out = Vec::new();
    if let Some(pd) = std::env::var_os("ProgramData") {
        let p = PathBuf::from(pd).join("Microsoft/Windows/Start Menu/Programs");
        collect_shortcuts(&p, 0, &mut out);
    }
    if let Some(ad) = std::env::var_os("APPDATA") {
        let p = PathBuf::from(ad).join("Microsoft/Windows/Start Menu/Programs");
        collect_shortcuts(&p, 0, &mut out);
    }
    if let Some(up) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(up).join("Desktop");
        collect_shortcuts(&p, 0, &mut out);
    }
    out.sort_by(|a, b| a.lower.cmp(&b.lower));
    out.dedup_by(|a, b| a.lower == b.lower);
    out
}

impl SettingsState {
    fn new(
        island_hwnd: HWND,
        notify_msg: u32,
        auth_notify_msg: u32,
        store: KokoStore,
    ) -> windows::core::Result<Self> {
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let make_fmt = |size: f32, weight, align, palign| -> windows::core::Result<IDWriteTextFormat> {
            unsafe {
                let f = dwrite.CreateTextFormat(
                    w!("Segoe UI Variable Text"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-US"),
                )?;
                f.SetTextAlignment(align)?;
                f.SetParagraphAlignment(palign)?;
                Ok(f)
            }
        };
        let fmt_title = make_fmt(
            18.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let fmt_body = make_fmt(
            13.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let fmt_small = make_fmt(
            11.5,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        let fmt_icon = unsafe {
            let f = dwrite.CreateTextFormat(
                w!("Segoe MDL2 Assets"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.5,
                w!("en-US"),
            )?;
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f
        };
        let fmt_btn = make_fmt(
            11.5,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        )?;
        Ok(Self {
            island_hwnd: island_hwnd.0 as isize,
            notify_msg,
            auth_notify_msg,
            store,
            apps: index_pc_apps(),
            search: String::new(),
            search_focused: true,
            hits: Vec::new(),
            d2d,
            rt: None,
            brush: None,
            fmt_title,
            fmt_body,
            fmt_small,
            fmt_icon,
            fmt_btn,
        })
    }

    fn filtered_apps(&self) -> Vec<&AppEntry> {
        let q = self.search.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        self.apps
            .iter()
            .filter(|a| a.lower.contains(&q))
            .take(8)
            .collect()
    }

    fn ensure_rt(&mut self, hwnd: HWND) -> windows::core::Result<()> {
        if self.rt.is_some() {
            return Ok(());
        }
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES::default();
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: (rc.right - rc.left).max(1) as u32,
                height: (rc.bottom - rc.top).max(1) as u32,
            },
            ..Default::default()
        };
        let rt = unsafe { self.d2d.CreateHwndRenderTarget(&props, &hwnd_props)? };
        let brush = unsafe { rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 1.0), None)? };
        self.rt = Some(rt);
        self.brush = Some(brush);
        Ok(())
    }

    fn notify_island(&self) {
        self.store.save();
        let hwnd = HWND(self.island_hwnd as *mut core::ffi::c_void);
        // SAFETY: Posts settings-updated wakeup to the live island window.
        let _ = unsafe { PostMessageW(Some(hwnd), self.notify_msg, WPARAM(0), LPARAM(0)) };
    }

    fn launch_path(hwnd: HWND, path: &str) {
        let path_w = HSTRING::from(path);
        unsafe {
            let _ = ShellExecuteW(
                Some(hwnd),
                w!("open"),
                &path_w,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOW,
            );
        }
    }

    fn handle_click(&mut self, hwnd: HWND, x: f32, y: f32) {
        let mut chosen = None;
        for item in &self.hits {
            if item.rect.contains(x, y) {
                chosen = Some(item.action.clone());
                break;
            }
        }
        let Some(action) = chosen else {
            self.search_focused = false;
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return;
        };
        let mut changed_store = true;
        match action {
            Action::FocusSearch => {
                self.search_focused = true;
                changed_store = false;
            }
            Action::ClearSearch => {
                self.search.clear();
                self.search_focused = true;
                changed_store = false;
            }
            Action::LaunchApp(p) => {
                Self::launch_path(hwnd, &p);
                self.search.clear();
                changed_store = false;
            }
            Action::ToggleLock => self.store.is_locked = !self.store.is_locked,
            Action::ToggleAmbient => {
                self.store.ambient_light_enabled = !self.store.ambient_light_enabled
            }
            Action::ToggleStartup => {
                self.store.run_at_startup = !self.store.run_at_startup;
                set_startup_enabled(self.store.run_at_startup);
            }
            Action::ToggleStatsInPill => self.store.stats_in_pill = !self.store.stats_in_pill,
            Action::ToggleWeatherInPill => {
                self.store.weather_in_pill = !self.store.weather_in_pill
            }
            Action::ToggleNotifPopup => {
                self.store.notif_popup_enabled = !self.store.notif_popup_enabled
            }
            Action::ToggleClipboard => {
                self.store.clipboard_capture_enabled = !self.store.clipboard_capture_enabled
            }
            Action::ToggleAlerts => self.store.alerts_enabled = !self.store.alerts_enabled,
            Action::ToggleTalk => self.store.koko_talk_enabled = !self.store.koko_talk_enabled,
            Action::ToggleVoice => self.store.voice_tts_enabled = !self.store.voice_tts_enabled,
            Action::ToggleSfx => self.store.sound_fx_enabled = !self.store.sound_fx_enabled,
            Action::CycleStyle => {
                self.store.collapsed_style = match self.store.collapsed_style {
                    CollapsedStyle::Standard => CollapsedStyle::EyesOnly,
                    CollapsedStyle::EyesOnly => CollapsedStyle::ThinBar,
                    CollapsedStyle::ThinBar => CollapsedStyle::Standard,
                };
            }
            Action::CycleSkin => {
                self.store.active_custom_skin = None;
                self.store.pet_skin = self.store.pet_skin.next();
            }
            Action::CycleTheme => {
                self.store.active_custom_theme = None;
                self.store.theme_preset = self.store.theme_preset.next();
            }
            Action::CycleFreq => {
                self.store.interact_freq = match self.store.interact_freq {
                    InteractionFreq::Off => InteractionFreq::Rare,
                    InteractionFreq::Rare => InteractionFreq::Balanced,
                    InteractionFreq::Balanced => InteractionFreq::Often,
                    InteractionFreq::Often => InteractionFreq::Off,
                };
            }
            Action::CycleFocusMins => {
                self.store.focus_minutes = match self.store.focus_minutes {
                    15 => 25,
                    25 => 45,
                    45 => 60,
                    _ => 15,
                };
            }
            Action::OpenModelsDir => {
                let dir = models_dir();
                let _ = std::fs::create_dir_all(&dir);
                Self::launch_path(hwnd, &dir.to_string_lossy());
                changed_store = false;
            }
            Action::OpenWebsiteLogin => {
                if self.store.clerk_email.is_some() || self.store.clerk_user_id.is_some() {
                    // Clicking while signed in signs out locally.
                    self.store.clerk_user_id = None;
                    self.store.clerk_email = None;
                    self.store.clerk_name = None;
                } else {
                    let island = HWND(self.island_hwnd as *mut core::ffi::c_void);
                    if let Some(url) =
                        crate::providers::auth::start_desktop_login(island, self.auth_notify_msg)
                    {
                        Self::launch_path(hwnd, &url);
                    }
                    changed_store = false;
                }
            }
            Action::OpenBuyCoffee => {
                Self::launch_path(hwnd, KOKO_SUPPORT_URL);
                changed_store = false;
            }
            Action::ResetWindowPos => {
                self.store.window_pos = None;
            }
        }
        if changed_store {
            self.notify_island();
        }
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    fn handle_char(&mut self, hwnd: HWND, ch: char) {
        if !self.search_focused || ch.is_control() {
            return;
        }
        if self.search.chars().count() < 48 {
            self.search.push(ch);
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }

    fn handle_keydown(&mut self, hwnd: HWND, vk: u32) {
        match vk {
            0x08 => {
                // Backspace
                if self.search_focused {
                    self.search.pop();
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            0x1B => {
                // Esc
                self.search.clear();
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            0x0D => {
                // Enter -> launch first matched app
                if let Some(first) = self.filtered_apps().first() {
                    let p = first.path.clone();
                    Self::launch_path(hwnd, &p);
                    self.search.clear();
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            _ => {}
        }
    }

    fn render(&mut self, hwnd: HWND) {
        if self.ensure_rt(hwnd).is_err() {
            return;
        }
        let mut rc = RECT::default();
        let dpi = unsafe { GetDpiForWindow(hwnd).max(96) as f32 };
        let scale = dpi / 96.0;
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        let w = (rc.right - rc.left) as f32 / scale;
        let h = (rc.bottom - rc.top) as f32 / scale;
        self.hits.clear();

        let (Some(rt), Some(brush)) = (self.rt.clone(), self.brush.clone()) else {
            return;
        };

        let fill_rr = |r: RectF, rad: f32, c: D2D1_COLOR_F| unsafe {
            brush.SetColor(&c);
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
                radiusX: rad,
                radiusY: rad,
            };
            rt.FillRoundedRectangle(&rr, &brush);
        };
        let stroke_rr = |r: RectF, rad: f32, c: D2D1_COLOR_F, sw: f32| unsafe {
            brush.SetColor(&c);
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
                radiusX: rad,
                radiusY: rad,
            };
            rt.DrawRoundedRectangle(&rr, &brush, sw, None);
        };
        let draw_txt = |s: &str, fmt: &IDWriteTextFormat, r: RectF, c: D2D1_COLOR_F| unsafe {
            brush.SetColor(&c);
            let wide: Vec<u16> = s.encode_utf16().collect();
            rt.DrawText(
                &wide,
                fmt,
                &D2D_RECT_F {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
                &brush,
                Default::default(),
                Default::default(),
            );
        };

        let pad = 18.0;
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&col(0.105, 0.105, 0.135, 1.0)));

            // ── TOP BAR (Logo + Title + Search any PC app + Account + Buy me a coffee) ──
            let bar_h = 56.0;
            fill_rr(
                RectF {
                    left: 0.0,
                    top: 0.0,
                    right: w,
                    bottom: bar_h,
                },
                0.0,
                col(0.082, 0.082, 0.108, 1.0),
            );
            // Red cat avatar logo
            let cat_red = col(0.95, 0.14, 0.24, 1.0);
            brush.SetColor(&col(1.0, 1.0, 1.0, 0.96));
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 34.0, y: 28.0 },
                    radiusX: 16.0,
                    radiusY: 16.0,
                },
                &brush,
            );
            brush.SetColor(&cat_red);
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 34.0, y: 30.0 },
                    radiusX: 9.2,
                    radiusY: 7.5,
                },
                &brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 28.0, y: 23.0 },
                    radiusX: 3.6,
                    radiusY: 4.8,
                },
                &brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 40.0, y: 23.5 },
                    radiusX: 3.6,
                    radiusY: 4.4,
                },
                &brush,
            );
            for ex in [30.4f32, 37.6] {
                brush.SetColor(&col(1.0, 1.0, 1.0, 1.0));
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { x: ex, y: 30.0 },
                        radiusX: 3.1,
                        radiusY: 3.6,
                    },
                    &brush,
                );
                brush.SetColor(&cat_red);
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { x: ex, y: 30.3 },
                        radiusX: 1.5,
                        radiusY: 2.0,
                    },
                    &brush,
                );
            }
            draw_txt(
                "Koko",
                &self.fmt_title,
                RectF {
                    left: 58.0,
                    top: 0.0,
                    right: 120.0,
                    bottom: bar_h,
                },
                col(0.97, 0.98, 1.0, 1.0),
            );

            // Fast PC App Search Box in center of top bar
            let coffee_w = 140.0;
            let login_w = 92.0;
            let right_edge = w - pad;
            let coffee_r = RectF {
                left: right_edge - coffee_w,
                top: 12.0,
                right: right_edge,
                bottom: 44.0,
            };
            let login_r = RectF {
                left: coffee_r.left - 8.0 - login_w,
                top: 12.0,
                right: coffee_r.left - 8.0,
                bottom: 44.0,
            };
            let search_r = RectF {
                left: 126.0,
                top: 11.0,
                right: (login_r.left - 12.0).max(260.0),
                bottom: 45.0,
            };
            fill_rr(search_r, 17.0, col(0.15, 0.15, 0.195, 1.0));
            stroke_rr(
                search_r,
                17.0,
                if self.search_focused {
                    col(0.38, 0.72, 1.0, 0.85)
                } else {
                    col(1.0, 1.0, 1.0, 0.12)
                },
                1.2,
            );
            draw_txt(
                "\u{E721}",
                &self.fmt_icon,
                RectF {
                    left: search_r.left + 8.0,
                    top: search_r.top,
                    right: search_r.left + 32.0,
                    bottom: search_r.bottom,
                },
                col(0.66, 0.72, 0.84, 1.0),
            );
            let shown_q = if self.search.is_empty() {
                "Search any app on this PC... (type & press Enter)"
            } else {
                self.search.as_str()
            };
            draw_txt(
                shown_q,
                &self.fmt_small,
                RectF {
                    left: search_r.left + 34.0,
                    top: search_r.top,
                    right: search_r.right - 30.0,
                    bottom: search_r.bottom,
                },
                if self.search.is_empty() {
                    col(0.58, 0.62, 0.72, 1.0)
                } else {
                    col(0.97, 0.98, 1.0, 1.0)
                },
            );
            self.hits.push(HitItem {
                rect: search_r,
                action: Action::FocusSearch,
            });
            if !self.search.is_empty() {
                let clr_r = RectF {
                    left: search_r.right - 28.0,
                    top: search_r.top + 4.0,
                    right: search_r.right - 4.0,
                    bottom: search_r.bottom - 4.0,
                };
                draw_txt("\u{E711}", &self.fmt_icon, clr_r, col(0.76, 0.80, 0.88, 1.0));
                self.hits.push(HitItem {
                    rect: clr_r,
                    action: Action::ClearSearch,
                });
            }

            // Sign In / Signed-In Account (Clerk via Koko-website loopback handoff) pill
            let signed_in_label = self
                .store
                .clerk_name
                .as_deref()
                .or(self.store.clerk_email.as_deref());
            let is_signed_in = signed_in_label.is_some();
            fill_rr(
                login_r,
                8.0,
                if is_signed_in {
                    col(0.18, 0.72, 0.46, 0.22)
                } else {
                    col(0.55, 0.36, 0.95, 0.20)
                },
            );
            stroke_rr(
                login_r,
                8.0,
                if is_signed_in {
                    col(0.28, 0.88, 0.58, 0.52)
                } else {
                    col(0.68, 0.52, 1.0, 0.45)
                },
                1.0,
            );
            draw_txt(
                "\u{E77B}",
                &self.fmt_icon,
                RectF {
                    left: login_r.left + 4.0,
                    top: login_r.top,
                    right: login_r.left + 28.0,
                    bottom: login_r.bottom,
                },
                if is_signed_in {
                    col(0.46, 0.96, 0.70, 1.0)
                } else {
                    col(0.82, 0.68, 1.0, 1.0)
                },
            );
            let login_text = match signed_in_label {
                Some(n) => n.chars().take(10).collect::<String>(),
                None => "Sign In".to_string(),
            };
            draw_txt(
                &login_text,
                &self.fmt_btn,
                RectF {
                    left: login_r.left + 24.0,
                    top: login_r.top,
                    right: login_r.right - 4.0,
                    bottom: login_r.bottom,
                },
                col(0.96, 0.94, 1.0, 1.0),
            );
            self.hits.push(HitItem {
                rect: login_r,
                action: Action::OpenWebsiteLogin,
            });

            // Buy me a coffee pill
            fill_rr(coffee_r, 8.0, col(0.98, 0.72, 0.18, 0.18));
            stroke_rr(coffee_r, 8.0, col(0.98, 0.76, 0.24, 0.50), 1.0);
            draw_txt(
                "\u{EC32}",
                &self.fmt_icon,
                RectF {
                    left: coffee_r.left + 6.0,
                    top: coffee_r.top,
                    right: coffee_r.left + 30.0,
                    bottom: coffee_r.bottom,
                },
                col(1.0, 0.82, 0.28, 1.0),
            );
            draw_txt(
                "Buy me a coffee",
                &self.fmt_btn,
                RectF {
                    left: coffee_r.left + 28.0,
                    top: coffee_r.top,
                    right: coffee_r.right - 6.0,
                    bottom: coffee_r.bottom,
                },
                col(1.0, 0.92, 0.66, 1.0),
            );
            self.hits.push(HitItem {
                rect: coffee_r,
                action: Action::OpenBuyCoffee,
            });

            // ── QUICK ICON ROW (All key features together at top — no sub-pages) ──
            let style_lbl = match self.store.collapsed_style {
                CollapsedStyle::Standard => "Standard",
                CollapsedStyle::EyesOnly => "Eyes",
                CollapsedStyle::ThinBar => "Thin",
            };
            let qrow_y = bar_h + 10.0;
            let qrow_h = 34.0;
            let quick_items: [(&str, String, D2D1_COLOR_F, bool, Action); 7] = [
                (
                    "\u{E7F4}",
                    format!("Pill: {style_lbl}"),
                    col(0.45, 0.72, 1.0, 1.0),
                    true,
                    Action::CycleStyle,
                ),
                (
                    "\u{E790}",
                    self.store.pet_skin.label().to_string(),
                    col(0.98, 0.56, 0.28, 1.0),
                    true,
                    Action::CycleSkin,
                ),
                (
                    "\u{E706}",
                    "Ambient".to_string(),
                    col(0.98, 0.80, 0.30, 1.0),
                    self.store.ambient_light_enabled,
                    Action::ToggleAmbient,
                ),
                (
                    "\u{E72E}",
                    "Lock".to_string(),
                    col(0.32, 0.88, 0.62, 1.0),
                    self.store.is_locked,
                    Action::ToggleLock,
                ),
                (
                    "\u{E720}",
                    "Voice".to_string(),
                    col(0.96, 0.36, 0.44, 1.0),
                    self.store.voice_tts_enabled,
                    Action::ToggleVoice,
                ),
                (
                    "\u{E7E8}",
                    "Startup".to_string(),
                    col(0.42, 0.82, 0.98, 1.0),
                    self.store.run_at_startup,
                    Action::ToggleStartup,
                ),
                (
                    "\u{E8B7}",
                    "Models".to_string(),
                    col(0.76, 0.62, 1.0, 1.0),
                    is_model_installed(),
                    Action::OpenModelsDir,
                ),
            ];
            let gap = 8.0;
            let qw = ((w - pad * 2.0) - gap * (quick_items.len() as f32 - 1.0))
                / (quick_items.len() as f32);
            for (i, (glyph, lbl, ic_col, active, act)) in quick_items.iter().enumerate() {
                let x0 = pad + (i as f32) * (qw + gap);
                let r = RectF {
                    left: x0,
                    top: qrow_y,
                    right: x0 + qw,
                    bottom: qrow_y + qrow_h,
                };
                fill_rr(
                    r,
                    8.0,
                    if *active {
                        col(ic_col.r, ic_col.g, ic_col.b, 0.16)
                    } else {
                        col(0.145, 0.145, 0.185, 1.0)
                    },
                );
                stroke_rr(
                    r,
                    8.0,
                    if *active {
                        col(ic_col.r, ic_col.g, ic_col.b, 0.45)
                    } else {
                        col(1.0, 1.0, 1.0, 0.08)
                    },
                    1.0,
                );
                draw_txt(
                    glyph,
                    &self.fmt_icon,
                    RectF {
                        left: r.left + 6.0,
                        top: r.top,
                        right: r.left + 28.0,
                        bottom: r.bottom,
                    },
                    *ic_col,
                );
                draw_txt(
                    lbl,
                    &self.fmt_small,
                    RectF {
                        left: r.left + 28.0,
                        top: r.top,
                        right: r.right - 6.0,
                        bottom: r.bottom,
                    },
                    col(0.95, 0.97, 1.0, 1.0),
                );
                self.hits.push(HitItem {
                    rect: r,
                    action: act.clone(),
                });
            }

            // ── SEARCH RESULTS OR ALL SETTINGS 2-COLUMN GRID ──
            let body_top = qrow_y + qrow_h + 14.0;
            let matches: Vec<(String, String)> = self
                .filtered_apps()
                .into_iter()
                .map(|a| (a.name.clone(), a.path.clone()))
                .collect();
            if !self.search.trim().is_empty() {
                draw_txt(
                    &format!("Apps matching \"{}\" ({} found)", self.search.trim(), matches.len()),
                    &self.fmt_body,
                    RectF {
                        left: pad,
                        top: body_top,
                        right: w - pad,
                        bottom: body_top + 24.0,
                    },
                    col(0.76, 0.82, 0.94, 1.0),
                );
                if matches.is_empty() {
                    draw_txt(
                        "No matching Start Menu / Desktop apps found.",
                        &self.fmt_small,
                        RectF {
                            left: pad,
                            top: body_top + 34.0,
                            right: w - pad,
                            bottom: body_top + 60.0,
                        },
                        col(0.62, 0.66, 0.76, 1.0),
                    );
                } else {
                    for (i, (app_name, app_path)) in matches.iter().enumerate() {
                        let y0 = body_top + 30.0 + (i as f32) * 50.0;
                        let card = RectF {
                            left: pad,
                            top: y0,
                            right: w - pad,
                            bottom: y0 + 44.0,
                        };
                        fill_rr(card, 8.0, col(0.155, 0.155, 0.195, 1.0));
                        stroke_rr(
                            card,
                            8.0,
                            if i == 0 {
                                col(0.38, 0.72, 1.0, 0.55)
                            } else {
                                col(1.0, 1.0, 1.0, 0.07)
                            },
                            1.0,
                        );
                        draw_txt(
                            "\u{E71D}",
                            &self.fmt_icon,
                            RectF {
                                left: card.left + 10.0,
                                top: card.top,
                                right: card.left + 36.0,
                                bottom: card.bottom,
                            },
                            col(0.45, 0.76, 1.0, 1.0),
                        );
                        draw_txt(
                            app_name,
                            &self.fmt_body,
                            RectF {
                                left: card.left + 40.0,
                                top: card.top,
                                right: card.right - 96.0,
                                bottom: card.bottom,
                            },
                            col(0.96, 0.98, 1.0, 1.0),
                        );
                        let open_btn = RectF {
                            left: card.right - 80.0,
                            top: card.top + 9.0,
                            right: card.right - 12.0,
                            bottom: card.bottom - 9.0,
                        };
                        fill_rr(open_btn, 6.0, col(0.32, 0.68, 0.98, 0.25));
                        draw_txt("Launch", &self.fmt_btn, open_btn, col(0.97, 0.99, 1.0, 1.0));
                        self.hits.push(HitItem {
                            rect: card,
                            action: Action::LaunchApp(app_path.clone()),
                        });
                    }
                }
            } else {
                // Unified 2-column grid of EVERY setting (no sub-pages!)
                let col_gap = 12.0;
                let col_w = (w - pad * 2.0 - col_gap) * 0.5;
                let row_h = 48.0;
                let row_gap = 8.0;

                let draw_toggle =
                    |hits: &mut Vec<HitItem>,
                     ci: usize,
                     ri: usize,
                     glyph: &str,
                     ic_col: D2D1_COLOR_F,
                     title: &str,
                     on: bool,
                     act: Action| {
                        let x0 = pad + (ci as f32) * (col_w + col_gap);
                        let y0 = body_top + (ri as f32) * (row_h + row_gap);
                        if y0 + row_h > h - 6.0 {
                            return;
                        }
                        let card = RectF {
                            left: x0,
                            top: y0,
                            right: x0 + col_w,
                            bottom: y0 + row_h,
                        };
                        fill_rr(card, 8.0, col(0.15, 0.15, 0.19, 1.0));
                        stroke_rr(card, 8.0, col(1.0, 1.0, 1.0, 0.06), 1.0);
                        draw_txt(
                            glyph,
                            &self.fmt_icon,
                            RectF {
                                left: card.left + 8.0,
                                top: card.top,
                                right: card.left + 32.0,
                                bottom: card.bottom,
                            },
                            ic_col,
                        );
                        draw_txt(
                            title,
                            &self.fmt_body,
                            RectF {
                                left: card.left + 36.0,
                                top: card.top,
                                right: card.right - 66.0,
                                bottom: card.bottom,
                            },
                            col(0.95, 0.97, 1.0, 1.0),
                        );
                        let sw = RectF {
                            left: card.right - 56.0,
                            top: card.top + 14.0,
                            right: card.right - 14.0,
                            bottom: card.bottom - 14.0,
                        };
                        if on {
                            fill_rr(sw, 10.0, col(0.32, 0.70, 0.98, 1.0));
                            brush.SetColor(&col(0.08, 0.09, 0.12, 1.0));
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: Vector2 {
                                        x: sw.right - 10.0,
                                        y: (sw.top + sw.bottom) * 0.5,
                                    },
                                    radiusX: 6.0,
                                    radiusY: 6.0,
                                },
                                &brush,
                            );
                        } else {
                            fill_rr(sw, 10.0, col(0.22, 0.22, 0.28, 1.0));
                            stroke_rr(sw, 10.0, col(0.62, 0.65, 0.74, 0.75), 1.1);
                            brush.SetColor(&col(0.75, 0.78, 0.85, 1.0));
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: Vector2 {
                                        x: sw.left + 10.0,
                                        y: (sw.top + sw.bottom) * 0.5,
                                    },
                                    radiusX: 5.5,
                                    radiusY: 5.5,
                                },
                                &brush,
                            );
                        }
                        hits.push(HitItem {
                            rect: card,
                            action: act,
                        });
                    };

                let draw_btn =
                    |hits: &mut Vec<HitItem>,
                     ci: usize,
                     ri: usize,
                     glyph: &str,
                     ic_col: D2D1_COLOR_F,
                     title: &str,
                     btn_lbl: &str,
                     act: Action| {
                        let x0 = pad + (ci as f32) * (col_w + col_gap);
                        let y0 = body_top + (ri as f32) * (row_h + row_gap);
                        if y0 + row_h > h - 6.0 {
                            return;
                        }
                        let card = RectF {
                            left: x0,
                            top: y0,
                            right: x0 + col_w,
                            bottom: y0 + row_h,
                        };
                        fill_rr(card, 8.0, col(0.15, 0.15, 0.19, 1.0));
                        stroke_rr(card, 8.0, col(1.0, 1.0, 1.0, 0.06), 1.0);
                        draw_txt(
                            glyph,
                            &self.fmt_icon,
                            RectF {
                                left: card.left + 8.0,
                                top: card.top,
                                right: card.left + 32.0,
                                bottom: card.bottom,
                            },
                            ic_col,
                        );
                        draw_txt(
                            title,
                            &self.fmt_body,
                            RectF {
                                left: card.left + 36.0,
                                top: card.top,
                                right: card.right - 118.0,
                                bottom: card.bottom,
                            },
                            col(0.95, 0.97, 1.0, 1.0),
                        );
                        let btn = RectF {
                            left: card.right - 108.0,
                            top: card.top + 10.0,
                            right: card.right - 12.0,
                            bottom: card.bottom - 10.0,
                        };
                        fill_rr(btn, 6.0, col(1.0, 1.0, 1.0, 0.09));
                        stroke_rr(btn, 6.0, col(1.0, 1.0, 1.0, 0.14), 1.0);
                        draw_txt(btn_lbl, &self.fmt_btn, btn, col(0.97, 0.98, 1.0, 1.0));
                        hits.push(HitItem {
                            rect: card,
                            action: act,
                        });
                    };

                // Column 0
                draw_btn(&mut self.hits, 0, 0, "\u{E7F4}", col(0.45, 0.72, 1.0, 1.0), "Collapsed Style", style_lbl, Action::CycleStyle);
                draw_btn(&mut self.hits, 0, 1, "\u{E790}", col(0.98, 0.56, 0.28, 1.0), "Pet Skin", self.store.pet_skin.label(), Action::CycleSkin);
                draw_btn(&mut self.hits, 0, 2, "\u{E771}", col(0.76, 0.58, 1.0, 1.0), "Theme Preset", self.store.theme_preset.label(), Action::CycleTheme);
                draw_toggle(&mut self.hits, 0, 3, "\u{E706}", col(0.98, 0.80, 0.30, 1.0), "Ambient Light", self.store.ambient_light_enabled, Action::ToggleAmbient);
                draw_toggle(&mut self.hits, 0, 4, "\u{E9D9}", col(0.42, 0.82, 0.98, 1.0), "Stats in Pill", self.store.stats_in_pill, Action::ToggleStatsInPill);
                draw_toggle(&mut self.hits, 0, 5, "\u{E753}", col(0.98, 0.74, 0.34, 1.0), "Weather in Pill", self.store.weather_in_pill, Action::ToggleWeatherInPill);
                draw_toggle(&mut self.hits, 0, 6, "\u{EA8F}", col(0.96, 0.52, 0.52, 1.0), "Notification Popups", self.store.notif_popup_enabled, Action::ToggleNotifPopup);
                draw_btn(&mut self.hits, 0, 7, "\u{E72C}", col(0.72, 0.78, 0.90, 1.0), "Reset Position", "Reorient", Action::ResetWindowPos);

                // Column 1
                draw_toggle(&mut self.hits, 1, 0, "\u{E72E}", col(0.32, 0.88, 0.62, 1.0), "Lock Position", self.store.is_locked, Action::ToggleLock);
                draw_toggle(&mut self.hits, 1, 1, "\u{E7E8}", col(0.42, 0.82, 0.98, 1.0), "Run at Startup", self.store.run_at_startup, Action::ToggleStartup);
                draw_toggle(&mut self.hits, 1, 2, "\u{E77F}", col(0.84, 0.64, 1.0, 1.0), "Clipboard History", self.store.clipboard_capture_enabled, Action::ToggleClipboard);
                draw_toggle(&mut self.hits, 1, 3, "\u{E7BA}", col(0.99, 0.62, 0.28, 1.0), "System Alerts", self.store.alerts_enabled, Action::ToggleAlerts);
                draw_toggle(&mut self.hits, 1, 4, "\u{E8BD}", col(0.34, 0.86, 0.74, 1.0), "Koko Talk (Gen-Z)", self.store.koko_talk_enabled, Action::ToggleTalk);
                draw_toggle(&mut self.hits, 1, 5, "\u{E720}", col(0.96, 0.36, 0.44, 1.0), "Voice TTS", self.store.voice_tts_enabled, Action::ToggleVoice);
                draw_toggle(&mut self.hits, 1, 6, "\u{E767}", col(0.98, 0.78, 0.34, 1.0), "Sound Effects", self.store.sound_fx_enabled, Action::ToggleSfx);
                draw_btn(&mut self.hits, 1, 7, "\u{E916}", col(0.45, 0.72, 1.0, 1.0), "Focus Timer", &format!("{} min", self.store.focus_minutes), Action::CycleFocusMins);
                draw_btn(&mut self.hits, 1, 8, "\u{E8BD}", col(0.76, 0.58, 1.0, 1.0), "Interaction Freq", self.store.interact_freq.label(), Action::CycleFreq);
            }

            let _ = rt.EndDraw(None, None);
        }
    }
}

thread_local! {
    static SETTINGS_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

/// Updates the open Settings window store (e.g. immediately after Clerk loopback sign-in).
pub fn refresh_settings_window(store: KokoStore) {
    SETTINGS_HWND.with(|c| {
        if let Some(hwnd) = *c.borrow() {
            unsafe {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Rc<RefCell<SettingsState>>;
                if !ptr.is_null() {
                    if let Ok(mut st) = (*ptr).try_borrow_mut() {
                        st.store = store;
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
    });
}

/// Opens (or brings to front) the unified Koko Settings & App Search window.
pub fn open_settings_window(
    island_hwnd: HWND,
    notify_msg: u32,
    auth_notify_msg: u32,
    store: KokoStore,
) {
    if let Some(existing) = SETTINGS_HWND.with(|c| *c.borrow()) {
        unsafe {
            let _ = ShowWindow(existing, SW_SHOW);
            let _ = SetForegroundWindow(existing);
        }
        return;
    }

    let Ok(hinstance) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: hinstance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: SETTINGS_CLASS,
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let Ok(state) = SettingsState::new(island_hwnd, notify_msg, auth_notify_msg, store) else {
        return;
    };
    let boxed = Box::new(Rc::new(RefCell::new(state)));
    let raw = Box::into_raw(boxed);

    let (x, y) = unsafe {
        let sx = GetSystemMetrics(SM_CXSCREEN);
        let sy = GetSystemMetrics(SM_CYSCREEN);
        (((sx - WIN_W) / 2).max(0), ((sy - WIN_H) / 2).max(0))
    };

    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            SETTINGS_CLASS,
            w!("Koko Settings"),
            WS_OVERLAPPEDWINDOW,
            if x == 0 { CW_USEDEFAULT } else { x },
            if y == 0 { CW_USEDEFAULT } else { y },
            WIN_W,
            WIN_H,
            None,
            None,
            Some(hinstance.into()),
            Some(raw as *const _),
        )
    };
    let Ok(hwnd) = hwnd else {
        unsafe {
            drop(Box::from_raw(raw));
        }
        return;
    };
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    SETTINGS_HWND.with(|c| *c.borrow_mut() = Some(hwnd));
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Rc<RefCell<SettingsState>>;
    if ptr.is_null() {
        return windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if let Ok(st) = (*ptr).try_borrow_mut() {
                if let Some(rt) = &st.rt {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    let _ = rt.Resize(&D2D_SIZE_U {
                        width: (rc.right - rc.left).max(1) as u32,
                        height: (rc.bottom - rc.top).max(1) as u32,
                    });
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_PAINT => {
            if let Ok(mut st) = (*ptr).try_borrow_mut() {
                st.render(hwnd);
            }
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let dpi = GetDpiForWindow(hwnd).max(96) as f32;
            let scale = dpi / 96.0;
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if let Ok(mut st) = (*ptr).try_borrow_mut() {
                st.handle_click(hwnd, x, y);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if let Ok(mut st) = (*ptr).try_borrow_mut() {
                    st.handle_char(hwnd, ch);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Ok(mut st) = (*ptr).try_borrow_mut() {
                st.handle_keydown(hwnd, wparam.0 as u32);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            SETTINGS_HWND.with(|c| *c.borrow_mut() = None);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            LRESULT(0)
        }
        _ => windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
