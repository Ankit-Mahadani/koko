//! Dedicated Windows 11-style Koko Settings & Fast App Search window (native Win32 + Direct2D).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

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
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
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
    CreateWindowExW, GetClientRect, GetSystemMetrics, GetWindowLongPtrW, LoadCursorW, LoadIconW,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    CREATESTRUCTW, CW_USEDEFAULT, GWLP_USERDATA, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW,
    WM_CHAR, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_NCCREATE, WM_PAINT,
    WM_SIZE, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows_numerics::Vector2;

use crate::providers::agent::{
    is_local_model_installed, is_model_installed, is_preset_installed, models_dir,
    resolve_local_model_spec, LOCAL_MODEL_PRESETS,
};
use crate::providers::converter::{
    execute_conversion, pick_files_dialog, pick_save_dialog, suggest_conversions,
};
use crate::providers::privacy::set_startup_enabled;
use crate::providers::voice::{
    ensure_kokoro_setup_async, is_kokoro_models_present, kokoro_setup_status, KokoroSetupStatus,
};
use crate::settings::{
    AiProvider, AmbientStyle, CollapsedStyle, InteractionFreq, KokoStore, ThemePreset, VoiceEngine,
};

const SETTINGS_CLASS: PCWSTR = w!("KokoSettingsWindow");
const KOKO_SUPPORT_URL: &str = "https://kokopet.vercel.app/support/";
const SETTINGS_WALLPAPER_PNG: &[u8] = include_bytes!("../assets/settings_wallpaper.png");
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsPage {
    Home,
    Personalization,
    System,
    Voice,
    Ai,
    Apps,
    Converter,
}

impl SettingsPage {
    const ALL: [Self; 7] = [
        Self::Home,
        Self::Personalization,
        Self::System,
        Self::Voice,
        Self::Ai,
        Self::Apps,
        Self::Converter,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Personalization => "Personalization",
            Self::System => "System",
            Self::Voice => "Voice & Audio",
            Self::Ai => "AI & Models",
            Self::Apps => "Focus & Apps",
            Self::Converter => "File Converter",
        }
    }

    fn icon(self) -> (&'static str, D2D1_COLOR_F) {
        match self {
            Self::Home => ("\u{E80F}", col(0.98, 0.62, 0.28, 1.0)),
            Self::Personalization => ("\u{E771}", col(0.76, 0.58, 1.0, 1.0)),
            Self::System => ("\u{E7F8}", col(0.38, 0.78, 1.0, 1.0)),
            Self::Voice => ("\u{E720}", col(0.96, 0.42, 0.52, 1.0)),
            Self::Ai => ("\u{E99A}", col(0.54, 0.66, 1.0, 1.0)),
            Self::Apps => ("\u{E71D}", col(0.34, 0.88, 0.62, 1.0)),
            Self::Converter => ("\u{E8AB}", col(0.98, 0.80, 0.34, 1.0)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AiInputField {
    None,
    CustomGgufUrl,
    ApiKey,
    ModelName,
    CustomEndpoint,
}

#[derive(Debug, Clone)]
enum Action {
    SelectPage(SettingsPage),
    SetTheme(ThemePreset),
    FocusSearch,
    ClearSearch,
    LaunchApp(String),
    ToggleLock,
    CycleAmbientStyle,
    ToggleGameOverlay,
    ToggleAmbientLight,
    ToggleWeatherEnabled,
    ToggleRecentApps,
    CycleAiBudget,
    StartHotkeyCapture,
    ToggleStartup,
    ToggleStatsInPill,
    ToggleWeatherInPill,
    ToggleNotifPopup,
    ToggleClipboard,
    ToggleAlerts,
    ToggleTalk,
    ToggleVoice,
    CycleVoiceEngine,
    ToggleSfx,
    CycleStyle,
    CycleSkin,
    CycleSkinPrev,
    CycleFreq,
    CycleFocusMins,
    OpenModelsDir,
    SetAiProvider(AiProvider),
    SelectLocalModel(String),
    DownloadSelectedModel,
    FocusAiField(AiInputField),
    OpenWebsiteLogin,
    SignOut,
    OpenBuyCoffee,
    ResetWindowPos,
    ConvPickFiles,
    ConvClearFiles,
    ConvRun { target_ext: String, is_merge: bool },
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
    active_page: SettingsPage,
    apps: Vec<AppEntry>,
    search: String,
    search_focused: bool,
    ai_focus: AiInputField,
    capturing_hotkey: bool,
    hits: Vec<HitItem>,
    d2d: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    wallpaper: Option<ID2D1Bitmap>,
    wallpaper_size: (f32, f32),
    conv_files: Vec<PathBuf>,
    conv_status: String,
    conv_is_err: bool,
    fmt_title: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_icon: IDWriteTextFormat,
    fmt_btn: IDWriteTextFormat,
}

fn col(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn decode_wallpaper_pbgra(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.is_empty() {
        return None;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut width = 0u32;
        let mut height = 0u32;
        frame.GetSize(&mut width, &mut height).ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        let stride = width * 4;
        let mut bgra = vec![0u8; (stride * height) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;
        Some((width, height, bgra))
    }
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
            active_page: SettingsPage::Personalization,
            apps: index_pc_apps(),
            search: String::new(),
            search_focused: true,
            ai_focus: AiInputField::None,
            capturing_hotkey: false,
            hits: Vec::new(),
            d2d,
            rt: None,
            brush: None,
            wallpaper: None,
            wallpaper_size: (0.0, 0.0),
            conv_files: Vec::new(),
            conv_status: String::new(),
            conv_is_err: false,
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
        if let Some((iw, ih, bgra)) = decode_wallpaper_pbgra(SETTINGS_WALLPAPER_PNG) {
            let bmp_props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            if let Ok(bmp) = unsafe {
                rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: iw,
                        height: ih,
                    },
                    Some(bgra.as_ptr().cast()),
                    iw * 4,
                    &bmp_props,
                )
            } {
                self.wallpaper = Some(bmp);
                self.wallpaper_size = (iw as f32, ih as f32);
            }
        }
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

    fn notify_island_download_model(&self) {
        self.store.save();
        let hwnd = HWND(self.island_hwnd as *mut core::ffi::c_void);
        // SAFETY: WPARAM(1) requests downloading the currently selected local GGUF model.
        let _ = unsafe { PostMessageW(Some(hwnd), self.notify_msg, WPARAM(1), LPARAM(0)) };
    }

    fn active_ai_field_mut(&mut self) -> Option<&mut String> {
        match self.ai_focus {
            AiInputField::None => None,
            AiInputField::CustomGgufUrl => Some(&mut self.store.custom_gguf_url),
            AiInputField::CustomEndpoint => Some(&mut self.store.ai_endpoint_custom),
            AiInputField::ApiKey => match self.store.ai_provider {
                AiProvider::Claude => Some(&mut self.store.api_key_claude),
                AiProvider::ChatGpt => Some(&mut self.store.api_key_openai),
                AiProvider::Gemini => Some(&mut self.store.api_key_gemini),
                AiProvider::OpenRouter => Some(&mut self.store.api_key_openrouter),
                AiProvider::Custom => Some(&mut self.store.api_key_custom),
                AiProvider::Local => None,
            },
            AiInputField::ModelName => match self.store.ai_provider {
                AiProvider::Claude => Some(&mut self.store.ai_model_claude),
                AiProvider::ChatGpt => Some(&mut self.store.ai_model_openai),
                AiProvider::Gemini => Some(&mut self.store.ai_model_gemini),
                AiProvider::OpenRouter => Some(&mut self.store.ai_model_openrouter),
                AiProvider::Custom => Some(&mut self.store.ai_model_custom),
                AiProvider::Local => None,
            },
        }
    }

    fn read_clipboard_text(hwnd: HWND) -> Option<String> {
        use windows::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, OpenClipboard,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        unsafe {
            if OpenClipboard(Some(hwnd)).is_err() {
                return None;
            }
            let mut result = None;
            if let Ok(handle) = GetClipboardData(13) {
                // CF_UNICODETEXT = 13
                let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
                let ptr = GlobalLock(hmem) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while len < 4096 && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let s = String::from_utf16_lossy(slice)
                        .replace(['\r', '\n', '\t'], "")
                        .trim()
                        .to_string();
                    if !s.is_empty() {
                        result = Some(s);
                    }
                    let _ = GlobalUnlock(hmem);
                }
            }
            let _ = CloseClipboard();
            result
        }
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
            self.ai_focus = AiInputField::None;
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return;
        };
        let mut changed_store = true;
        if !matches!(action, Action::FocusAiField(_)) {
            self.ai_focus = AiInputField::None;
        }
        match action {
            Action::SelectPage(page) => {
                self.active_page = page;
                self.search.clear();
                changed_store = false;
            }
            Action::SetTheme(theme) => {
                self.store.active_custom_theme = None;
                self.store.theme_preset = theme;
            }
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
            Action::CycleVoiceEngine => {
                self.store.voice_engine = self.store.voice_engine.toggle();
                if self.store.voice_engine == VoiceEngine::Kokoro {
                    ensure_kokoro_setup_async(hwnd.0 as isize);
                }
            }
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
            Action::CycleSkinPrev => {
                self.store.active_custom_skin = None;
                self.store.pet_skin = self.store.pet_skin.prev();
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
            Action::SetAiProvider(p) => {
                self.store.ai_provider = p;
            }
            Action::SelectLocalModel(id) => {
                self.store.ai_provider = AiProvider::Local;
                self.store.local_model_id = id;
            }
            Action::DownloadSelectedModel => {
                self.store.ai_provider = AiProvider::Local;
                self.notify_island_download_model();
                changed_store = false;
            }
            Action::FocusAiField(f) => {
                self.ai_focus = f;
                self.search_focused = false;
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
            Action::SignOut => {
                self.store.clerk_user_id = None;
                self.store.clerk_email = None;
                self.store.clerk_name = None;
            }
            Action::OpenBuyCoffee => {
                Self::launch_path(hwnd, KOKO_SUPPORT_URL);
                changed_store = false;
            }
            Action::CycleAmbientStyle => {
                self.store.ambient_style = self.store.ambient_style.next();
                self.store.ambient_light_enabled = self.store.ambient_style != AmbientStyle::Off;
            }
            Action::ToggleGameOverlay => {
                self.store.game_overlay_enabled = !self.store.game_overlay_enabled;
            }
            Action::ToggleAmbientLight => {
                self.store.ambient_light_enabled = !self.store.ambient_light_enabled;
                if self.store.ambient_light_enabled
                    && self.store.ambient_style == AmbientStyle::Off
                {
                    self.store.ambient_style = AmbientStyle::Reactive;
                }
            }
            Action::ToggleWeatherEnabled => {
                self.store.weather_enabled = !self.store.weather_enabled;
            }
            Action::ToggleRecentApps => {
                self.store.recent_capture_enabled = !self.store.recent_capture_enabled;
            }
            Action::CycleAiBudget => {
                self.store.ai_budget_minutes = match self.store.ai_budget_minutes {
                    30 => 60,
                    60 => 90,
                    90 => 120,
                    120 => 180,
                    180 => 240,
                    _ => 30,
                };
            }
            Action::StartHotkeyCapture => {
                self.capturing_hotkey = !self.capturing_hotkey;
                self.search_focused = false;
                changed_store = false;
            }
            Action::ResetWindowPos => {
                self.store.window_pos = None;
            }
            Action::ConvPickFiles => {
                let picked = pick_files_dialog(hwnd);
                if !picked.is_empty() {
                    self.conv_files = picked;
                    self.conv_status.clear();
                    self.conv_is_err = false;
                }
                changed_store = false;
            }
            Action::ConvClearFiles => {
                self.conv_files.clear();
                self.conv_status.clear();
                self.conv_is_err = false;
                changed_store = false;
            }
            Action::ConvRun {
                target_ext,
                is_merge,
            } => {
                if !self.conv_files.is_empty() {
                    let default_name = if is_merge {
                        format!("merged.{target_ext}")
                    } else {
                        let stem = self.conv_files[0]
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("converted");
                        format!("{stem}.{target_ext}")
                    };
                    if let Some(dest) = pick_save_dialog(hwnd, &default_name, &target_ext) {
                        match execute_conversion(&self.conv_files, &target_ext, is_merge, &dest) {
                            Ok(msg) => {
                                self.conv_status = msg;
                                self.conv_is_err = false;
                            }
                            Err(err) => {
                                self.conv_status = err;
                                self.conv_is_err = true;
                            }
                        }
                    }
                }
                changed_store = false;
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
        if self.capturing_hotkey || ch.is_control() {
            return;
        }
        if self.ai_focus != AiInputField::None {
            if let Some(field) = self.active_ai_field_mut() {
                if field.chars().count() < 512 {
                    field.push(ch);
                    self.notify_island();
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            return;
        }
        if !self.search_focused {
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
        if self.capturing_hotkey {
            // Cancel on Escape; ignore bare modifier presses.
            if vk == 0x1B {
                self.capturing_hotkey = false;
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return;
            }
            if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
                return;
            }
            let key_name = match vk {
                0x20 => Some("Space".to_string()),
                0x09 => Some("Tab".to_string()),
                0x0D => Some("Enter".to_string()),
                0x41..=0x5A | 0x30..=0x39 => Some((vk as u8 as char).to_string()),
                0x70..=0x7B => Some(format!("F{}", vk - 0x6F)),
                _ => None,
            };
            if let Some(k) = key_name {
                let mut parts: Vec<&str> = Vec::new();
                unsafe {
                    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
                    if GetKeyState(0x11) < 0 {
                        parts.push("Ctrl");
                    }
                    if GetKeyState(0x12) < 0 {
                        parts.push("Alt");
                    }
                    if GetKeyState(0x10) < 0 {
                        parts.push("Shift");
                    }
                }
                if parts.is_empty() {
                    parts.push("Alt");
                }
                let mut spec = parts.join("+");
                spec.push('+');
                spec.push_str(&k);
                self.store.toggle_hotkey = spec;
                self.capturing_hotkey = false;
                self.notify_island();
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            return;
        }
        match vk {
            0x56 => {
                // Ctrl+V paste into focused AI input field.
                let ctrl_down = unsafe {
                    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
                    GetKeyState(0x11) < 0
                };
                if ctrl_down && self.ai_focus != AiInputField::None {
                    if let Some(pasted) = Self::read_clipboard_text(hwnd) {
                        if let Some(field) = self.active_ai_field_mut() {
                            *field = pasted;
                            self.notify_island();
                            unsafe {
                                let _ = InvalidateRect(Some(hwnd), None, false);
                            }
                        }
                    }
                }
            }
            0x08 => {
                // Backspace
                if self.ai_focus != AiInputField::None {
                    if let Some(field) = self.active_ai_field_mut() {
                        field.pop();
                        self.notify_island();
                        unsafe {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                } else if self.search_focused {
                    self.search.pop();
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            0x1B => {
                // Esc
                if self.ai_focus != AiInputField::None {
                    self.ai_focus = AiInputField::None;
                } else {
                    self.search.clear();
                }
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
        let _ = pad;
        unsafe {
            rt.BeginDraw();
            // Minimalist dark wavy wallpaper background (aspect-preserving cover fit).
            rt.Clear(Some(&col(0.03, 0.03, 0.035, 1.0)));
            if let Some(bmp) = &self.wallpaper {
                let (iw, ih) = self.wallpaper_size;
                if iw > 0.0 && ih > 0.0 && w > 0.0 && h > 0.0 {
                    let img_ar = iw / ih;
                    let win_ar = w / h;
                    let src = if win_ar > img_ar {
                        let crop_h = iw / win_ar;
                        let sy = (ih - crop_h) * 0.5;
                        D2D_RECT_F {
                            left: 0.0,
                            top: sy,
                            right: iw,
                            bottom: sy + crop_h,
                        }
                    } else {
                        let crop_w = ih * win_ar;
                        let sx = (iw - crop_w) * 0.5;
                        D2D_RECT_F {
                            left: sx,
                            top: 0.0,
                            right: sx + crop_w,
                            bottom: ih,
                        }
                    };
                    let dst = D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w,
                        bottom: h,
                    };
                    rt.DrawBitmap(
                        bmp,
                        Some(&dst),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        Some(&src),
                    );
                }
            }

            let sidebar_w = 256.0;
            let content_l = sidebar_w + 28.0;
            let content_r = (w - 28.0).max(content_l + 240.0);
            let content_w = content_r - content_l;

            // ── LEFT SIDEBAR (Frosted Glassmorphism navigation) ──
            fill_rr(
                RectF {
                    left: 0.0,
                    top: 0.0,
                    right: sidebar_w,
                    bottom: h,
                },
                0.0,
                col(0.05, 0.05, 0.06, 0.58),
            );
            brush.SetColor(&col(1.0, 1.0, 1.0, 0.12));
            rt.DrawLine(
                Vector2 { x: sidebar_w, y: 0.0 },
                Vector2 { x: sidebar_w, y: h },
                &brush,
                1.0,
                None,
            );

            // Profile header (avatar + account name + subtitle)
            let prof_r = RectF {
                left: 12.0,
                top: 14.0,
                right: sidebar_w - 12.0,
                bottom: 68.0,
            };
            let cat_red = col(0.95, 0.14, 0.24, 1.0);
            brush.SetColor(&col(1.0, 1.0, 1.0, 0.96));
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 38.0, y: 41.0 },
                    radiusX: 20.0,
                    radiusY: 20.0,
                },
                &brush,
            );
            brush.SetColor(&cat_red);
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 38.0, y: 43.0 },
                    radiusX: 11.2,
                    radiusY: 9.0,
                },
                &brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 31.0, y: 34.8 },
                    radiusX: 4.2,
                    radiusY: 5.4,
                },
                &brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { x: 45.0, y: 35.2 },
                    radiusX: 4.2,
                    radiusY: 5.0,
                },
                &brush,
            );
            for ex in [33.8f32, 42.2] {
                brush.SetColor(&col(1.0, 1.0, 1.0, 1.0));
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { x: ex, y: 43.0 },
                        radiusX: 3.5,
                        radiusY: 4.1,
                    },
                    &brush,
                );
                brush.SetColor(&cat_red);
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { x: ex, y: 43.3 },
                        radiusX: 1.7,
                        radiusY: 2.2,
                    },
                    &brush,
                );
            }
            let signed_in_label = self
                .store
                .clerk_name
                .as_deref()
                .or(self.store.clerk_email.as_deref());
            let acc_name = signed_in_label.unwrap_or("KoKo Devel");
            let is_signed_in = self.store.clerk_email.is_some() || self.store.clerk_user_id.is_some();
            let acc_sub_raw = self
                .store
                .clerk_email
                .as_deref()
                .unwrap_or("Local account");
            let acc_sub = if acc_sub_raw.chars().count() > 26 {
                let mut s: String = acc_sub_raw.chars().take(25).collect();
                s.push('\u{2026}');
                s
            } else {
                acc_sub_raw.to_string()
            };
            draw_txt(
                acc_name,
                &self.fmt_body,
                RectF {
                    left: 66.0,
                    top: 19.0,
                    right: sidebar_w - 12.0,
                    bottom: 39.0,
                },
                col(0.97, 0.98, 1.0, 1.0),
            );
            draw_txt(
                &acc_sub,
                &self.fmt_small,
                RectF {
                    left: 66.0,
                    top: 38.0,
                    right: sidebar_w - 12.0,
                    bottom: 56.0,
                },
                col(0.64, 0.68, 0.76, 0.92),
            );
            let auth_btn = RectF {
                left: 66.0,
                top: 58.0,
                right: 138.0,
                bottom: 78.0,
            };
            if is_signed_in {
                fill_rr(auth_btn, 5.0, col(0.96, 0.34, 0.40, 0.14));
                stroke_rr(auth_btn, 5.0, col(0.96, 0.34, 0.40, 0.38), 1.0);
                draw_txt("Sign out", &self.fmt_btn, auth_btn, col(1.0, 0.76, 0.78, 1.0));
                self.hits.push(HitItem {
                    rect: auth_btn,
                    action: Action::SignOut,
                });
            } else {
                fill_rr(auth_btn, 5.0, col(0.38, 0.78, 1.0, 0.16));
                stroke_rr(auth_btn, 5.0, col(0.38, 0.78, 1.0, 0.42), 1.0);
                draw_txt("Sign in", &self.fmt_btn, auth_btn, col(0.86, 0.96, 1.0, 1.0));
                self.hits.push(HitItem {
                    rect: auth_btn,
                    action: Action::OpenWebsiteLogin,
                });
            }
            let _ = prof_r;

            // Sidebar category items with Windows 11 active blue left indicator pill
            for (idx, page) in SettingsPage::ALL.iter().enumerate() {
                let y0 = 96.0 + (idx as f32) * 40.0;
                let item_r = RectF {
                    left: 10.0,
                    top: y0,
                    right: sidebar_w - 10.0,
                    bottom: y0 + 34.0,
                };
                let active = *page == self.active_page && self.search.trim().is_empty();
                if active {
                    fill_rr(item_r, 6.0, col(1.0, 1.0, 1.0, 0.08));
                    fill_rr(
                        RectF {
                            left: item_r.left + 1.0,
                            top: item_r.top + 8.0,
                            right: item_r.left + 4.0,
                            bottom: item_r.bottom - 8.0,
                        },
                        2.0,
                        col(0.38, 0.78, 1.0, 1.0),
                    );
                }
                let (glyph, ic_col) = page.icon();
                draw_txt(
                    glyph,
                    &self.fmt_icon,
                    RectF {
                        left: item_r.left + 12.0,
                        top: item_r.top,
                        right: item_r.left + 34.0,
                        bottom: item_r.bottom,
                    },
                    ic_col,
                );
                draw_txt(
                    page.label(),
                    &self.fmt_body,
                    RectF {
                        left: item_r.left + 40.0,
                        top: item_r.top,
                        right: item_r.right - 8.0,
                        bottom: item_r.bottom,
                    },
                    if active {
                        col(0.98, 0.99, 1.0, 1.0)
                    } else {
                        col(0.82, 0.85, 0.90, 0.94)
                    },
                );
                self.hits.push(HitItem {
                    rect: item_r,
                    action: Action::SelectPage(*page),
                });
            }

            // Bottom sidebar support button
            let coffee_r = RectF {
                left: 12.0,
                top: h - 48.0,
                right: sidebar_w - 12.0,
                bottom: h - 14.0,
            };
            fill_rr(coffee_r, 7.0, col(0.98, 0.72, 0.18, 0.14));
            stroke_rr(coffee_r, 7.0, col(0.98, 0.76, 0.24, 0.36), 1.0);
            draw_txt(
                "\u{EC32}",
                &self.fmt_icon,
                RectF {
                    left: coffee_r.left + 10.0,
                    top: coffee_r.top,
                    right: coffee_r.left + 32.0,
                    bottom: coffee_r.bottom,
                },
                col(1.0, 0.82, 0.28, 1.0),
            );
            draw_txt(
                "Buy me a coffee",
                &self.fmt_btn,
                RectF {
                    left: coffee_r.left + 34.0,
                    top: coffee_r.top,
                    right: coffee_r.right - 8.0,
                    bottom: coffee_r.bottom,
                },
                col(1.0, 0.92, 0.66, 1.0),
            );
            self.hits.push(HitItem {
                rect: coffee_r,
                action: Action::OpenBuyCoffee,
            });

            // ── TOP CENTERED SEARCH BAR ("Find a setting") ──
            let search_w = (content_w * 0.62).clamp(260.0, 420.0);
            let search_l = content_l + (content_w - search_w) * 0.5;
            let search_r = RectF {
                left: search_l,
                top: 14.0,
                right: search_l + search_w,
                bottom: 46.0,
            };
            fill_rr(search_r, 8.0, col(1.0, 1.0, 1.0, 0.08));
            stroke_rr(
                search_r,
                8.0,
                if self.search_focused {
                    col(0.56, 0.80, 1.0, 0.82)
                } else {
                    col(1.0, 1.0, 1.0, 0.16)
                },
                1.0,
            );
            draw_txt(
                "\u{E721}",
                &self.fmt_icon,
                RectF {
                    left: search_r.left + 8.0,
                    top: search_r.top,
                    right: search_r.left + 30.0,
                    bottom: search_r.bottom,
                },
                col(0.68, 0.73, 0.82, 0.92),
            );
            let s_txt = if self.search.is_empty() {
                "Find a setting or app..."
            } else {
                self.search.as_str()
            };
            draw_txt(
                s_txt,
                &self.fmt_small,
                RectF {
                    left: search_r.left + 34.0,
                    top: search_r.top,
                    right: search_r.right - 28.0,
                    bottom: search_r.bottom,
                },
                if self.search.is_empty() {
                    col(0.62, 0.66, 0.74, 0.88)
                } else {
                    col(0.96, 0.98, 1.0, 1.0)
                },
            );
            if !self.search.is_empty() {
                let clr = RectF {
                    left: search_r.right - 26.0,
                    top: search_r.top + 4.0,
                    right: search_r.right - 4.0,
                    bottom: search_r.bottom - 4.0,
                };
                draw_txt("\u{E711}", &self.fmt_icon, clr, col(0.75, 0.78, 0.85, 0.9));
                self.hits.push(HitItem {
                    rect: clr,
                    action: Action::ClearSearch,
                });
            }
            self.hits.push(HitItem {
                rect: search_r,
                action: Action::FocusSearch,
            });

            // ── MAIN CONTENT AREA ──
            let style_lbl = match self.store.collapsed_style {
                CollapsedStyle::Standard => "Standard",
                CollapsedStyle::EyesOnly => "Eyes",
                CollapsedStyle::ThinBar => "Thin",
            };
            let matches: Vec<(String, String)> = self
                .filtered_apps()
                .into_iter()
                .map(|a| (a.name.clone(), a.path.clone()))
                .collect();

            let mut cur_y = 64.0;
            if !self.search.trim().is_empty() {
                draw_txt(
                    &format!("Search results for \"{}\"", self.search.trim()),
                    &self.fmt_title,
                    RectF {
                        left: content_l,
                        top: cur_y,
                        right: content_r,
                        bottom: cur_y + 32.0,
                    },
                    col(0.97, 0.98, 1.0, 1.0),
                );
                cur_y += 42.0;
                if matches.is_empty() {
                    draw_txt(
                        "No matching Start Menu or Desktop apps found.",
                        &self.fmt_small,
                        RectF {
                            left: content_l,
                            top: cur_y,
                            right: content_r,
                            bottom: cur_y + 26.0,
                        },
                        col(0.64, 0.68, 0.76, 1.0),
                    );
                } else {
                    for (i, (app_name, app_path)) in matches.iter().enumerate() {
                        let card = RectF {
                            left: content_l,
                            top: cur_y,
                            right: content_r,
                            bottom: cur_y + 52.0,
                        };
                        if card.bottom > h - 10.0 {
                            break;
                        }
                        fill_rr(card, 10.0, col(1.0, 1.0, 1.0, 0.075));
                        stroke_rr(
                            card,
                            10.0,
                            if i == 0 {
                                col(0.56, 0.80, 1.0, 0.62)
                            } else {
                                col(1.0, 1.0, 1.0, 0.14)
                            },
                            1.0,
                        );
                        draw_txt(
                            "\u{E71D}",
                            &self.fmt_icon,
                            RectF {
                                left: card.left + 12.0,
                                top: card.top,
                                right: card.left + 38.0,
                                bottom: card.bottom,
                            },
                            col(0.45, 0.76, 1.0, 1.0),
                        );
                        draw_txt(
                            app_name,
                            &self.fmt_body,
                            RectF {
                                left: card.left + 44.0,
                                top: card.top,
                                right: card.right - 96.0,
                                bottom: card.bottom,
                            },
                            col(0.96, 0.98, 1.0, 1.0),
                        );
                        let open_btn = RectF {
                            left: card.right - 82.0,
                            top: card.top + 11.0,
                            right: card.right - 14.0,
                            bottom: card.bottom - 11.0,
                        };
                        fill_rr(open_btn, 5.0, col(0.38, 0.78, 1.0, 0.22));
                        stroke_rr(open_btn, 5.0, col(0.38, 0.78, 1.0, 0.45), 1.0);
                        draw_txt("Launch", &self.fmt_btn, open_btn, col(0.97, 0.99, 1.0, 1.0));
                        self.hits.push(HitItem {
                            rect: card,
                            action: Action::LaunchApp(app_path.clone()),
                        });
                        cur_y += 58.0;
                    }
                }
            } else {
                draw_txt(
                    self.active_page.label(),
                    &self.fmt_title,
                    RectF {
                        left: content_l,
                        top: cur_y,
                        right: content_r,
                        bottom: cur_y + 34.0,
                    },
                    col(0.98, 0.99, 1.0, 1.0),
                );
                cur_y += 46.0;

                let card_h = 56.0;
                let card_gap = 6.0;

                let draw_win_toggle =
                    |hits: &mut Vec<HitItem>,
                     y: &mut f32,
                     glyph: &str,
                     ic_col: D2D1_COLOR_F,
                     title: &str,
                     subtitle: &str,
                     on: bool,
                     act: Action| {
                        let card = RectF {
                            left: content_l,
                            top: *y,
                            right: content_r,
                            bottom: *y + card_h,
                        };
                        if card.bottom > h - 8.0 {
                            return;
                        }
                        fill_rr(card, 10.0, col(1.0, 1.0, 1.0, 0.075));
                        stroke_rr(card, 10.0, col(1.0, 1.0, 1.0, 0.14), 1.0);
                        draw_txt(
                            glyph,
                            &self.fmt_icon,
                            RectF {
                                left: card.left + 12.0,
                                top: card.top,
                                right: card.left + 40.0,
                                bottom: card.bottom,
                            },
                            ic_col,
                        );
                        draw_txt(
                            title,
                            &self.fmt_body,
                            RectF {
                                left: card.left + 48.0,
                                top: card.top + 8.0,
                                right: card.right - 90.0,
                                bottom: card.top + 29.0,
                            },
                            col(0.96, 0.98, 1.0, 1.0),
                        );
                        draw_txt(
                            subtitle,
                            &self.fmt_small,
                            RectF {
                                left: card.left + 48.0,
                                top: card.top + 29.0,
                                right: card.right - 90.0,
                                bottom: card.bottom - 8.0,
                            },
                            col(0.66, 0.70, 0.78, 0.90),
                        );
                        let sw = RectF {
                            left: card.right - 60.0,
                            top: card.top + 18.0,
                            right: card.right - 18.0,
                            bottom: card.bottom - 18.0,
                        };
                        if on {
                            fill_rr(sw, 10.0, col(0.38, 0.78, 1.0, 1.0));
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
                            fill_rr(sw, 10.0, col(0.18, 0.18, 0.21, 1.0));
                            stroke_rr(sw, 10.0, col(0.64, 0.68, 0.76, 0.75), 1.1);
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
                        *y += card_h + card_gap;
                    };

                let draw_win_btn =
                    |hits: &mut Vec<HitItem>,
                     y: &mut f32,
                     glyph: &str,
                     ic_col: D2D1_COLOR_F,
                     title: &str,
                     subtitle: &str,
                     btn_lbl: &str,
                     act: Action| {
                        let card = RectF {
                            left: content_l,
                            top: *y,
                            right: content_r,
                            bottom: *y + card_h,
                        };
                        if card.bottom > h - 8.0 {
                            return;
                        }
                        fill_rr(card, 10.0, col(1.0, 1.0, 1.0, 0.075));
                        stroke_rr(card, 10.0, col(1.0, 1.0, 1.0, 0.14), 1.0);
                        draw_txt(
                            glyph,
                            &self.fmt_icon,
                            RectF {
                                left: card.left + 12.0,
                                top: card.top,
                                right: card.left + 40.0,
                                bottom: card.bottom,
                            },
                            ic_col,
                        );
                        draw_txt(
                            title,
                            &self.fmt_body,
                            RectF {
                                left: card.left + 48.0,
                                top: card.top + 8.0,
                                right: card.right - 134.0,
                                bottom: card.top + 29.0,
                            },
                            col(0.96, 0.98, 1.0, 1.0),
                        );
                        draw_txt(
                            subtitle,
                            &self.fmt_small,
                            RectF {
                                left: card.left + 48.0,
                                top: card.top + 29.0,
                                right: card.right - 134.0,
                                bottom: card.bottom - 8.0,
                            },
                            col(0.66, 0.70, 0.78, 0.90),
                        );
                        let btn = RectF {
                            left: card.right - 122.0,
                            top: card.top + 13.0,
                            right: card.right - 16.0,
                            bottom: card.bottom - 13.0,
                        };
                        fill_rr(btn, 5.0, col(1.0, 1.0, 1.0, 0.08));
                        stroke_rr(btn, 5.0, col(1.0, 1.0, 1.0, 0.13), 1.0);
                        draw_txt(btn_lbl, &self.fmt_btn, btn, col(0.97, 0.98, 1.0, 1.0));
                        hits.push(HitItem {
                            rect: card,
                            action: act,
                        });
                        *y += card_h + card_gap;
                    };

                match self.active_page {
                    SettingsPage::Home => {
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E720}", col(0.96, 0.36, 0.44, 1.0), "Voice TTS", "Speak Koko replies out loud with Windows SAPI", self.store.voice_tts_enabled, Action::ToggleVoice);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E7E8}", col(0.42, 0.82, 0.98, 1.0), "Run at Startup", "Launch Koko automatically when signing into Windows", self.store.run_at_startup, Action::ToggleStartup);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E72E}", col(0.32, 0.88, 0.62, 1.0), "Lock Position", "Prevent accidentally dragging the Dynamic Island", self.store.is_locked, Action::ToggleLock);
                    }
                    SettingsPage::Personalization => {
                        draw_txt(
                            "Select a theme to apply",
                            &self.fmt_body,
                            RectF {
                                left: content_l,
                                top: cur_y,
                                right: content_r,
                                bottom: cur_y + 20.0,
                            },
                            col(0.92, 0.94, 0.98, 0.95),
                        );
                        cur_y += 26.0;
                        let themes: [(ThemePreset, D2D1_COLOR_F, D2D1_COLOR_F); 7] = [
                            (ThemePreset::Obsidian, col(0.05, 0.06, 0.09, 1.0), col(0.38, 0.78, 1.0, 0.45)),
                            (ThemePreset::Frosted, col(0.14, 0.16, 0.22, 1.0), col(0.85, 0.92, 1.0, 0.55)),
                            (ThemePreset::Neon, col(0.04, 0.05, 0.12, 1.0), col(0.32, 0.86, 1.0, 0.85)),
                            (ThemePreset::Rose, col(0.14, 0.06, 0.10, 1.0), col(0.98, 0.52, 0.74, 0.85)),
                            (ThemePreset::Glassmorphism, col(0.16, 0.15, 0.26, 1.0), col(0.92, 0.36, 0.60, 0.80)),
                            (ThemePreset::Violet, col(0.05, 0.05, 0.08, 1.0), col(0.58, 0.28, 0.98, 0.95)),
                            (ThemePreset::Emerald, col(0.04, 0.06, 0.07, 1.0), col(0.10, 0.85, 0.52, 0.95)),
                        ];
                        let tgap = 8.0;
                        let tw = (content_w - tgap * (themes.len() as f32 - 1.0)) / (themes.len() as f32);
                        let th = 56.0;
                        for (i, (preset, bg_c, acc_c)) in themes.iter().enumerate() {
                            let tx = content_l + (i as f32) * (tw + tgap);
                            let card = RectF {
                                left: tx,
                                top: cur_y,
                                right: tx + tw,
                                bottom: cur_y + th,
                            };
                            let selected = self.store.active_custom_theme.is_none()
                                && self.store.theme_preset == *preset;
                            fill_rr(card, 7.0, *bg_c);
                            fill_rr(
                                RectF {
                                    left: card.left + 4.0,
                                    top: card.bottom - 12.0,
                                    right: card.right - 4.0,
                                    bottom: card.bottom - 4.0,
                                },
                                3.0,
                                col(acc_c.r, acc_c.g, acc_c.b, 0.55),
                            );
                            stroke_rr(
                                card,
                                7.0,
                                if selected {
                                    col(0.38, 0.78, 1.0, 1.0)
                                } else {
                                    col(1.0, 1.0, 1.0, 0.14)
                                },
                                if selected { 2.0 } else { 1.0 },
                            );
                            draw_txt(
                                preset.label(),
                                &self.fmt_btn,
                                RectF {
                                    left: card.left + 2.0,
                                    top: card.top + 4.0,
                                    right: card.right - 2.0,
                                    bottom: card.bottom - 14.0,
                                },
                                col(0.96, 0.98, 1.0, 0.96),
                            );
                            self.hits.push(HitItem {
                                rect: card,
                                action: Action::SetTheme(*preset),
                            });
                        }
                        cur_y += th + 14.0;

                        // Pet Skin row with left arrow, current skin label, and right arrow.
                        {
                            let row_h = 58.0;
                            let row = RectF {
                                left: content_l,
                                top: cur_y,
                                right: content_r,
                                bottom: cur_y + row_h,
                            };
                            fill_rr(row, 8.0, col(1.0, 1.0, 1.0, 0.068));
                            stroke_rr(row, 8.0, col(1.0, 1.0, 1.0, 0.14), 1.0);
                            draw_txt(
                                "\u{E790}",
                                &self.fmt_icon,
                                RectF {
                                    left: row.left + 12.0,
                                    top: row.top,
                                    right: row.left + 38.0,
                                    bottom: row.bottom,
                                },
                                col(0.98, 0.56, 0.28, 1.0),
                            );
                            draw_txt(
                                "Pet Skin",
                                &self.fmt_body,
                                RectF {
                                    left: row.left + 48.0,
                                    top: row.top + 10.0,
                                    right: row.right - 200.0,
                                    bottom: row.top + 30.0,
                                },
                                col(0.97, 0.98, 1.0, 1.0),
                            );
                            draw_txt(
                                "Classic, Cat, Doggu, Hamster, Cyber, and Ghost",
                                &self.fmt_small,
                                RectF {
                                    left: row.left + 48.0,
                                    top: row.top + 29.0,
                                    right: row.right - 200.0,
                                    bottom: row.bottom - 8.0,
                                },
                                col(0.68, 0.72, 0.80, 0.92),
                            );

                            let btn_y1 = row.top + (row_h - 30.0) * 0.5;
                            let btn_y2 = btn_y1 + 30.0;
                            let right_btn = RectF {
                                left: row.right - 14.0 - 30.0,
                                top: btn_y1,
                                right: row.right - 14.0,
                                bottom: btn_y2,
                            };
                            let label_box = RectF {
                                left: right_btn.left - 6.0 - 92.0,
                                top: btn_y1,
                                right: right_btn.left - 6.0,
                                bottom: btn_y2,
                            };
                            let left_btn = RectF {
                                left: label_box.left - 6.0 - 30.0,
                                top: btn_y1,
                                right: label_box.left - 6.0,
                                bottom: btn_y2,
                            };

                            for (r, glyph, act) in [
                                (left_btn, "\u{E76B}", Action::CycleSkinPrev),
                                (right_btn, "\u{E76C}", Action::CycleSkin),
                            ] {
                                fill_rr(r, 6.0, col(1.0, 1.0, 1.0, 0.08));
                                stroke_rr(r, 6.0, col(1.0, 1.0, 1.0, 0.16), 1.0);
                                draw_txt(glyph, &self.fmt_icon, r, col(0.95, 0.97, 1.0, 0.96));
                                self.hits.push(HitItem {
                                    rect: r,
                                    action: act,
                                });
                            }
                            fill_rr(label_box, 6.0, col(1.0, 1.0, 1.0, 0.06));
                            stroke_rr(label_box, 6.0, col(1.0, 1.0, 1.0, 0.14), 1.0);
                            draw_txt(
                                self.store.pet_skin.label(),
                                &self.fmt_btn,
                                label_box,
                                col(0.97, 0.98, 1.0, 0.98),
                            );
                            self.hits.push(HitItem {
                                rect: label_box,
                                action: Action::CycleSkin,
                            });

                            cur_y += row_h + 8.0;
                        }
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E7F4}", col(0.45, 0.72, 1.0, 1.0), "Collapsed Style", "Pill appearance when minimized at top of screen", style_lbl, Action::CycleStyle);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E706}", col(0.98, 0.80, 0.30, 1.0), "Ambient Light", "Enable edge glow & audio-reactive lighting", self.store.ambient_light_enabled, Action::ToggleAmbientLight);
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E706}", col(0.98, 0.80, 0.30, 1.0), "Ambient Light Style", "Off, Reactive, Rainbow, Neon Cyan, Sunset, Emerald, Violet, Ice", self.store.ambient_style.label(), Action::CycleAmbientStyle);
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E72C}", col(0.72, 0.78, 0.90, 1.0), "Reset Position", "Snap Koko back to top-center of primary display", "Reorient", Action::ResetWindowPos);
                    }
                    SettingsPage::System => {
                        let hk_lbl = if self.capturing_hotkey {
                            "Press keys..."
                        } else {
                            self.store.toggle_hotkey.as_str()
                        };
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E765}", col(0.72, 0.84, 1.0, 1.0), "Toggle Shortcut", "Click and press a modifier + key to open/close Koko", hk_lbl, Action::StartHotkeyCapture);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E7FC}", col(0.28, 0.92, 0.62, 1.0), "Game Mode Overlay", "Auto-mute & minimize while gaming; mini FPS/CPU/GPU/ms HUD", self.store.game_overlay_enabled, Action::ToggleGameOverlay);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E72E}", col(0.32, 0.88, 0.62, 1.0), "Lock Position", "Prevent dragging the Dynamic Island on desktop", self.store.is_locked, Action::ToggleLock);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E7E8}", col(0.42, 0.82, 0.98, 1.0), "Run at Startup", "Start Koko automatically when Windows starts", self.store.run_at_startup, Action::ToggleStartup);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E9D9}", col(0.42, 0.82, 0.98, 1.0), "Stats in Pill", "Show compact CPU/RAM/FPS telemetry in collapsed pill", self.store.stats_in_pill, Action::ToggleStatsInPill);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E753}", col(0.98, 0.74, 0.34, 1.0), "Live Weather", "Fetch live temperature & conditions from wttr.in", self.store.weather_enabled, Action::ToggleWeatherEnabled);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E753}", col(0.98, 0.74, 0.34, 1.0), "Weather in Pill", "Show live temperature badge in collapsed pill", self.store.weather_in_pill, Action::ToggleWeatherInPill);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{EA8F}", col(0.96, 0.52, 0.52, 1.0), "Notification Popups", "Display incoming Windows toast popups briefly", self.store.notif_popup_enabled, Action::ToggleNotifPopup);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E7BA}", col(0.99, 0.62, 0.28, 1.0), "System Alerts", "React to high CPU, RAM, and low battery alerts", self.store.alerts_enabled, Action::ToggleAlerts);
                    }
                    SettingsPage::Voice => {
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E8BD}", col(0.34, 0.86, 0.74, 1.0), "Koko Talk (Gen-Z)", "Enable spontaneous situational chat lines", self.store.koko_talk_enabled, Action::ToggleTalk);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E720}", col(0.96, 0.36, 0.44, 1.0), "Voice TTS", "Read Koko's speech bubbles aloud", self.store.voice_tts_enabled, Action::ToggleVoice);
                        let kokoro_sub;
                        let voice_desc = match self.store.voice_engine {
                            VoiceEngine::Windows => {
                                "Windows default (low RAM). Click to switch to local Kokoro 82M."
                            }
                            VoiceEngine::Kokoro => match kokoro_setup_status() {
                                KokoroSetupStatus::Checking => "Checking Python & Kokoro files...",
                                KokoroSetupStatus::InstallingPkg => {
                                    "Installing kokoro-onnx package via pip..."
                                }
                                KokoroSetupStatus::DownloadingModel { label, pct } => {
                                    kokoro_sub = format!("Downloading {label} ({pct}%)...");
                                    kokoro_sub.as_str()
                                }
                                KokoroSetupStatus::Error(err) => {
                                    kokoro_sub =
                                        format!("Setup error: {err} (using Windows fallback)");
                                    kokoro_sub.as_str()
                                }
                                KokoroSetupStatus::Ready => {
                                    "Ready — local Kokoro 82M. Click for Windows default."
                                }
                                KokoroSetupStatus::Idle => {
                                    if is_kokoro_models_present() {
                                        "Local Kokoro 82M ready. Click for Windows default."
                                    } else {
                                        "Downloading & setting up Kokoro 82M automatically..."
                                    }
                                }
                            },
                        };
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E7F5}", col(0.45, 0.72, 1.0, 1.0), "Voice Engine", voice_desc, self.store.voice_engine.label(), Action::CycleVoiceEngine);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E767}", col(0.98, 0.78, 0.34, 1.0), "Sound Effects", "Play low-volume situational SFX cues", self.store.sound_fx_enabled, Action::ToggleSfx);
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E8BD}", col(0.76, 0.58, 1.0, 1.0), "Interaction Frequency", "How often Koko chimes in while idle", self.store.interact_freq.label(), Action::CycleFreq);
                    }
                    SettingsPage::Ai => {
                        draw_win_btn(
                            &mut self.hits,
                            &mut cur_y,
                            "\u{E99A}",
                            col(0.54, 0.66, 1.0, 1.0),
                            "Active AI Provider",
                            "Default is Local Qwen3-0.6B. Switch to any cloud API anytime.",
                            self.store.ai_provider.label(),
                            Action::SetAiProvider(self.store.ai_provider.next()),
                        );

                        // Provider selector chips row.
                        let pgap = 6.0;
                        let pw = (content_w - pgap * (AiProvider::ALL.len() as f32 - 1.0))
                            / (AiProvider::ALL.len() as f32);
                        let ph = 30.0;
                        for (i, prov) in AiProvider::ALL.iter().enumerate() {
                            let bx = content_l + (i as f32) * (pw + pgap);
                            let btn = RectF {
                                left: bx,
                                top: cur_y,
                                right: bx + pw,
                                bottom: cur_y + ph,
                            };
                            let active = self.store.ai_provider == *prov;
                            fill_rr(
                                btn,
                                6.0,
                                if active {
                                    col(0.30, 0.48, 0.92, 0.85)
                                } else {
                                    col(1.0, 1.0, 1.0, 0.06)
                                },
                            );
                            stroke_rr(
                                btn,
                                6.0,
                                if active {
                                    col(0.55, 0.72, 1.0, 0.9)
                                } else {
                                    col(1.0, 1.0, 1.0, 0.12)
                                },
                                1.0,
                            );
                            let short = match prov {
                                AiProvider::Local => "Local",
                                AiProvider::Claude => "Claude",
                                AiProvider::ChatGpt => "ChatGPT",
                                AiProvider::Gemini => "Gemini",
                                AiProvider::OpenRouter => "OpenRouter",
                                AiProvider::Custom => "Custom",
                            };
                            draw_txt(short, &self.fmt_btn, btn, col(0.97, 0.98, 1.0, 1.0));
                            self.hits.push(HitItem {
                                rect: btn,
                                action: Action::SetAiProvider(*prov),
                            });
                        }
                        cur_y += ph + 12.0;

                        if self.store.ai_provider == AiProvider::Local {
                            draw_txt(
                                "Local Qwen3 GGUF Models (Default: 0.6B)",
                                &self.fmt_body,
                                RectF {
                                    left: content_l,
                                    top: cur_y,
                                    right: content_r,
                                    bottom: cur_y + 20.0,
                                },
                                col(0.92, 0.94, 0.98, 0.95),
                            );
                            cur_y += 24.0;

                            let mgap = 6.0;
                            let mw = (content_w - mgap * 2.0) / 3.0;
                            let mh = 42.0;
                            for (i, preset) in LOCAL_MODEL_PRESETS.iter().enumerate() {
                                let col_i = (i % 3) as f32;
                                let row_i = (i / 3) as f32;
                                let bx = content_l + col_i * (mw + mgap);
                                let by = cur_y + row_i * (mh + mgap);
                                let card = RectF {
                                    left: bx,
                                    top: by,
                                    right: bx + mw,
                                    bottom: by + mh,
                                };
                                let selected = self.store.local_model_id == preset.id;
                                let installed = is_preset_installed(preset.id);
                                fill_rr(
                                    card,
                                    6.0,
                                    if selected {
                                        col(0.24, 0.42, 0.85, 0.55)
                                    } else {
                                        col(1.0, 1.0, 1.0, 0.05)
                                    },
                                );
                                stroke_rr(
                                    card,
                                    6.0,
                                    if selected {
                                        col(0.55, 0.72, 1.0, 0.95)
                                    } else {
                                        col(1.0, 1.0, 1.0, 0.10)
                                    },
                                    1.0,
                                );
                                let status_tag = if installed { "OK" } else { preset.size_label };
                                let lbl = format!(
                                    "{} · {}",
                                    preset.label.replace("Qwen3 ", "").replace(" (Default)", " ★"),
                                    status_tag
                                );
                                draw_txt(&lbl, &self.fmt_btn, card, col(0.96, 0.98, 1.0, 1.0));
                                self.hits.push(HitItem {
                                    rect: card,
                                    action: Action::SelectLocalModel(preset.id.to_string()),
                                });
                            }
                            cur_y += 2.0 * (mh + mgap) + 6.0;

                            let draw_ai_input = |hits: &mut Vec<HitItem>,
                                                 y: &mut f32,
                                                 title: &str,
                                                 value: &str,
                                                 placeholder: &str,
                                                 field: AiInputField,
                                                 focused: bool,
                                                 mask: bool| {
                                let card = RectF {
                                    left: content_l,
                                    top: *y,
                                    right: content_r,
                                    bottom: *y + 52.0,
                                };
                                fill_rr(card, 7.0, col(1.0, 1.0, 1.0, 0.055));
                                stroke_rr(
                                    card,
                                    7.0,
                                    if focused {
                                        col(0.45, 0.68, 1.0, 0.95)
                                    } else {
                                        col(1.0, 1.0, 1.0, 0.09)
                                    },
                                    if focused { 1.4 } else { 1.0 },
                                );
                                draw_txt(
                                    title,
                                    &self.fmt_small,
                                    RectF {
                                        left: card.left + 14.0,
                                        top: card.top + 6.0,
                                        right: card.right - 14.0,
                                        bottom: card.top + 22.0,
                                    },
                                    col(0.70, 0.76, 0.88, 0.95),
                                );
                                let shown = if value.is_empty() {
                                    placeholder.to_string()
                                } else if mask {
                                    let chars: Vec<char> = value.chars().collect();
                                    if chars.len() > 8 {
                                        let tail: String = chars[chars.len() - 4..].iter().collect();
                                        format!("••••••••••••{tail}")
                                    } else {
                                        "••••••••".to_string()
                                    }
                                } else if value.len() > 64 {
                                    format!("...{}", &value[value.len() - 61..])
                                } else {
                                    value.to_string()
                                };
                                draw_txt(
                                    &shown,
                                    &self.fmt_body,
                                    RectF {
                                        left: card.left + 14.0,
                                        top: card.top + 23.0,
                                        right: card.right - 14.0,
                                        bottom: card.bottom - 5.0,
                                    },
                                    if value.is_empty() {
                                        col(0.55, 0.60, 0.70, 0.85)
                                    } else {
                                        col(0.97, 0.98, 1.0, 1.0)
                                    },
                                );
                                hits.push(HitItem {
                                    rect: card,
                                    action: Action::FocusAiField(field),
                                });
                                *y += 60.0;
                            };

                            draw_ai_input(
                                &mut self.hits,
                                &mut cur_y,
                                "Custom HuggingFace GGUF URL (optional — any model / any billion size)",
                                &self.store.custom_gguf_url,
                                "Click & Ctrl+V a https://.../model.gguf URL",
                                AiInputField::CustomGgufUrl,
                                self.ai_focus == AiInputField::CustomGgufUrl,
                                false,
                            );

                            let spec = resolve_local_model_spec(
                                &self.store.local_model_id,
                                &self.store.custom_gguf_url,
                            );
                            let dl_sub = if is_local_model_installed(&spec) {
                                format!("{} is installed on this PC", spec.filename)
                            } else {
                                format!("Download {} from Hugging Face", spec.label)
                            };
                            draw_win_btn(
                                &mut self.hits,
                                &mut cur_y,
                                "\u{E896}",
                                col(0.34, 0.88, 0.62, 1.0),
                                "Selected Local Model",
                                &dl_sub,
                                if is_local_model_installed(&spec) {
                                    "Re-verify"
                                } else {
                                    "Download"
                                },
                                Action::DownloadSelectedModel,
                            );
                            draw_win_btn(
                                &mut self.hits,
                                &mut cur_y,
                                "\u{E8B7}",
                                col(0.76, 0.62, 1.0, 1.0),
                                "Models Folder",
                                "Open %LOCALAPPDATA%\\koko\\models",
                                "Open Folder",
                                Action::OpenModelsDir,
                            );
                        } else {
                            let (key_val, model_val, key_hint) = match self.store.ai_provider {
                                AiProvider::Claude => (
                                    self.store.api_key_claude.as_str(),
                                    self.store.ai_model_claude.as_str(),
                                    "sk-ant-...",
                                ),
                                AiProvider::ChatGpt => (
                                    self.store.api_key_openai.as_str(),
                                    self.store.ai_model_openai.as_str(),
                                    "sk-proj-...",
                                ),
                                AiProvider::Gemini => (
                                    self.store.api_key_gemini.as_str(),
                                    self.store.ai_model_gemini.as_str(),
                                    "AIza...",
                                ),
                                AiProvider::OpenRouter => (
                                    self.store.api_key_openrouter.as_str(),
                                    self.store.ai_model_openrouter.as_str(),
                                    "sk-or-v1-...",
                                ),
                                _ => (
                                    self.store.api_key_custom.as_str(),
                                    self.store.ai_model_custom.as_str(),
                                    "Optional Bearer API key",
                                ),
                            };

                            let draw_ai_input = |hits: &mut Vec<HitItem>,
                                                 y: &mut f32,
                                                 title: &str,
                                                 value: &str,
                                                 placeholder: &str,
                                                 field: AiInputField,
                                                 focused: bool,
                                                 mask: bool| {
                                let card = RectF {
                                    left: content_l,
                                    top: *y,
                                    right: content_r,
                                    bottom: *y + 52.0,
                                };
                                fill_rr(card, 7.0, col(1.0, 1.0, 1.0, 0.055));
                                stroke_rr(
                                    card,
                                    7.0,
                                    if focused {
                                        col(0.45, 0.68, 1.0, 0.95)
                                    } else {
                                        col(1.0, 1.0, 1.0, 0.09)
                                    },
                                    if focused { 1.4 } else { 1.0 },
                                );
                                draw_txt(
                                    title,
                                    &self.fmt_small,
                                    RectF {
                                        left: card.left + 14.0,
                                        top: card.top + 6.0,
                                        right: card.right - 14.0,
                                        bottom: card.top + 22.0,
                                    },
                                    col(0.70, 0.76, 0.88, 0.95),
                                );
                                let shown = if value.is_empty() {
                                    placeholder.to_string()
                                } else if mask {
                                    let chars: Vec<char> = value.chars().collect();
                                    if chars.len() > 8 {
                                        let tail: String = chars[chars.len() - 4..].iter().collect();
                                        format!("••••••••••••{tail}")
                                    } else {
                                        "••••••••".to_string()
                                    }
                                } else {
                                    value.to_string()
                                };
                                draw_txt(
                                    &shown,
                                    &self.fmt_body,
                                    RectF {
                                        left: card.left + 14.0,
                                        top: card.top + 23.0,
                                        right: card.right - 14.0,
                                        bottom: card.bottom - 5.0,
                                    },
                                    if value.is_empty() {
                                        col(0.55, 0.60, 0.70, 0.85)
                                    } else {
                                        col(0.97, 0.98, 1.0, 1.0)
                                    },
                                );
                                hits.push(HitItem {
                                    rect: card,
                                    action: Action::FocusAiField(field),
                                });
                                *y += 60.0;
                            };

                            draw_ai_input(
                                &mut self.hits,
                                &mut cur_y,
                                &format!("{} API Key (click & Ctrl+V to paste)", self.store.ai_provider.label()),
                                key_val,
                                key_hint,
                                AiInputField::ApiKey,
                                self.ai_focus == AiInputField::ApiKey,
                                true,
                            );
                            draw_ai_input(
                                &mut self.hits,
                                &mut cur_y,
                                "Model ID",
                                model_val,
                                "e.g. gpt-4o-mini / claude-sonnet-4-20250514 / gemini-2.0-flash",
                                AiInputField::ModelName,
                                self.ai_focus == AiInputField::ModelName,
                                false,
                            );
                            if self.store.ai_provider == AiProvider::Custom {
                                draw_ai_input(
                                    &mut self.hits,
                                    &mut cur_y,
                                    "OpenAI-Compatible Endpoint URL",
                                    &self.store.ai_endpoint_custom,
                                    "https://api.example.com/v1/chat/completions",
                                    AiInputField::CustomEndpoint,
                                    self.ai_focus == AiInputField::CustomEndpoint,
                                    false,
                                );
                            }
                            draw_txt(
                                "Keys are saved locally in %LOCALAPPDATA%\\Koko\\state.txt and sent directly to your chosen provider.",
                                &self.fmt_small,
                                RectF {
                                    left: content_l,
                                    top: cur_y + 4.0,
                                    right: content_r,
                                    bottom: cur_y + 24.0,
                                },
                                col(0.62, 0.68, 0.80, 0.85),
                            );
                        }
                    }
                    SettingsPage::Apps => {
                        let model_status = if is_model_installed() {
                            "Qwen3-0.6B installed locally on this PC"
                        } else {
                            "Not installed yet — download inside Chat tab"
                        };
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E916}", col(0.45, 0.72, 1.0, 1.0), "Focus Timer", "Default Pomodoro duration for Focus mode", &format!("{} min", self.store.focus_minutes), Action::CycleFocusMins);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E77F}", col(0.84, 0.64, 1.0, 1.0), "Clipboard History", "Keep last 7 days of copied snippets & links", self.store.clipboard_capture_enabled, Action::ToggleClipboard);
                        draw_win_toggle(&mut self.hits, &mut cur_y, "\u{E71D}", col(0.34, 0.88, 0.62, 1.0), "Recent Apps Tracking", "Show recently used apps inside the Dock tab", self.store.recent_capture_enabled, Action::ToggleRecentApps);
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E823}", col(0.98, 0.76, 0.34, 1.0), "Daily AI Budget", "Daily time limit shown on the AI Usage tracker", &format!("{} min", self.store.ai_budget_minutes), Action::CycleAiBudget);
                        draw_win_btn(&mut self.hits, &mut cur_y, "\u{E8B7}", col(0.76, 0.62, 1.0, 1.0), "Offline AI Models", model_status, "Open Folder", Action::OpenModelsDir);
                    }
                    SettingsPage::Converter => {
                        let upload_sub = if self.conv_files.is_empty() {
                            "Select one or more images, videos, audio, or PDF files"
                        } else {
                            "Click Upload to pick different files or choose a format below"
                        };
                        draw_win_btn(
                            &mut self.hits,
                            &mut cur_y,
                            "\u{E898}",
                            col(0.98, 0.80, 0.34, 1.0),
                            "Upload File(s)",
                            upload_sub,
                            "Choose Files",
                            Action::ConvPickFiles,
                        );

                        if !self.conv_files.is_empty() {
                            let file_count = self.conv_files.len();
                            let clear_btn = RectF {
                                left: content_r - 78.0,
                                top: cur_y + 2.0,
                                right: content_r,
                                bottom: cur_y + 28.0,
                            };
                            draw_txt(
                                &format!("Selected ({file_count})"),
                                &self.fmt_body,
                                RectF {
                                    left: content_l,
                                    top: cur_y,
                                    right: content_r - 90.0,
                                    bottom: cur_y + 28.0,
                                },
                                col(0.96, 0.97, 1.0, 0.96),
                            );
                            fill_rr(clear_btn, 6.0, col(1.0, 1.0, 1.0, 0.08));
                            stroke_rr(clear_btn, 6.0, col(1.0, 1.0, 1.0, 0.16), 1.0);
                            draw_txt("Clear", &self.fmt_btn, clear_btn, col(0.88, 0.90, 0.95, 0.95));
                            self.hits.push(HitItem {
                                rect: clear_btn,
                                action: Action::ConvClearFiles,
                            });
                            cur_y += 34.0;

                            // Preview up to 4 selected file names
                            let preview_count = file_count.min(4);
                            let box_h = (preview_count as f32) * 20.0 + 16.0
                                + if file_count > 4 { 18.0 } else { 0.0 };
                            let list_r = RectF {
                                left: content_l,
                                top: cur_y,
                                right: content_r,
                                bottom: cur_y + box_h,
                            };
                            fill_rr(list_r, 8.0, col(1.0, 1.0, 1.0, 0.055));
                            stroke_rr(list_r, 8.0, col(1.0, 1.0, 1.0, 0.11), 1.0);
                            let mut ly = cur_y + 8.0;
                            for p in self.conv_files.iter().take(4) {
                                let name = p
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("file");
                                draw_txt(
                                    name,
                                    &self.fmt_small,
                                    RectF {
                                        left: content_l + 12.0,
                                        top: ly,
                                        right: content_r - 12.0,
                                        bottom: ly + 18.0,
                                    },
                                    col(0.86, 0.89, 0.95, 0.92),
                                );
                                ly += 20.0;
                            }
                            if file_count > 4 {
                                draw_txt(
                                    &format!("+ {} more file(s)", file_count - 4),
                                    &self.fmt_small,
                                    RectF {
                                        left: content_l + 12.0,
                                        top: ly,
                                        right: content_r - 12.0,
                                        bottom: ly + 16.0,
                                    },
                                    col(0.68, 0.72, 0.80, 0.85),
                                );
                            }
                            cur_y += box_h + 18.0;

                            // Smart conversion / merge suggestions
                            draw_txt(
                                "Suggested conversions — click to convert & save",
                                &self.fmt_body,
                                RectF {
                                    left: content_l,
                                    top: cur_y,
                                    right: content_r,
                                    bottom: cur_y + 24.0,
                                },
                                col(0.96, 0.97, 1.0, 0.96),
                            );
                            cur_y += 30.0;

                            let suggestions = suggest_conversions(&self.conv_files);
                            let mut cx = content_l;
                            let mut cy = cur_y;
                            let chip_h = 34.0;
                            let gap = 10.0;
                            for sug in suggestions {
                                let chip_w = if sug.is_merge { 156.0 } else { 96.0 };
                                if cx + chip_w > content_r {
                                    cx = content_l;
                                    cy += chip_h + gap;
                                }
                                let chip_r = RectF {
                                    left: cx,
                                    top: cy,
                                    right: cx + chip_w,
                                    bottom: cy + chip_h,
                                };
                                if sug.is_merge {
                                    fill_rr(chip_r, 8.0, col(0.98, 0.76, 0.24, 0.20));
                                    stroke_rr(chip_r, 8.0, col(0.98, 0.76, 0.24, 0.52), 1.2);
                                    draw_txt(
                                        &sug.label,
                                        &self.fmt_btn,
                                        chip_r,
                                        col(1.0, 0.92, 0.72, 1.0),
                                    );
                                } else {
                                    fill_rr(chip_r, 8.0, col(0.38, 0.78, 1.0, 0.14));
                                    stroke_rr(chip_r, 8.0, col(0.38, 0.78, 1.0, 0.36), 1.0);
                                    draw_txt(
                                        &sug.label,
                                        &self.fmt_btn,
                                        chip_r,
                                        col(0.90, 0.96, 1.0, 1.0),
                                    );
                                }
                                self.hits.push(HitItem {
                                    rect: chip_r,
                                    action: Action::ConvRun {
                                        target_ext: sug.target_ext,
                                        is_merge: sug.is_merge,
                                    },
                                });
                                cx += chip_w + gap;
                            }
                            cur_y = cy + chip_h + 18.0;
                        }

                        if !self.conv_status.is_empty() {
                            let status_r = RectF {
                                left: content_l,
                                top: cur_y,
                                right: content_r,
                                bottom: cur_y + 38.0,
                            };
                            if self.conv_is_err {
                                fill_rr(status_r, 8.0, col(0.96, 0.30, 0.36, 0.16));
                                stroke_rr(status_r, 8.0, col(0.96, 0.30, 0.36, 0.45), 1.0);
                                draw_txt(
                                    &self.conv_status,
                                    &self.fmt_small,
                                    RectF {
                                        left: status_r.left + 12.0,
                                        top: status_r.top,
                                        right: status_r.right - 12.0,
                                        bottom: status_r.bottom,
                                    },
                                    col(1.0, 0.80, 0.82, 1.0),
                                );
                            } else {
                                fill_rr(status_r, 8.0, col(0.26, 0.88, 0.54, 0.16));
                                stroke_rr(status_r, 8.0, col(0.26, 0.88, 0.54, 0.45), 1.0);
                                draw_txt(
                                    &self.conv_status,
                                    &self.fmt_small,
                                    RectF {
                                        left: status_r.left + 12.0,
                                        top: status_r.top,
                                        right: status_r.right - 12.0,
                                        bottom: status_r.bottom,
                                    },
                                    col(0.80, 1.0, 0.88, 1.0),
                                );
                            }
                        }
                    }
                }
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
/// Opens the Settings window directly on the File Converter tab, pre-loaded with `files`.
pub fn open_converter_with_files(
    island_hwnd: HWND,
    notify_msg: u32,
    auth_notify_msg: u32,
    store: KokoStore,
    files: Vec<PathBuf>,
) {
    if let Some(existing) = SETTINGS_HWND.with(|c| *c.borrow()) {
        unsafe {
            let ptr = GetWindowLongPtrW(existing, GWLP_USERDATA) as *mut Rc<RefCell<SettingsState>>;
            if !ptr.is_null() {
                if let Ok(mut st) = (*ptr).try_borrow_mut() {
                    st.active_page = SettingsPage::Converter;
                    st.search.clear();
                    if !files.is_empty() {
                        st.conv_files = files;
                        st.conv_status.clear();
                        st.conv_is_err = false;
                    }
                }
            }
            let _ = InvalidateRect(Some(existing), None, false);
            let _ = ShowWindow(existing, SW_SHOW);
            let _ = SetForegroundWindow(existing);
        }
        return;
    }

    open_settings_window(island_hwnd, notify_msg, auth_notify_msg, store);
    SETTINGS_HWND.with(|c| {
        if let Some(hwnd) = *c.borrow() {
            unsafe {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Rc<RefCell<SettingsState>>;
                if !ptr.is_null() {
                    if let Ok(mut st) = (*ptr).try_borrow_mut() {
                        st.active_page = SettingsPage::Converter;
                        st.search.clear();
                        if !files.is_empty() {
                            st.conv_files = files;
                            st.conv_status.clear();
                            st.conv_is_err = false;
                        }
                    }
                    let _ = InvalidateRect(Some(hwnd), None, true);
                }
            }
        }
    });
}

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
    let app_icon = unsafe { LoadIconW(Some(hinstance.into()), PCWSTR(1usize as *const u16)).ok() };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: hinstance.into(),
        hIcon: app_icon.unwrap_or_default(),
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
