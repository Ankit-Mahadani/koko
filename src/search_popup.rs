//! Spotlight-style instant app launcher popup (Win32 + Direct2D).
//! Opens only a sleek floating search bar — never opens the Settings window.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, InvalidateRect, SetWindowRgn};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, LoadCursorW, RegisterClassW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST,
    IDC_ARROW, SM_CXSCREEN, SWP_NOMOVE, SWP_NOZORDER, SW_SHOW, WM_ACTIVATE, WM_CHAR, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_NCCREATE, WM_PAINT, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_numerics::Vector2;

use crate::settings::ThemePreset;

const POPUP_CLASS: PCWSTR = w!("KokoQuickSearchPopup");
const POPUP_W: i32 = 340;
const BAR_H: f32 = 38.0;
const ROW_H: f32 = 32.0;
const MAX_RESULTS: usize = 5;

#[derive(Debug, Clone)]
struct AppEntry {
    name: String,
    lower: String,
    path: String,
}

fn cached_apps() -> &'static Vec<AppEntry> {
    static CACHE: OnceLock<Vec<AppEntry>> = OnceLock::new();
    CACHE.get_or_init(index_pc_apps)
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
        collect_shortcuts(&PathBuf::from(pd).join("Microsoft/Windows/Start Menu/Programs"), 0, &mut out);
    }
    if let Some(ad) = std::env::var_os("APPDATA") {
        collect_shortcuts(&PathBuf::from(ad).join("Microsoft/Windows/Start Menu/Programs"), 0, &mut out);
    }
    if let Some(up) = std::env::var_os("USERPROFILE") {
        collect_shortcuts(&PathBuf::from(up).join("Desktop"), 0, &mut out);
    }
    out.sort_by(|a, b| a.lower.cmp(&b.lower));
    out.dedup_by(|a, b| a.lower == b.lower);
    out
}

fn col(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

struct PopupState {
    query: String,
    theme: ThemePreset,
    icon_cache: HashMap<String, Option<ID2D1Bitmap>>,
    d2d: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    fmt_query: IDWriteTextFormat,
    fmt_row: IDWriteTextFormat,
    fmt_sub: IDWriteTextFormat,
    fmt_center: IDWriteTextFormat,
}

impl PopupState {
    fn new(theme: ThemePreset) -> windows::core::Result<Self> {
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let make_fmt = |size: f32, weight, align| -> windows::core::Result<IDWriteTextFormat> {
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
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(f)
            }
        };
        Ok(Self {
            query: String::new(),
            theme,
            icon_cache: HashMap::new(),
            d2d,
            rt: None,
            brush: None,
            fmt_query: make_fmt(13.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            fmt_row: make_fmt(12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            fmt_sub: make_fmt(9.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?,
            fmt_center: make_fmt(11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?,
        })
    }

    fn get_app_icon(&mut self, rt: &ID2D1HwndRenderTarget, name: &str) -> Option<ID2D1Bitmap> {
        let key = name.to_ascii_lowercase();
        if let Some(cached) = self.icon_cache.get(&key) {
            return cached.clone();
        }
        let img = crate::providers::icons::resolve_app_icon(name, 24);
        let bmp = img.and_then(|ic| {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            unsafe {
                rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: ic.width,
                        height: ic.height,
                    },
                    Some(ic.bgra.as_ptr().cast()),
                    ic.width * 4,
                    &props,
                )
                .ok()
            }
        });
        self.icon_cache.insert(key, bmp.clone());
        bmp
    }

    fn theme_colors(&self) -> (D2D1_COLOR_F, (f32, f32, f32)) {
        match self.theme {
            ThemePreset::Obsidian => (col(0.032, 0.036, 0.052, 1.0), (0.58, 0.78, 1.0)),
            ThemePreset::Frosted => (col(0.085, 0.105, 0.155, 1.0), (0.84, 0.92, 1.0)),
            ThemePreset::Neon => (col(0.024, 0.032, 0.092, 1.0), (0.28, 0.88, 1.0)),
            ThemePreset::Rose => (col(0.105, 0.036, 0.072, 1.0), (1.0, 0.42, 0.68)),
            ThemePreset::Glassmorphism => (col(0.075, 0.082, 0.155, 1.0), (0.76, 0.84, 1.0)),
            ThemePreset::Violet => (col(0.052, 0.030, 0.108, 1.0), (0.72, 0.46, 1.0)),
            ThemePreset::Emerald => (col(0.022, 0.068, 0.054, 1.0), (0.18, 0.94, 0.62)),
        }
    }

    fn matches(&self) -> Vec<&'static AppEntry> {
        let q = self.query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        // Rank prefix matches first, then substring matches.
        let mut prefix = Vec::new();
        let mut sub = Vec::new();
        for a in cached_apps() {
            if a.lower.starts_with(&q) {
                prefix.push(a);
            } else if a.lower.contains(&q) {
                sub.push(a);
            }
        }
        prefix.into_iter().chain(sub).take(MAX_RESULTS).collect()
    }

    fn target_height(&self) -> f32 {
        let n = self.matches().len();
        if n == 0 {
            BAR_H
        } else {
            BAR_H + 8.0 + (n as f32) * ROW_H + 8.0
        }
    }

    fn resize_to_matches(&mut self, hwnd: HWND) {
        let dpi = unsafe { GetDpiForWindow(hwnd).max(96) as f32 };
        let scale = dpi / 96.0;
        let h_px = (self.target_height() * scale).round() as i32;
        let w_px = (POPUP_W as f32 * scale).round() as i32;
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, w_px, h_px, SWP_NOMOVE | SWP_NOZORDER);
            let rgn = CreateRoundRectRgn(0, 0, w_px + 1, h_px + 1, (16.0 * scale) as i32, (16.0 * scale) as i32);
            let _ = SetWindowRgn(hwnd, Some(rgn), true);
            if let Some(rt) = &self.rt {
                let _ = rt.Resize(&D2D_SIZE_U {
                    width: w_px.max(1) as u32,
                    height: h_px.max(1) as u32,
                });
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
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

    fn launch_and_close(&self, hwnd: HWND, path: &str) {
        let path_w = HSTRING::from(path);
        unsafe {
            let _ = ShellExecuteW(
                None,
                w!("open"),
                &path_w,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOW,
            );
            let _ = DestroyWindow(hwnd);
        }
    }

    fn render(&mut self, hwnd: HWND) {
        if self.ensure_rt(hwnd).is_err() {
            return;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd).max(96) as f32 };
        let scale = dpi / 96.0;
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
        }
        let w = (rc.right - rc.left) as f32 / scale;
        let h = (rc.bottom - rc.top) as f32 / scale;
        let matches = self.matches();

        let (Some(rt), Some(brush)) = (self.rt.clone(), self.brush.clone()) else {
            return;
        };

        let draw_txt = |s: &str, fmt: &IDWriteTextFormat, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F| unsafe {
            brush.SetColor(&c);
            let wide: Vec<u16> = s.encode_utf16().collect();
            rt.DrawText(
                &wide,
                fmt,
                &D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                &brush,
                Default::default(),
                Default::default(),
            );
        };

        let (bg, (ar, ag, ab)) = self.theme_colors();
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&bg));

            // Outer theme-matched luminous border
            brush.SetColor(&col(ar, ag, ab, 0.52));
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: 0.75, top: 0.75, right: w - 0.75, bottom: h - 0.75 },
                    radiusX: 12.0,
                    radiusY: 12.0,
                },
                &brush,
                1.2,
                None,
            );

            // Magnifying glass icon on left (theme-accented)
            let ix = 22.0;
            let iy = BAR_H * 0.5;
            brush.SetColor(&col(ar, ag, ab, 0.96));
            rt.DrawEllipse(
                &D2D1_ELLIPSE { point: Vector2 { x: ix - 1.2, y: iy - 1.2 }, radiusX: 5.2, radiusY: 5.2 },
                &brush,
                1.6,
                None,
            );
            rt.DrawLine(
                Vector2 { x: ix + 2.5, y: iy + 2.5 },
                Vector2 { x: ix + 6.8, y: iy + 6.8 },
                &brush,
                1.7,
                None,
            );

            // Query text or placeholder
            let (shown, c) = if self.query.is_empty() {
                ("Search apps...", col(0.72, 0.76, 0.84, 0.72))
            } else {
                (self.query.as_str(), col(0.98, 0.99, 1.0, 1.0))
            };
            draw_txt(shown, &self.fmt_query, 40.0, 0.0, w - 54.0, BAR_H, c);

            // Subtle centered ESC keycap badge on right of search bar
            let esc_l = w - 42.0;
            let esc_r = w - 10.0;
            let esc_t = (BAR_H - 18.0) * 0.5;
            let esc_b = esc_t + 18.0;
            brush.SetColor(&col(1.0, 1.0, 1.0, 0.08));
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: esc_l, top: esc_t, right: esc_r, bottom: esc_b },
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                &brush,
            );
            brush.SetColor(&col(1.0, 1.0, 1.0, 0.16));
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: esc_l, top: esc_t, right: esc_r, bottom: esc_b },
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                &brush,
                1.0,
                None,
            );
            draw_txt("ESC", &self.fmt_sub, esc_l, esc_t, esc_r, esc_b, col(0.86, 0.89, 0.94, 0.82));

            if !matches.is_empty() {
                brush.SetColor(&col(1.0, 1.0, 1.0, 0.10));
                rt.DrawLine(
                    Vector2 { x: 12.0, y: BAR_H },
                    Vector2 { x: w - 12.0, y: BAR_H },
                    &brush,
                    1.0,
                    None,
                );
                for (i, app) in matches.iter().enumerate() {
                    let y0 = BAR_H + 6.0 + (i as f32) * ROW_H;
                    let row_b = y0 + ROW_H - 2.0;
                    if i == 0 {
                        brush.SetColor(&col(ar, ag, ab, 0.18));
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: 8.0, top: y0, right: w - 8.0, bottom: row_b },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            },
                            &brush,
                        );
                        brush.SetColor(&col(ar, ag, ab, 0.42));
                        rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: 8.0, top: y0, right: w - 8.0, bottom: row_b },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            },
                            &brush,
                            1.0,
                            None,
                        );
                    }
                    // Original app logo icon (fallback to centered initial if unavailable)
                    let ic_l = 14.0;
                    let ic_sz = 20.0;
                    let ic_t = y0 + (ROW_H - 2.0 - ic_sz) * 0.5;
                    let ic_r = ic_l + ic_sz;
                    let ic_b = ic_t + ic_sz;
                    if let Some(bmp) = self.get_app_icon(&rt, &app.name) {
                        let dst = D2D_RECT_F { left: ic_l, top: ic_t, right: ic_r, bottom: ic_b };
                        rt.DrawBitmap(&bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    } else {
                        brush.SetColor(&col(ar, ag, ab, if i == 0 { 0.30 } else { 0.16 }));
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: ic_l, top: ic_t, right: ic_r, bottom: ic_b },
                                radiusX: 5.0,
                                radiusY: 5.0,
                            },
                            &brush,
                        );
                        let initial = app.name.chars().next().unwrap_or('A').to_ascii_uppercase().to_string();
                        draw_txt(&initial, &self.fmt_center, ic_l, ic_t, ic_r, ic_b, col(1.0, 1.0, 1.0, 0.96));
                    }

                    draw_txt(&app.name, &self.fmt_row, 42.0, y0, w - 62.0, row_b, col(0.97, 0.98, 1.0, 0.98));
                    if i == 0 {
                        let el = w - 54.0;
                        let er = w - 14.0;
                        let et = y0 + 6.0;
                        let eb = row_b - 6.0;
                        brush.SetColor(&col(ar, ag, ab, 0.24));
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: el, top: et, right: er, bottom: eb },
                                radiusX: 5.0,
                                radiusY: 5.0,
                            },
                            &brush,
                        );
                        draw_txt("Enter", &self.fmt_sub, el, et, er, eb, col(1.0, 1.0, 1.0, 0.95));
                    }
                }
            }

            let _ = rt.EndDraw(None, None);
        }
    }
}

thread_local! {
    static SEARCH_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

/// Opens the standalone Spotlight-style quick search bar popup centered on the island.
pub fn open_search_popup(owner: HWND, theme: ThemePreset) {
    // Warm up the cache once so subsequent opens are instant.
    let _ = cached_apps();

    if let Some(existing) = SEARCH_HWND.with(|c| *c.borrow()) {
        unsafe {
            let ptr = GetWindowLongPtrW(existing, GWLP_USERDATA) as *mut Rc<RefCell<PopupState>>;
            if !ptr.is_null() {
                if let Ok(mut st) = (*ptr).try_borrow_mut() {
                    st.theme = theme;
                }
            }
            let _ = InvalidateRect(Some(existing), None, false);
            let _ = ShowWindow(existing, SW_SHOW);
            let _ = SetForegroundWindow(existing);
        }
        return;
    }

    let Ok(hinstance) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(search_wnd_proc),
        hInstance: hinstance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: POPUP_CLASS,
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let Ok(state) = PopupState::new(theme) else {
        return;
    };
    let raw = Box::into_raw(Box::new(Rc::new(RefCell::new(state))));
    let mut owner_rc = RECT::default();
    let (x, y) = if unsafe { GetWindowRect(owner, &mut owner_rc) }.is_ok() {
        let cx = (owner_rc.left + owner_rc.right) / 2;
        ((cx - POPUP_W / 2).max(0), (owner_rc.top + 48).max(8))
    } else {
        let sx = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        (((sx - POPUP_W) / 2).max(0), 60)
    };

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            POPUP_CLASS,
            w!("Koko Quick Search"),
            WS_POPUP,
            x,
            y,
            POPUP_W,
            BAR_H as i32,
            None,
            None,
            Some(hinstance.into()),
            Some(raw as *const _),
        )
    }) else {
        unsafe { drop(Box::from_raw(raw)); }
        return;
    };

    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, POPUP_W + 1, BAR_H as i32 + 1, 16, 16);
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    SEARCH_HWND.with(|c| *c.borrow_mut() = Some(hwnd));
}

unsafe extern "system" fn search_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Rc<RefCell<PopupState>>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            if let Ok(mut st) = (*ptr).try_borrow_mut() {
                st.render(hwnd);
            }
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if !ch.is_control() {
                    if let Ok(mut st) = (*ptr).try_borrow_mut() {
                        if st.query.chars().count() < 48 {
                            st.query.push(ch);
                            st.resize_to_matches(hwnd);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wparam.0 as u32 {
                0x1B => {
                    // Escape -> close
                    let _ = DestroyWindow(hwnd);
                }
                0x08 => {
                    // Backspace
                    if let Ok(mut st) = (*ptr).try_borrow_mut() {
                        st.query.pop();
                        st.resize_to_matches(hwnd);
                    }
                }
                0x0D => {
                    // Enter -> launch first match
                    let first = (*ptr)
                        .try_borrow()
                        .ok()
                        .and_then(|st| st.matches().first().map(|a| a.path.clone()));
                    if let Some(path) = first {
                        if let Ok(st) = (*ptr).try_borrow() {
                            st.launch_and_close(hwnd, &path);
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let dpi = GetDpiForWindow(hwnd).max(96) as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / (dpi / 96.0);
            if y > BAR_H + 8.0 {
                let row = ((y - (BAR_H + 8.0)) / ROW_H) as usize;
                let path_opt = (*ptr)
                    .try_borrow()
                    .ok()
                    .and_then(|st| st.matches().get(row).map(|a| a.path.clone()));
                if let Some(path) = path_opt {
                    if let Ok(st) = (*ptr).try_borrow() {
                        st.launch_and_close(hwnd, &path);
                    }
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == 0 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            SEARCH_HWND.with(|c| *c.borrow_mut() = None);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
