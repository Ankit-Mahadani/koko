//! Win32 platform layer: single-instance, DPI, movable DComp window, keyboard focus, tray, and shell.

use std::cell::{Cell, RefCell};

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, NORMAL_PRIORITY_CLASS, OpenProcess, QueryFullProcessImageNameW,
    SetPriorityClass, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus,
    TrackMouseEvent, UnregisterHotKey, HOT_KEY_MODIFIERS, LASTINPUTINFO, MOD_ALT, MOD_CONTROL,
    MOD_SHIFT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, ShellExecuteW, Shell_NotifyIconW, HDROP,
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, KillTimer,
    LoadCursorW, LoadIconW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu,
    TranslateMessage, GWLP_USERDATA, GWL_EXSTYLE, HICON, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTCOLOR, MB_OK, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOREDRAW, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNORMAL,
    SW_SHOWNOACTIVATE,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_CHAR, WM_CLOSE, WM_COMMAND,
    WM_CREATE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NULL, WM_RBUTTONUP, WM_SETCURSOR,
    WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{AppState, AudioCue, InputTarget, LocalDateTime, SystemVitals, UiAction};
use crate::providers::agent::AgentProvider;
use crate::providers::stt::SttProvider;
use crate::providers::audio::{
    adjust_system_volume, list_output_devices, poll_master_volume, toggle_system_mute,
    AudioMeterProvider,
};
use crate::providers::clipboard::{read_clipboard_text, write_clipboard_text};
use crate::providers::dev::poll_dev_snapshot;
use crate::providers::lyrics::LyricsProvider;
use crate::providers::net::poll_pc_download;
use crate::providers::metrics::MetricsProvider;
use crate::providers::notifications::NotificationProvider;
use crate::providers::hud::HudProvider;
use crate::providers::privacy::{is_startup_enabled, poll_privacy_status, set_startup_enabled};
use crate::providers::screentime::{
    read_codex_used_percent, read_opencode_today_stats, scan_running_ai_apps,
};
use crate::providers::updater::UpdateProvider;
use crate::providers::voice::VoiceSpeaker;
use crate::providers::weather::WeatherProvider;
use crate::providers::MediaProvider;
use crate::render::{canvas_physical_size, DCompRenderer};
use crate::settings::CollapsedStyle;
use crate::ui::{
    IslandLayout, IslandMode, IslandTab, CANVAS_HEIGHT_DIP, CANVAS_WIDTH_DIP, TOP_MARGIN_DIP,
};

const ANIM_TIMER_ID: usize = 1;
const IDLE_TIMER_ID: usize = 2;
const OUTSIDE_CLICK_TIMER_ID: usize = 3;
const THIN_PROXIMITY_TIMER_ID: usize = 4;
const ANIM_INTERVAL_MS: u32 = 8;
const IDLE_INTERVAL_MS: u32 = 2200;
const OUTSIDE_CLICK_INTERVAL_MS: u32 = 35;
const THIN_PROXIMITY_INTERVAL_MS: u32 = 55;

const WM_DROPFILES: u32 = 0x0233;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_TRAY_ICON: u32 = WM_APP + 100;
const WM_MEDIA_UPDATED: u32 = WM_APP + 101;
const WM_LYRICS_UPDATED: u32 = WM_APP + 102;
const WM_METRICS_UPDATED: u32 = WM_APP + 103;
const WM_WEATHER_UPDATED: u32 = WM_APP + 104;
const WM_NOTIF_UPDATED: u32 = WM_APP + 105;
const WM_AUDIO_UPDATED: u32 = WM_APP + 106;
const WM_UPDATE_CHANGED: u32 = WM_APP + 107;
const WM_HUD_UPDATED: u32 = WM_APP + 108;
const WM_AGENT_UPDATED: u32 = WM_APP + 109;
const WM_STT_UPDATED: u32 = WM_APP + 110;
const WM_SETTINGS_CHANGED: u32 = WM_APP + 111;
const HOTKEY_TOGGLE_ID: i32 = 1;
const WM_AUTH_UPDATED: u32 = WM_APP + 112;

const CMD_OPEN_SETTINGS: usize = 1015;

const CMD_TOGGLE_VISIBILITY: usize = 1001;
const CMD_TOGGLE_EXPAND: usize = 1002;
const CMD_PET_KOKO: usize = 1003;
const CMD_RESET_POSITION: usize = 1004;
const CMD_TOGGLE_LOCK: usize = 1005;
const CMD_STYLE_STANDARD: usize = 1006;
const CMD_STYLE_EYES: usize = 1007;
const CMD_STYLE_THIN: usize = 1008;
const CMD_TOGGLE_AMBIENT: usize = 1009;
const CMD_TOGGLE_STARTUP: usize = 1010;
const CMD_CHECK_UPDATES: usize = 1011;
const CMD_EXIT: usize = 1012;

/// Owns the named single-instance mutex for the lifetime of the process.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Acquires `Local\KokoSingleInstance`; returns `Ok(None)` if another instance already runs.
    pub fn acquire() -> windows::core::Result<Option<Self>> {
        // SAFETY: Valid static UTF-16 mutex name; handle ownership is transferred to `SingleInstanceGuard`.
        let handle = unsafe { CreateMutexW(None, false, w!("Local\\KokoSingleInstance"))? };
        // SAFETY: `GetLastError` reads the calling thread's last-error code set by `CreateMutexW`.
        let last_err = unsafe { GetLastError() };
        if last_err == ERROR_ALREADY_EXISTS {
            // SAFETY: Valid handle returned by `CreateMutexW`.
            let _ = unsafe { CloseHandle(handle) };
            return Ok(None);
        }
        Ok(Some(Self { handle }))
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        // SAFETY: `self.handle` is a valid mutex handle owned exclusively by this guard.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// Enables Per-Monitor V2 DPI awareness before any window is created.
pub fn enable_per_monitor_dpi() {
    // SAFETY: Standard process-wide DPI configuration call before window creation.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Uses normal scheduling priority so UI springs and mini-games never stutter.
pub fn apply_polite_priority() {
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle valid for the current process.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS) };
}

struct WindowController {
    hwnd: HWND,
    dpi: f32,
    state: AppState,
    renderer: DCompRenderer,
    media_provider: MediaProvider,
    lyrics_provider: LyricsProvider,
    metrics_provider: MetricsProvider,
    weather_provider: WeatherProvider,
    notif_provider: NotificationProvider,
    audio_provider: AudioMeterProvider,
    update_provider: UpdateProvider,
    hud_provider: HudProvider,
    agent_provider: AgentProvider,
    stt_provider: SttProvider,
    voice: VoiceSpeaker,
    heartbeat_ticks: u32,
    anim_running: bool,
    outside_watch_running: bool,
    thin_watch_running: bool,
    prev_mouse_down: bool,
    in_context_menu: Cell<bool>,
    tracking_leave: bool,
    pointer_down: bool,
    is_dragging: bool,
    drag_start_pt: POINT,
    win_start_pt: POINT,
    last_rgn: Option<[i32; 5]>,
    in_game_overlay_pos: bool,
    applied_hotkey: String,
    tray_icon: Option<TrayIcon>,
}

impl WindowController {
    fn new(hwnd: HWND, log_enabled: bool) -> windows::core::Result<Self> {
        let dpi = unsafe { GetDpiForWindow(hwnd) as f32 }.max(96.0);
        let mut state = AppState::new(log_enabled, query_local_datetime());
        if !cfg!(debug_assertions) && state.store.run_at_startup {
            let _ = set_startup_enabled(true);
        }
        state.vitals = query_system_vitals();
        state.logger.push("koko initialized");

        if let Some((saved_x, saved_y)) = state.store.window_pos {
            position_window_at(hwnd, dpi, saved_x, saved_y);
        } else {
            position_window_top_center(hwnd, dpi);
        }

        let renderer = DCompRenderer::new(hwnd, dpi)?;
        let media_provider = MediaProvider::start(hwnd, WM_MEDIA_UPDATED);
        let mut lyrics_provider = LyricsProvider::start(hwnd, WM_LYRICS_UPDATED);
        let metrics_provider = MetricsProvider::start(hwnd, WM_METRICS_UPDATED);
        let weather_provider = WeatherProvider::start(
            hwnd,
            WM_WEATHER_UPDATED,
            state.store.weather_enabled,
            state.store.weather_city.clone(),
        );
        let notif_provider = NotificationProvider::start(hwnd, WM_NOTIF_UPDATED);
        let audio_provider = AudioMeterProvider::start(hwnd, WM_AUDIO_UPDATED);
        let update_provider = UpdateProvider::start(hwnd, WM_UPDATE_CHANGED);
        let hud_provider = HudProvider::start(hwnd, WM_HUD_UPDATED);
        let agent_provider = AgentProvider::start(hwnd, WM_AGENT_UPDATED);
        let stt_provider = SttProvider::new(hwnd, WM_STT_UPDATED);
        let _ = state.apply_agent_snapshot(agent_provider.snapshot());
        let initial_snap = media_provider.snapshot();
        lyrics_provider.request_for_track(initial_snap.track_query());
        state.set_media(initial_snap);
        state.set_lyrics(lyrics_provider.state());
        state.set_weather(weather_provider.state());
        state.set_notifications(notif_provider.snapshot());
        state.running_ai_apps = scan_running_ai_apps();
        state.codex_quota_pct = read_codex_used_percent();
        state.opencode_today = read_opencode_today_stats();
        state.privacy = poll_privacy_status();
        if let Some(vol) = poll_master_volume() {
            state.volume = vol;
        }
        state.audio_devices = list_output_devices();
        state.dev = poll_dev_snapshot(&state.store.watched_repo, true);
        let voice = VoiceSpeaker::start();
        if state.is_onboarding() {
            state.active_input = Some(InputTarget::UserName);
        }
        if let Some(clip) = read_clipboard_text(hwnd) {
            state.on_clipboard_text(clip);
        }

        let tray_icon = TrayIcon::create(hwnd).ok();

        let mut controller = Self {
            hwnd,
            dpi,
            state,
            renderer,
            media_provider,
            lyrics_provider,
            metrics_provider,
            weather_provider,
            notif_provider,
            audio_provider,
            update_provider,
            hud_provider,
            agent_provider,
            stt_provider,
            voice,
            heartbeat_ticks: 0,
            anim_running: false,
            outside_watch_running: false,
            thin_watch_running: false,
            prev_mouse_down: false,
            in_context_menu: Cell::new(false),
            tracking_leave: false,
            pointer_down: false,
            is_dragging: false,
            drag_start_pt: POINT::default(),
            win_start_pt: POINT::default(),
            last_rgn: None,
            in_game_overlay_pos: false,
            applied_hotkey: String::new(),
            tray_icon,
        };

        apply_toggle_hotkey(hwnd, &controller.state.store.toggle_hotkey);
        controller.applied_hotkey = controller.state.store.toggle_hotkey.clone();

        controller.sync_region_and_render();
        controller.renderer.trim_memory();
        unsafe {
            DragAcceptFiles(hwnd, true);
            let _ = AddClipboardFormatListener(hwnd);
            SetTimer(Some(hwnd), IDLE_TIMER_ID, IDLE_INTERVAL_MS, None);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        if controller.state.active_input.is_some() {
            set_keyboard_focus_mode(hwnd, true);
        }
        Ok(controller)
    }

    fn sync_animation_timer(&mut self) {
        let should_run = self.state.needs_animation();
        if should_run && !self.anim_running {
            unsafe {
                let _ = timeBeginPeriod(1);
                SetTimer(Some(self.hwnd), ANIM_TIMER_ID, ANIM_INTERVAL_MS, None);
            }
            self.anim_running = true;
        } else if !should_run && self.anim_running {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), ANIM_TIMER_ID);
                let _ = timeEndPeriod(1);
            }
            self.anim_running = false;
        }

        let should_watch = self.state.is_visible && self.state.mode == IslandMode::Expanded;
        if should_watch && !self.outside_watch_running {
            self.prev_mouse_down = any_mouse_button_down();
            unsafe {
                SetTimer(
                    Some(self.hwnd),
                    OUTSIDE_CLICK_TIMER_ID,
                    OUTSIDE_CLICK_INTERVAL_MS,
                    None,
                );
            }
            self.outside_watch_running = true;
        } else if !should_watch && self.outside_watch_running {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), OUTSIDE_CLICK_TIMER_ID);
            }
            self.outside_watch_running = false;
        }

        let should_thin_watch = self.state.is_visible
            && self.state.mode == IslandMode::Collapsed
            && self.state.store.collapsed_style == CollapsedStyle::ThinBar;
        if should_thin_watch && !self.thin_watch_running {
            unsafe {
                SetTimer(
                    Some(self.hwnd),
                    THIN_PROXIMITY_TIMER_ID,
                    THIN_PROXIMITY_INTERVAL_MS,
                    None,
                );
            }
            self.thin_watch_running = true;
        } else if !should_thin_watch && self.thin_watch_running {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), THIN_PROXIMITY_TIMER_ID);
            }
            self.thin_watch_running = false;
        }
    }

    fn sync_region_and_render(&mut self) {
        let want_game_hud = self.state.game_overlay_active();
        if want_game_hud && !self.in_game_overlay_pos {
            self.in_game_overlay_pos = true;
            position_window_top_right(self.hwnd, self.dpi);
        } else if !want_game_hud && self.in_game_overlay_pos {
            self.in_game_overlay_pos = false;
            if let Some((sx, sy)) = self.state.store.window_pos {
                position_window_at(self.hwnd, self.dpi, sx, sy);
            } else {
                position_window_top_center(self.hwnd, self.dpi);
            }
        }
        let layout = self.state.layout();
        if self.state.is_visible {
            let scale = self.dpi / 96.0;
            let rgn = if want_game_hud {
                let hud_w = 340.0;
                let hud_h = 26.0;
                let cx = (layout.pill.left + layout.pill.right) * 0.5;
                let left = (cx - hud_w * 0.5).max(0.0);
                [
                    (left * scale).floor() as i32,
                    (layout.pill.top * scale).floor() as i32,
                    ((left + hud_w) * scale).ceil() as i32 + 1,
                    ((layout.pill.top + hud_h) * scale).ceil() as i32 + 1,
                    (5.0 * 2.0 * scale).round() as i32,
                ]
            } else {
                [
                    (layout.pill.left * scale).floor() as i32,
                    (layout.pill.top * scale).floor() as i32,
                    (layout.pill.right * scale).ceil() as i32 + 1,
                    (layout.pill.bottom * scale).ceil() as i32 + 1,
                    (layout.radius * 2.0 * scale).round() as i32,
                ]
            };
            let rgn_changed = match self.last_rgn {
                None => true,
                Some(prev) if !self.anim_running => prev != rgn,
                Some(prev) => {
                    (prev[0] - rgn[0]).abs() >= 6
                        || (prev[1] - rgn[1]).abs() >= 6
                        || (prev[2] - rgn[2]).abs() >= 6
                        || (prev[3] - rgn[3]).abs() >= 6
                }
            };
            if rgn_changed {
                let hrgn = unsafe {
                    CreateRoundRectRgn(rgn[0], rgn[1], rgn[2], rgn[3], rgn[4], rgn[4])
                };
                if !hrgn.is_invalid() {
                    let applied = unsafe {
                        windows::Win32::Graphics::Gdi::SetWindowRgn(self.hwnd, Some(hrgn), false)
                    };
                    if applied == 0 {
                        let _ = unsafe { CloseHandle(HANDLE(hrgn.0)) };
                    } else {
                        self.last_rgn = Some(rgn);
                    }
                }
            }
        }

        if self.state.take_stop_sfx() {
            self.voice.stop_sfx();
        }
        if let Some(cue) = self.state.take_audio_cue() {
            if !self.voice.is_busy() {
                match cue {
                    AudioCue::HusSfx => self.voice.play_hus_sfx(),
                    AudioCue::OnboardingMusic => self.voice.play_onboarding_loop(),
                    AudioCue::Situational(sfx) => self.voice.play_situational(sfx),
                    AudioCue::Speak(text) => {
                        self.voice.speak(&text, self.state.store.voice_engine);
                    }
                }
            }
        }
        let _ = self.renderer.render(&self.state, &layout);
        self.metrics_provider
            .set_active(self.state.wants_metrics_polling());
        self.audio_provider
            .set_active(self.state.wants_audio_metering());
        self.sync_animation_timer();
    }

    fn apply_visibility(&mut self) {
        unsafe {
            let _ = ShowWindow(
                self.hwnd,
                if self.state.is_visible {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
        }
        self.sync_region_and_render();
    }

    fn handle_ui_action(&mut self, action: UiAction) {
        match action {
            UiAction::None => {}
            UiAction::Media(cmd) => self.media_provider.send_command(cmd),
            UiAction::EnableKeyboardInput(enable) => set_keyboard_focus_mode(self.hwnd, enable),
            UiAction::LaunchApp(path) => launch_app_path(&path),
            UiAction::FocusCompleted => {
                let _ = unsafe { MessageBeep(MB_OK) };
            }
            UiAction::ConfigureWeather { enabled, city } => {
                set_keyboard_focus_mode(self.hwnd, false);
                self.weather_provider.configure(enabled, city);
                self.state.set_weather(self.weather_provider.state());
            }
            UiAction::RefreshWeather => {
                self.weather_provider.refresh_now();
                self.state.set_weather(self.weather_provider.state());
            }
            UiAction::RefreshDev => {
                set_keyboard_focus_mode(self.hwnd, false);
                self.state.dev = poll_dev_snapshot(&self.state.store.watched_repo, true);
            }
            UiAction::DismissNotification(id) => {
                self.notif_provider.dismiss(id);
            }
            UiAction::ClearNotifications => {
                self.notif_provider.clear_all();
            }
            UiAction::CopyClipboard(text) => {
                let _ = write_clipboard_text(self.hwnd, &text);
            }
            UiAction::ReorientPosition => {
                position_window_top_center(self.hwnd, self.dpi);
            }
            UiAction::OpenSoundSettings => {
                launch_app_path("ms-settings:sound");
            }
            UiAction::InstallUpdate => {
                self.update_provider.install_now();
            }
            UiAction::RecheckUpdate => {
                self.update_provider.check_now();
            }
            UiAction::OpenUrl(url) => {
                launch_app_path(&url);
            }
            UiAction::OpenSettingsWindow => {
                crate::settings_window::open_settings_window(
                    self.hwnd,
                    WM_SETTINGS_CHANGED,
                    WM_AUTH_UPDATED,
                    self.state.store.clone(),
                );
            }
            UiAction::OpenAppSearch => {
                crate::search_popup::open_search_popup(self.hwnd, self.state.store.theme_preset);
            }
            UiAction::OpenShelfConverter => {
                let files: Vec<std::path::PathBuf> = self
                    .state
                    .shelf_files
                    .iter()
                    .map(|it| std::path::PathBuf::from(&it.path))
                    .collect();
                crate::settings_window::open_converter_with_files(
                    self.hwnd,
                    WM_SETTINGS_CHANGED,
                    WM_AUTH_UPDATED,
                    self.state.store.clone(),
                    files,
                );
            }
            UiAction::AgentDownload => {
                self.agent_provider.start_download();
            }
            UiAction::AgentUnload => {
                self.agent_provider.unload();
            }
            UiAction::AgentAsk(prompt) => {
                self.agent_provider.ask(prompt);
            }
            UiAction::AgentMicToggle => {
                if self.stt_provider.is_listening() {
                    self.stt_provider.stop_listening();
                } else {
                    self.stt_provider.start_listening();
                }
                self.state.stt_listening = self.stt_provider.is_listening();
            }
            UiAction::AgentSetVolume(pct) => {
                if let Some(cur) = poll_master_volume() {
                    let delta_steps = ((pct as i32 - cur.percent as i32) / 2).clamp(-50, 50);
                    if delta_steps != 0 {
                        let _ = adjust_system_volume(delta_steps);
                    }
                }
            }
            UiAction::AgentSetMute(want_muted) => {
                if let Some(cur) = poll_master_volume() {
                    if cur.muted != want_muted {
                        let _ = toggle_system_mute();
                    }
                }
            }
            UiAction::RunShellCommand(cmd) => {
                std::thread::spawn(move || {
                    let _ = std::process::Command::new("cmd")
                        .args(["/C", &cmd])
                        .spawn();
                });
            }
        }
    }

    fn to_dip(&self, lparam: LPARAM) -> (f32, f32) {
        let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
        let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
        let scale = (self.dpi / 96.0).max(1.0);
        (x_px / scale, y_px / scale)
    }
}

fn show_popup_menu(
    hwnd: HWND,
    is_collapsed: bool,
    is_visible: bool,
    is_locked: bool,
    ambient_on: bool,
    style: CollapsedStyle,
) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let expand_label = if is_collapsed {
            w!("Expand Island")
        } else {
            w!("Collapse Island")
        };
        let vis_label = if is_visible {
            w!("Hide Island")
        } else {
            w!("Show Island")
        };
        let lock_flags = if is_locked {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let amb_flags = if ambient_on {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let std_flags = if style == CollapsedStyle::Standard {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let eyes_flags = if style == CollapsedStyle::EyesOnly {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let thin_flags = if style == CollapsedStyle::ThinBar {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };

        let startup_flags = if is_startup_enabled() {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };

        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_EXPAND, expand_label);
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_SETTINGS, w!("Koko Settings..."));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, std_flags, CMD_STYLE_STANDARD, w!("Mode: Standard"));
        let _ = AppendMenuW(menu, eyes_flags, CMD_STYLE_EYES, w!("Mode: Eyes Only (Compact)"));
        let _ = AppendMenuW(menu, thin_flags, CMD_STYLE_THIN, w!("Mode: Thin Top Bar"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, amb_flags, CMD_TOGGLE_AMBIENT, w!("Ambient Light"));
        let _ = AppendMenuW(menu, lock_flags, CMD_TOGGLE_LOCK, w!("Lock Position"));
        let _ = AppendMenuW(menu, startup_flags, CMD_TOGGLE_STARTUP, w!("Run at Startup"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_CHECK_UPDATES, w!("Check for Updates"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_RESET_POSITION, w!("Reorient (Top Center)"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_PET_KOKO, w!("Pet Koko"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_VISIBILITY, vis_label);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, w!("Exit Koko"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

fn any_mouse_button_down() -> bool {
    unsafe {
        (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(0x02) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(0x04) as u16 & 0x8000) != 0
    }
}

fn cursor_near_pill(
    hwnd: HWND,
    dpi: f32,
    layout: &IslandLayout,
    pad_x: f32,
    pad_y: f32,
) -> bool {
    let mut pt = POINT::default();
    let mut rect = RECT::default();
    unsafe {
        if !GetCursorPos(&mut pt).is_ok() || !GetWindowRect(hwnd, &mut rect).is_ok() {
            return false;
        }
    }
    let scale = (dpi / 96.0).max(1.0);
    let x_dip = (pt.x - rect.left) as f32 / scale;
    let y_dip = (pt.y - rect.top) as f32 / scale;
    x_dip >= layout.pill.left - pad_x
        && x_dip <= layout.pill.right + pad_x
        && y_dip >= layout.pill.top - pad_y
        && y_dip <= layout.pill.bottom + pad_y
}

fn cursor_inside_pill(hwnd: HWND, dpi: f32, layout: &IslandLayout) -> bool {
    cursor_near_pill(hwnd, dpi, layout, 0.0, 0.0)
}

impl Drop for WindowController {
    fn drop(&mut self) {
        self.state.store.save();
        self.state.logger.push("koko shutting down");
        self.state.logger.flush_to_file();
        if let Some(mut tray) = self.tray_icon.take() {
            tray.remove();
        }
    }
}

struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    owns_icon: bool,
}

impl TrayIcon {
    fn create(hwnd: HWND) -> windows::core::Result<Self> {
        let (hicon, owns_icon) = create_koko_tray_icon();
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: hicon,
            ..Default::default()
        };
        let tip = "Koko Dynamic Island";
        for (idx, unit) in tip.encode_utf16().enumerate() {
            if idx + 1 < nid.szTip.len() {
                nid.szTip[idx] = unit;
            }
        }

        // SAFETY: Valid `NOTIFYICONDATAW` pointing to our live HWND and valid HICON.
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
        if !ok.as_bool() {
            if owns_icon {
                let _ = unsafe { DestroyIcon(hicon) };
            }
            return Err(windows::core::Error::from_thread());
        }

        Ok(Self {
            hwnd,
            hicon,
            owns_icon,
        })
    }

    fn remove(&mut self) {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        };
        // SAFETY: Removes previously added tray icon.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        if self.owns_icon && !self.hicon.is_invalid() {
            let _ = unsafe { DestroyIcon(self.hicon) };
            self.hicon = HICON::default();
        }
    }
}

/// Loads the embedded Koko app logo (`IDI = 1`) at `16x16` for the tray, with procedural fallback.
fn create_koko_tray_icon() -> (HICON, bool) {
    if let Ok(hmodule) = unsafe { GetModuleHandleW(None) } {
        let hinstance: HINSTANCE = hmodule.into();
        if let Ok(handle) = unsafe {
            LoadImageW(
                Some(hinstance),
                PCWSTR(1usize as *const u16),
                IMAGE_ICON,
                16,
                16,
                LR_DEFAULTCOLOR,
            )
        } {
            if !handle.is_invalid() {
                return (HICON(handle.0), true);
            }
        }
    }

    const SIZE: usize = 16;
    let mut xor_bits = [0u8; SIZE * SIZE * 4];
    let and_bits = [0u8; SIZE * (SIZE / 8)];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as f32 + 0.5) - 8.0;
            let dy = (y as f32 + 0.5) - 8.0;
            let dist = (dx * dx + dy * dy).sqrt();
            let offset = (y * SIZE + x) * 4;

            if dist <= 7.2 {
                let is_left_eye = (x == 5) && (y == 7 || y == 8);
                let is_right_eye = (x == 10) && (y == 7 || y == 8);
                if is_left_eye || is_right_eye {
                    xor_bits[offset] = 255;
                    xor_bits[offset + 1] = 235;
                    xor_bits[offset + 2] = 175;
                    xor_bits[offset + 3] = 255;
                } else if dist >= 6.2 {
                    xor_bits[offset] = 95;
                    xor_bits[offset + 1] = 85;
                    xor_bits[offset + 2] = 75;
                    xor_bits[offset + 3] = 255;
                } else {
                    xor_bits[offset] = 26;
                    xor_bits[offset + 1] = 18;
                    xor_bits[offset + 2] = 14;
                    xor_bits[offset + 3] = 255;
                }
            }
        }
    }

    if let Ok(icon) = unsafe {
        CreateIcon(
            None,
            SIZE as i32,
            SIZE as i32,
            1,
            32,
            and_bits.as_ptr(),
            xor_bits.as_ptr(),
        )
    } {
        return (icon, true);
    }

    let fallback = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    (fallback, false)
}

/// Creates the movable DirectComposition Dynamic Island window.
pub fn create_island_window(log_enabled: bool) -> windows::core::Result<HWND> {
    let class_name = w!("KokoIslandWindow");
    // SAFETY: Null module name queries the executable's own HMODULE.
    let hmodule = unsafe { GetModuleHandleW(None)? };
    let hinstance: HINSTANCE = hmodule.into();
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW).ok() };

    let app_icon = unsafe { LoadIconW(Some(hinstance), PCWSTR(1usize as *const u16)).ok() };

    let wc = WNDCLASSW {
        lpfnWndProc: Some(island_wnd_proc),
        hInstance: hinstance,
        hIcon: app_icon.unwrap_or_default(),
        hCursor: cursor.unwrap_or_default(),
        lpszClassName: class_name,
        ..Default::default()
    };

    // SAFETY: `wc` points to valid static class name and `island_wnd_proc`.
    unsafe {
        RegisterClassW(&wc);
    }

    let initial_param = Box::into_raw(Box::new(log_enabled)) as isize;
    let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;

    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class_name,
            w!("Koko"),
            WS_POPUP,
            0,
            0,
            CANVAS_WIDTH_DIP as i32,
            CANVAS_HEIGHT_DIP as i32,
            None,
            None,
            Some(hinstance),
            Some(initial_param as *const core::ffi::c_void),
        )?
    };
    Ok(hwnd)
}

/// Blocks in `GetMessageW` until `WM_QUIT`, consuming zero CPU while static.
pub fn run_message_loop() -> i32 {
    let mut msg = MSG::default();
    loop {
        // SAFETY: `msg` is a valid stack `MSG`; `None` drains all messages for this thread.
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if status.0 <= 0 {
            return msg.wParam.0 as i32;
        }
        // SAFETY: `msg` was populated by `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn position_window_top_center(hwnd: HWND, dpi: f32) {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mon_left, mon_top, mon_width) = if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
        (
            mi.rcMonitor.left,
            mi.rcMonitor.top,
            mi.rcMonitor.right - mi.rcMonitor.left,
        )
    } else {
        (0, 0, 1920)
    };

    let (phys_w, phys_h) = canvas_physical_size(dpi);
    let x = mon_left + (mon_width - phys_w as i32) / 2;
    let y = mon_top + (TOP_MARGIN_DIP * dpi / 96.0).round() as i32;

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            phys_w as i32,
            phys_h as i32,
            SWP_NOACTIVATE | SWP_NOREDRAW,
        );
    }
}

fn position_window_top_right(hwnd: HWND, dpi: f32) {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mon_left, mon_top, mon_width) = if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
        (
            mi.rcMonitor.left,
            mi.rcMonitor.top,
            mi.rcMonitor.right - mi.rcMonitor.left,
        )
    } else {
        (0, 0, 1920)
    };
    let (phys_w, phys_h) = canvas_physical_size(dpi);
    let hud_w = (340.0 * dpi / 96.0).round() as i32;
    let margin = (14.0 * dpi / 96.0).round() as i32;
    let x = mon_left + mon_width - (phys_w as i32 + hud_w) / 2 - margin;
    let y = mon_top + margin;
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            phys_w as i32,
            phys_h as i32,
            SWP_NOACTIVATE | SWP_NOREDRAW,
        );
    }
}

fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk: Option<u32> = None;
    for raw in spec.split('+') {
        let tok = raw.trim().to_ascii_uppercase();
        if tok.is_empty() {
            continue;
        }
        match tok.as_str() {
            "ALT" => mods |= MOD_ALT,
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
            "SHIFT" => mods |= MOD_SHIFT,
            "WIN" | "SUPER" | "META" => mods |= MOD_WIN,
            "SPACE" => vk = Some(0x20),
            "TAB" => vk = Some(0x09),
            "ENTER" => vk = Some(0x0D),
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    vk = Some(b as u32);
                }
            }
            s if s.starts_with('F') => {
                if let Ok(n) = s[1..].parse::<u32>() {
                    if (1..=12).contains(&n) {
                        vk = Some(0x6F + n);
                    }
                }
            }
            _ => {}
        }
    }
    Some((mods, vk?))
}

fn apply_toggle_hotkey(hwnd: HWND, spec: &str) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_TOGGLE_ID);
        if let Some((mods, vk)) = parse_hotkey(spec) {
            let _ = RegisterHotKey(Some(hwnd), HOTKEY_TOGGLE_ID, mods, vk);
        }
    }
}

fn position_window_at(hwnd: HWND, dpi: f32, raw_x: i32, raw_y: i32) {
    let (phys_w, phys_h) = canvas_physical_size(dpi);
    let (x, y) = clamp_to_virtual_screen(raw_x, raw_y, phys_w as i32, phys_h as i32);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            phys_w as i32,
            phys_h as i32,
            SWP_NOACTIVATE | SWP_NOREDRAW,
        );
    }
}

fn clamp_to_virtual_screen(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(480);
        let max_x = (vx + vw - w / 2).max(vx);
        let min_x = vx - w / 2;
        let max_y = (vy + vh - 60).max(vy);
        let _ = h;
        (x.clamp(min_x, max_x), y.clamp(vy, max_y))
    }
}

fn set_keyboard_focus_mode(hwnd: HWND, enable: bool) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let no_act = WS_EX_NOACTIVATE.0 as isize;
        let next_style = if enable {
            style & !no_act
        } else {
            style | no_act
        };
        if next_style != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_style);
        }
        if enable {
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }
}

fn launch_app_path(path: &str) {
    let path = path.to_string();
    let _ = std::thread::Builder::new()
        .name("koko-launch".to_string())
        .spawn(move || unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let target = HSTRING::from(path.as_str());
            let _ = ShellExecuteW(
                None,
                w!("open"),
                &target,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if hr.is_ok() {
                CoUninitialize();
            }
        });
}

fn query_local_datetime() -> LocalDateTime {
    let st = unsafe { GetLocalTime() };
    LocalDateTime {
        year: st.wYear as i32,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
    }
}

fn query_system_vitals() -> SystemVitals {
    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let ram_pct = if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
        mem.dwMemoryLoad.min(100) as u8
    } else {
        0
    };

    let mut pwr = SYSTEM_POWER_STATUS::default();
    let (battery_pct, ac_online) = if unsafe { GetSystemPowerStatus(&mut pwr) }.is_ok() {
        let pct = if pwr.BatteryLifePercent <= 100 && (pwr.BatteryFlag & 128) == 0 {
            Some(pwr.BatteryLifePercent)
        } else {
            None
        };
        (pct, pwr.ACLineStatus == 1)
    } else {
        (None, true)
    };

    SystemVitals {
        ram_pct,
        battery_pct,
        ac_online,
    }
}

fn query_foreground_exe_path() -> Option<String> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(proc_handle);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

fn query_user_idle_ms() -> u32 {
    let mut lii = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if unsafe { GetLastInputInfo(&mut lii) }.as_bool() {
        let now = unsafe { GetTickCount() };
        now.wrapping_sub(lii.dwTime)
    } else {
        0
    }
}

fn sample_global_cursor_norm(hwnd: HWND) -> Option<(f32, f32)> {
    let mut pt = POINT::default();
    let mut rect = RECT::default();
    unsafe {
        if !GetCursorPos(&mut pt).is_ok() || !GetWindowRect(hwnd, &mut rect).is_ok() {
            return None;
        }
    }
    let cx = (rect.left + rect.right) as f32 * 0.5;
    let cy = (rect.top + rect.bottom) as f32 * 0.5;
    let norm_x = ((pt.x as f32) - cx) / 520.0;
    let norm_y = ((pt.y as f32) - cy) / 360.0;
    Some((norm_x.clamp(-1.0, 1.0), norm_y.clamp(-1.0, 1.0)))
}

unsafe extern "system" fn island_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let createstruct = unsafe {
            &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW)
        };
        let log_ptr = createstruct.lpCreateParams as *mut bool;
        let log_enabled = if !log_ptr.is_null() {
            unsafe { *Box::from_raw(log_ptr) }
        } else {
            false
        };

        match WindowController::new(hwnd, log_enabled) {
            Ok(controller) => {
                let boxed = Box::new(RefCell::new(controller));
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(boxed) as isize) };
                return LRESULT(0);
            }
            Err(_) => return LRESULT(-1),
        }
    }

    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut RefCell<WindowController>;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let cell = unsafe { &*ptr };

    match msg {
        WM_TIMER => {
            let deferred_action = {
                let Ok(mut ctrl) = cell.try_borrow_mut() else {
                    return LRESULT(0);
                };
                let mut deferred_action = UiAction::None;
                match wparam.0 {
                    ANIM_TIMER_ID => {
                        if ctrl.state.pet.wants_global_cursor() {
                            if let Some((nx, ny)) = sample_global_cursor_norm(hwnd) {
                                ctrl.state.on_global_cursor(nx, ny);
                            }
                        }
                        deferred_action = ctrl.state.step();
                        ctrl.sync_region_and_render();
                    }
                IDLE_TIMER_ID => {
                    ctrl.heartbeat_ticks = ctrl.heartbeat_ticks.wrapping_add(1);
                    let idle_ms = query_user_idle_ms();
                    let local_now = query_local_datetime();
                    let vitals = query_system_vitals();
                    let fg_exe = query_foreground_exe_path();
                    if let Some(ref exe) = fg_exe {
                        crate::providers::icons::register_exe_path(exe);
                    }
                    if ctrl.state.store.recent_capture_enabled {
                        if let Some(ref exe) = fg_exe {
                            ctrl.state.record_recent_exe(exe.clone());
                        }
                    }
                    let game_busy = ctrl.state.mini_game.active
                        || ctrl.state.runner_game.active
                        || (ctrl.state.mode == IslandMode::Expanded
                            && ctrl.state.active_tab == IslandTab::Games);
                    let running_ai = if !game_busy
                        && (ctrl.heartbeat_ticks == 1 || ctrl.heartbeat_ticks % 2 == 0)
                    {
                        scan_running_ai_apps()
                    } else {
                        ctrl.state.running_ai_apps.clone()
                    };
                    let codex_quota = if !game_busy
                        && (ctrl.heartbeat_ticks == 1 || ctrl.heartbeat_ticks % 10 == 0)
                    {
                        read_codex_used_percent()
                    } else {
                        None
                    };
                    let opencode_today = if !game_busy
                        && (ctrl.heartbeat_ticks == 1 || ctrl.heartbeat_ticks % 10 == 0)
                    {
                        read_opencode_today_stats()
                    } else {
                        None
                    };
                    let privacy = poll_privacy_status();
                    let vol = poll_master_volume();
                    let pc_dl = poll_pc_download();
                    ctrl.state.set_pc_download(pc_dl);
                    let devs = if !game_busy && ctrl.heartbeat_ticks % 5 == 0 {
                        Some(list_output_devices())
                    } else {
                        None
                    };
                    let dev = if !game_busy && ctrl.heartbeat_ticks % 2 == 0 {
                        Some(poll_dev_snapshot(
                            &ctrl.state.store.watched_repo,
                            ctrl.heartbeat_ticks % 6 == 0,
                        ))
                    } else {
                        None
                    };
                    ctrl.state.on_heartbeat(
                        idle_ms,
                        local_now,
                        vitals,
                        privacy,
                        vol,
                        devs,
                        dev,
                        fg_exe.as_deref(),
                        running_ai,
                        codex_quota,
                        opencode_today,
                    );
                    if ctrl.state.pet.wants_global_cursor() {
                        if let Some((nx, ny)) = sample_global_cursor_norm(hwnd) {
                            ctrl.state.on_global_cursor(nx, ny);
                        }
                    }
                    ctrl.sync_region_and_render();
                    if ctrl.heartbeat_ticks == 2
                        || (!ctrl.anim_running
                            && idle_ms >= 30_000
                            && ctrl.heartbeat_ticks % 25 == 2)
                    {
                        ctrl.renderer.trim_memory();
                    }
                }
                OUTSIDE_CLICK_TIMER_ID => {
                    let down = any_mouse_button_down();
                    let just_pressed = down && !ctrl.prev_mouse_down;
                    ctrl.prev_mouse_down = down;
                    if just_pressed
                        && ctrl.state.mode == IslandMode::Expanded
                        && !ctrl.pointer_down
                        && !ctrl.is_dragging
                        && !ctrl.in_context_menu.get()
                        && !ctrl.state.keeps_open_on_outside_click()
                        && !cursor_inside_pill(hwnd, ctrl.dpi, &ctrl.state.layout())
                    {
                        ctrl.state.clear_input_focus();
                        ctrl.state.set_mode(IslandMode::Collapsed);
                        set_keyboard_focus_mode(hwnd, false);
                        ctrl.sync_region_and_render();
                    }
                }
                THIN_PROXIMITY_TIMER_ID => {
                    if !ctrl.in_context_menu.get() {
                        let layout = ctrl.state.layout();
                        let (px, py) = if ctrl.state.thin_peek_active {
                            (8.0, 8.0)
                        } else {
                            (0.0, 0.0)
                        };
                        let was_peek = ctrl.state.thin_peek_active;
                        let near = cursor_near_pill(hwnd, ctrl.dpi, &layout, px, py);
                        ctrl.state.on_thin_proximity(near);
                        if ctrl.state.mode == IslandMode::Collapsed && !was_peek && ctrl.state.thin_peek_active {
                            ctrl.stt_provider.start_listening();
                            ctrl.state.stt_listening = ctrl.stt_provider.is_listening();
                        }
                        ctrl.sync_region_and_render();
                    }
                }
                _ => {}
                }
                deferred_action
            };
            if !matches!(deferred_action, UiAction::None) {
                if let Ok(mut ctrl) = cell.try_borrow_mut() {
                    ctrl.handle_ui_action(deferred_action);
                    ctrl.sync_region_and_render();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let mut pt = POINT::default();
            let mut rect = RECT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = GetWindowRect(hwnd, &mut rect);
            }
            ctrl.pointer_down = true;
            ctrl.is_dragging = false;
            ctrl.drag_start_pt = pt;
            ctrl.win_start_pt = POINT {
                x: rect.left,
                y: rect.top,
            };
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            if ctrl.pointer_down && !ctrl.state.store.is_locked {
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                let dx = pt.x - ctrl.drag_start_pt.x;
                let dy = pt.y - ctrl.drag_start_pt.y;
                if !ctrl.is_dragging && (dx.abs() >= 5 || dy.abs() >= 5) {
                    ctrl.is_dragging = true;
                    unsafe {
                        SetCapture(hwnd);
                    }
                }
                if ctrl.is_dragging {
                    let (phys_w, phys_h) = canvas_physical_size(ctrl.dpi);
                    let (nx, ny) = clamp_to_virtual_screen(
                        ctrl.win_start_pt.x + dx,
                        ctrl.win_start_pt.y + dy,
                        phys_w as i32,
                        phys_h as i32,
                    );
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            nx,
                            ny,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
                        );
                    }
                    return LRESULT(0);
                }
            }

            if !ctrl.tracking_leave {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                    ctrl.tracking_leave = true;
                }
            }
            let was_hovered = ctrl.state.is_hovered;
            let was_mode = ctrl.state.mode;
            let (x_dip, y_dip) = ctrl.to_dip(lparam);
            ctrl.state.on_mouse_move(x_dip, y_dip);
            if ctrl.state.mode == IslandMode::Collapsed && !was_hovered && ctrl.state.is_hovered {
                ctrl.stt_provider.start_listening();
                ctrl.state.stt_listening = ctrl.stt_provider.is_listening();
            } else if was_mode == IslandMode::Collapsed && ctrl.state.mode == IslandMode::Expanded {
                ctrl.stt_provider.stop_listening();
                ctrl.state.stt_listening = false;
            }
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            ctrl.tracking_leave = false;
            ctrl.state.on_mouse_leave();
            if ctrl.state.mode == IslandMode::Collapsed && ctrl.stt_provider.is_listening() {
                // Grace window so the final spoken words finish recognizing & dispatch in background.
                ctrl.stt_provider.stop_after_grace(1800);
            }
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let action = {
                let Ok(mut ctrl) = cell.try_borrow_mut() else {
                    return LRESULT(0);
                };
                let was_dragging = ctrl.is_dragging;
                ctrl.pointer_down = false;
                ctrl.is_dragging = false;
                if was_dragging {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    let mut rect = RECT::default();
                    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
                        ctrl.state.set_saved_position(rect.left, rect.top);
                    }
                    return LRESULT(0);
                }

                let was_mode = ctrl.state.mode;
                let (x_dip, y_dip) = ctrl.to_dip(lparam);
                let action = ctrl.state.on_left_click(x_dip, y_dip);
                if was_mode == IslandMode::Collapsed && ctrl.state.mode == IslandMode::Expanded {
                    ctrl.stt_provider.stop_listening();
                    ctrl.state.stt_listening = false;
                }
                ctrl.sync_region_and_render();
                action
            };
            if !matches!(action, UiAction::None) {
                if let Ok(mut ctrl) = cell.try_borrow_mut() {
                    ctrl.handle_ui_action(action);
                    ctrl.sync_region_and_render();
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let raw_delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let steps = if raw_delta == 0 {
                0
            } else if raw_delta.abs() >= 120 {
                raw_delta / 120
            } else {
                raw_delta.signum()
            };
            ctrl.state.on_mouse_wheel(steps);
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut core::ffi::c_void);
            let paths = unsafe {
                let count = DragQueryFileW(hdrop, u32::MAX, None);
                let mut out = Vec::with_capacity(count as usize);
                for idx in 0..count {
                    let needed = DragQueryFileW(hdrop, idx, None);
                    if needed > 0 {
                        let mut buf = vec![0u16; (needed + 1) as usize];
                        let written = DragQueryFileW(hdrop, idx, Some(&mut buf));
                        if written > 0 {
                            out.push(String::from_utf16_lossy(&buf[..written as usize]));
                        }
                    }
                }
                DragFinish(hdrop);
                out
            };
            if let Ok(mut ctrl) = cell.try_borrow_mut() {
                ctrl.state.on_files_dropped(paths);
                ctrl.sync_region_and_render();
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                ctrl.state.on_char_input(ch);
                ctrl.sync_region_and_render();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let action = {
                let Ok(mut ctrl) = cell.try_borrow_mut() else {
                    return LRESULT(0);
                };
                let action = ctrl.state.on_key_action(wparam.0 as u16);
                ctrl.sync_region_and_render();
                action
            };
            if !matches!(action, UiAction::None) {
                if let Ok(mut ctrl) = cell.try_borrow_mut() {
                    ctrl.handle_ui_action(action);
                    ctrl.sync_region_and_render();
                }
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            ctrl.state.clear_input_focus();
            set_keyboard_focus_mode(hwnd, false);
            if ctrl.state.mode == IslandMode::Expanded
                && !ctrl.in_context_menu.get()
                && !ctrl.state.keeps_open_on_outside_click()
            {
                ctrl.state.set_mode(IslandMode::Collapsed);
            }
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (is_collapsed, is_visible, is_locked, ambient_on, style) = {
                let Ok(ctrl) = cell.try_borrow() else {
                    return LRESULT(0);
                };
                ctrl.in_context_menu.set(true);
                (
                    ctrl.state.mode == IslandMode::Collapsed,
                    ctrl.state.is_visible,
                    ctrl.state.store.is_locked,
                    ctrl.state.store.ambient_light_enabled,
                    ctrl.state.store.collapsed_style,
                )
            };
            show_popup_menu(hwnd, is_collapsed, is_visible, is_locked, ambient_on, style);
            if let Ok(ctrl) = cell.try_borrow() {
                ctrl.in_context_menu.set(false);
            }
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP => {
                    if let Ok(mut ctrl) = cell.try_borrow_mut() {
                        ctrl.state.toggle_visibility();
                        ctrl.apply_visibility();
                    }
                }
                WM_RBUTTONUP => {
                    let (is_collapsed, is_visible, is_locked, ambient_on, style) = {
                        let Ok(ctrl) = cell.try_borrow() else {
                            return LRESULT(0);
                        };
                        ctrl.in_context_menu.set(true);
                        (
                            ctrl.state.mode == IslandMode::Collapsed,
                            ctrl.state.is_visible,
                            ctrl.state.store.is_locked,
                            ctrl.state.store.ambient_light_enabled,
                            ctrl.state.store.collapsed_style,
                        )
                    };
                    show_popup_menu(hwnd, is_collapsed, is_visible, is_locked, ambient_on, style);
                    if let Ok(ctrl) = cell.try_borrow() {
                        ctrl.in_context_menu.set(false);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_MEDIA_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let snap = ctrl.media_provider.snapshot();
            ctrl.lyrics_provider.request_for_track(snap.track_query());
            let lyrics_state = ctrl.lyrics_provider.state();
            ctrl.state.set_media(snap);
            ctrl.state.set_lyrics(lyrics_state);
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_LYRICS_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let lyrics_state = ctrl.lyrics_provider.state();
            ctrl.state.set_lyrics(lyrics_state);
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_METRICS_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let metrics = ctrl.metrics_provider.snapshot();
            ctrl.state.set_metrics(metrics);
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_WEATHER_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let weather = ctrl.weather_provider.state();
            ctrl.state.set_weather(weather);
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_NOTIF_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let notif = ctrl.notif_provider.snapshot();
            ctrl.state.set_notifications(notif);
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_AUDIO_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let level = ctrl.audio_provider.snapshot();
            ctrl.state.set_audio_level(level);
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_HUD_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            if let Some(ev) = ctrl.hud_provider.take_event() {
                ctrl.state.set_hud_event(ev);
                ctrl.apply_visibility();
            }
            LRESULT(0)
        }
        WM_AGENT_UPDATED => {
            let action = {
                let Ok(mut ctrl) = cell.try_borrow_mut() else {
                    return LRESULT(0);
                };
                let snap = ctrl.agent_provider.snapshot();
                let act = ctrl.state.apply_agent_snapshot(snap);
                ctrl.sync_region_and_render();
                act
            };
            if action != UiAction::None {
                if let Ok(mut ctrl) = cell.try_borrow_mut() {
                    ctrl.handle_ui_action(action);
                }
            }
            LRESULT(0)
        }
        WM_STT_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            ctrl.state.stt_listening = ctrl.stt_provider.is_listening();
            if let Some(text) = ctrl.stt_provider.take_transcript() {
                let in_agent_box = ctrl.state.mode == IslandMode::Expanded
                    && ctrl.state.active_tab == IslandTab::Ai
                    && ctrl.state.ai_sub_view == crate::ui::AiSubView::Agent;
                if in_agent_box {
                    if !ctrl.state.agent_input.is_empty() {
                        ctrl.state.agent_input.push(' ');
                    }
                    ctrl.state.agent_input.push_str(&text);
                } else {
                    ctrl.state.agent_last_user = text.clone();
                    ctrl.state.agent_last_reply = "Thinking...".to_string();
                    ctrl.agent_provider.ask(text);
                }
            }
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_TOGGLE_ID {
                let Ok(mut ctrl) = cell.try_borrow_mut() else {
                    return LRESULT(0);
                };
                if !ctrl.state.is_visible {
                    ctrl.state.is_visible = true;
                    ctrl.state.set_mode(IslandMode::Expanded);
                } else if ctrl.state.mode == IslandMode::Expanded {
                    ctrl.state.clear_input_focus();
                    ctrl.state.set_mode(IslandMode::Collapsed);
                    set_keyboard_focus_mode(hwnd, false);
                } else {
                    ctrl.state.set_mode(IslandMode::Expanded);
                }
                ctrl.sync_animation_timer();
                ctrl.sync_region_and_render();
            }
            LRESULT(0)
        }
        WM_SETTINGS_CHANGED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            ctrl.state.reload_store_from_disk();
            ctrl.agent_provider.update_config(&ctrl.state.store);
            if wparam.0 == 1 {
                ctrl.agent_provider.start_download();
            }
            if ctrl.state.store.voice_engine == crate::settings::VoiceEngine::Windows {
                ctrl.voice.release_kokoro();
            }
            if ctrl.applied_hotkey != ctrl.state.store.toggle_hotkey {
                apply_toggle_hotkey(hwnd, &ctrl.state.store.toggle_hotkey);
                ctrl.applied_hotkey = ctrl.state.store.toggle_hotkey.clone();
            }
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_AUTH_UPDATED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            if let Some(acct) = crate::providers::auth::take_auth_result() {
                ctrl.state.store.clerk_user_id = Some(acct.user_id);
                ctrl.state.store.clerk_email = Some(acct.email);
                ctrl.state.store.clerk_name = Some(acct.name.clone());
                if ctrl.state.store.user_name.is_none() {
                    ctrl.state.store.user_name = Some(acct.name.clone());
                }
                ctrl.state.store.save();
                ctrl.state
                    .say(&format!("signed in as {}! locked in fr", acct.name), 3);
                crate::settings_window::refresh_settings_window(ctrl.state.store.clone());
            }
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_UPDATE_CHANGED => {
            let should_close = {
                let Ok(mut ctrl) = cell.try_borrow_mut() else {
                    return LRESULT(0);
                };
                let next = ctrl.update_provider.state();
                let ready = ctrl.state.set_update_state(next);
                if ready {
                    ctrl.state.store.save();
                } else {
                    ctrl.apply_visibility();
                    if ctrl.state.is_update_required() {
                        unsafe {
                            let _ = SetWindowPos(
                                hwnd,
                                Some(HWND_TOPMOST),
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                        }
                    }
                }
                ready
            };
            if should_close {
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            if let Some(text) = read_clipboard_text(hwnd) {
                ctrl.state.on_clipboard_text(text);
                ctrl.sync_region_and_render();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            if cmd == CMD_EXIT {
                let _ = unsafe { DestroyWindow(hwnd) };
                return LRESULT(0);
            }
            if cmd == CMD_TOGGLE_STARTUP {
                let next = !is_startup_enabled();
                let _ = set_startup_enabled(next);
                if let Ok(mut ctrl) = cell.try_borrow_mut() {
                    ctrl.state.store.run_at_startup = next;
                    ctrl.state.store.save();
                    ctrl.state.say(
                        if next {
                            "locked in at Windows startup"
                        } else {
                            "removed from startup"
                        },
                        3,
                    );
                    ctrl.sync_region_and_render();
                }
                return LRESULT(0);
            }
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            match cmd {
                CMD_TOGGLE_VISIBILITY => {
                    ctrl.state.toggle_visibility();
                    ctrl.apply_visibility();
                }
                CMD_TOGGLE_EXPAND => {
                    ctrl.state.is_visible = true;
                    ctrl.state.toggle_mode();
                    ctrl.apply_visibility();
                }
                CMD_OPEN_SETTINGS => {
                    crate::settings_window::open_settings_window(
                        hwnd,
                        WM_SETTINGS_CHANGED,
                        WM_AUTH_UPDATED,
                        ctrl.state.store.clone(),
                    );
                }
                CMD_PET_KOKO => {
                    ctrl.state.pet_koko();
                    ctrl.apply_visibility();
                }
                CMD_RESET_POSITION => {
                    ctrl.state.reset_saved_position();
                    position_window_top_center(hwnd, ctrl.dpi);
                    ctrl.sync_region_and_render();
                }
                CMD_TOGGLE_LOCK => {
                    ctrl.state.toggle_lock();
                    ctrl.sync_region_and_render();
                }
                CMD_STYLE_STANDARD => {
                    ctrl.state.set_collapsed_style(CollapsedStyle::Standard);
                    ctrl.sync_region_and_render();
                }
                CMD_STYLE_EYES => {
                    ctrl.state.set_collapsed_style(CollapsedStyle::EyesOnly);
                    ctrl.sync_region_and_render();
                }
                CMD_STYLE_THIN => {
                    ctrl.state.set_collapsed_style(CollapsedStyle::ThinBar);
                    ctrl.sync_region_and_render();
                }
                CMD_TOGGLE_AMBIENT => {
                    ctrl.state.toggle_ambient_light();
                    ctrl.sync_region_and_render();
                }
                CMD_CHECK_UPDATES => {
                    ctrl.state.manual_update_check = true;
                    ctrl.update_provider.check_now();
                    ctrl.state.say("checking GitHub for updates...", 3);
                    ctrl.sync_region_and_render();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            let new_dpi = ((wparam.0 >> 16) & 0xFFFF) as f32;
            let dpi = new_dpi.max(96.0);
            ctrl.dpi = dpi;
            if ctrl.state.store.window_pos.is_none() {
                position_window_top_center(hwnd, dpi);
            }
            let _ = ctrl.renderer.resize_for_dpi(dpi);
            ctrl.last_rgn = None;
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            let Ok(mut ctrl) = cell.try_borrow_mut() else {
                return LRESULT(0);
            };
            if let Some((sx, sy)) = ctrl.state.store.window_pos {
                position_window_at(hwnd, ctrl.dpi, sx, sy);
            } else {
                position_window_top_center(hwnd, ctrl.dpi);
            }
            ctrl.sync_region_and_render();
            LRESULT(0)
        }
        WM_SETCURSOR => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        WM_CLOSE => {
            if let Ok(ctrl) = cell.try_borrow() {
                ctrl.state.store.save();
            }
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Ok(ctrl) = cell.try_borrow() {
                ctrl.state.store.save();
                if ctrl.anim_running {
                    let _ = unsafe { timeEndPeriod(1) };
                }
            }
            unsafe {
                let _ = RemoveClipboardFormatListener(hwnd);
                let _ = KillTimer(Some(hwnd), ANIM_TIMER_ID);
                let _ = KillTimer(Some(hwnd), IDLE_TIMER_ID);
                let _ = KillTimer(Some(hwnd), OUTSIDE_CLICK_TIMER_ID);
                let _ = KillTimer(Some(hwnd), THIN_PROXIMITY_TIMER_ID);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
